//! Apple System Management Controller, read-only: fan speeds (`FNum`, `F<n>Ac`), the
//! total system power (`PSTR`) and, on Intel Macs, the CPU package power (`PCPC`).
//! Works on Intel and Apple silicon Macs without root.
//! The key-data layout is the one IOKit's AppleSMC user client has used since 10.5.

use super::Provider;
use crate::model::*;
use std::ffi::c_void;

type KernReturn = i32;
type MachPort = u32;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const libc::c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: MachPort, matching: *mut c_void) -> MachPort;
    fn IOServiceOpen(service: MachPort, owning_task: MachPort, kind: u32, connect: *mut MachPort) -> KernReturn;
    fn IOServiceClose(connect: MachPort) -> KernReturn;
    fn IOObjectRelease(object: MachPort) -> KernReturn;
    fn IOConnectCallStructMethod(connection: MachPort, selector: u32, input: *const c_void, input_size: usize, output: *mut c_void, output_size: *mut usize) -> KernReturn;
}

extern "C" {
    /// The task port of this process (what the `mach_task_self()` macro reads).
    static mach_task_self_: MachPort;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Vers {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PLimit {
    version: u16,
    length: u16,
    cpu: u32,
    gpu: u32,
    mem: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyInfo {
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyData {
    key: u32,
    vers: Vers,
    p_limit: PLimit,
    key_info: KeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const _: () = assert!(std::mem::size_of::<KeyData>() == 80);

const KERNEL_INDEX_SMC: u32 = 2;
const CMD_READ_BYTES: u8 = 5;
const CMD_READ_KEYINFO: u8 = 9;

fn fourcc(s: &str) -> u32 {
    s.bytes().take(4).fold(0u32, |a, b| (a << 8) | b as u32)
}

struct Smc {
    conn: MachPort,
}

impl Smc {
    fn open() -> Option<Self> {
        unsafe {
            let matching = IOServiceMatching(c"AppleSMC".as_ptr());
            if matching.is_null() {
                return None;
            }
            // Consumes `matching`.
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return None;
            }
            let mut conn: MachPort = 0;
            let r = IOServiceOpen(service, mach_task_self_, 0, &mut conn);
            IOObjectRelease(service);
            (r == 0 && conn != 0).then_some(Self { conn })
        }
    }

    fn call(&self, input: &KeyData) -> Option<KeyData> {
        let mut output = KeyData::default();
        let mut size = std::mem::size_of::<KeyData>();
        let r = unsafe {
            IOConnectCallStructMethod(
                self.conn,
                KERNEL_INDEX_SMC,
                input as *const KeyData as *const c_void,
                std::mem::size_of::<KeyData>(),
                &mut output as *mut KeyData as *mut c_void,
                &mut size,
            )
        };
        (r == 0 && output.result == 0).then_some(output)
    }

    /// (data type, raw bytes) of a key.
    fn read(&self, key: &str) -> Option<(u32, Vec<u8>)> {
        let info = self.call(&KeyData { key: fourcc(key), data8: CMD_READ_KEYINFO, ..Default::default() })?.key_info;
        let size = (info.data_size as usize).min(32);
        if size == 0 {
            return None;
        }
        let mut q = KeyData { key: fourcc(key), data8: CMD_READ_BYTES, ..Default::default() };
        q.key_info.data_size = info.data_size;
        let out = self.call(&q)?;
        Some((info.data_type, out.bytes[..size].to_vec()))
    }

    fn read_f64(&self, key: &str) -> Option<f64> {
        let (ty, b) = self.read(key)?;
        decode(ty, &b)
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        unsafe {
            IOServiceClose(self.conn);
        }
    }
}

/// SMC value types seen for fans and power: `flt ` (Apple silicon, little-endian f32),
/// `fpe2` (Intel fans, unsigned 14.2 fixed point, big-endian), the signed fixed points Intel
/// Macs use for power (`sp87`, `sp96`, `sp78`: sign + integer bits . fraction bits,
/// big-endian; a MacBookPro11,3 reports `PSTR` and `PCPC` as `sp87`) and plain integers.
fn decode(ty: u32, b: &[u8]) -> Option<f64> {
    let signed = |bits: i32| i16::from_be_bytes([b[0], b[1]]) as f64 / f64::from(1 << bits);
    let v = match (&ty.to_be_bytes(), b.len()) {
        (b"flt ", 4) => f32::from_le_bytes(b.try_into().ok()?) as f64,
        (b"fpe2", 2) => u16::from_be_bytes([b[0], b[1]]) as f64 / 4.0,
        (b"sp78", 2) => signed(8),
        (b"sp87", 2) => signed(7),
        (b"sp96", 2) => signed(6),
        (b"ui8 ", 1) => b[0] as f64,
        (b"ui16", 2) => u16::from_be_bytes([b[0], b[1]]) as f64,
        (b"ui32", 4) => u32::from_be_bytes(b.try_into().ok()?) as f64,
        _ => return None,
    };
    v.is_finite().then_some(v)
}

pub struct SmcProvider {
    smc: Option<Smc>,
    fans: usize,
    has_power: bool,
    has_cpu_power: bool,
}

/// A plausible power reading in watts.
fn watts(v: Option<f64>) -> Option<f64> {
    v.filter(|w| (0.0..2000.0).contains(w))
}

impl SmcProvider {
    pub fn new() -> Self {
        let smc = Smc::open();
        let fans = smc.as_ref().and_then(|s| s.read_f64("FNum")).map(|n| n as usize).unwrap_or(0).min(8);
        let has_power = watts(smc.as_ref().and_then(|s| s.read_f64("PSTR"))).is_some_and(|w| w > 0.0);
        let has_cpu_power = watts(smc.as_ref().and_then(|s| s.read_f64("PCPC"))).is_some_and(|w| w > 0.0);
        Self { smc, fans, has_power, has_cpu_power }
    }
}

impl Provider for SmcProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        let Some(smc) = self.smc.as_ref() else { return };
        if self.has_cpu_power {
            if let Some(w) = watts(smc.read_f64("PCPC")) {
                // Same id as the CPU of the sysinfo provider, so this merges into it.
                let mut cpu = Hardware::new("cpu", "", HardwareKind::Cpu);
                cpu.add(SensorKind::Power, "package", "Package", Unit::Watt, Some(w));
                out.push(cpu);
            }
        }
        if self.fans == 0 && !self.has_power {
            return;
        }
        let mut hw = Hardware::new("mainboard", super::board_name(), HardwareKind::Mainboard);
        for i in 0..self.fans {
            let v = smc.read_f64(&format!("F{}Ac", i)).filter(|v| (0.0..20_000.0).contains(v));
            let name = if self.fans == 1 { "Fan".to_string() } else { format!("Fan #{}", i + 1) };
            hw.add(SensorKind::Fan, &format!("fan{}", i), name, Unit::Rpm, Some(v.unwrap_or(0.0)));
        }
        if self.has_power {
            if let Some(w) = watts(smc.read_f64("PSTR")) {
                hw.add(SensorKind::Power, "system", "System Total", Unit::Watt, Some(w));
            }
        }
        out.push(hw);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decoding() {
        assert_eq!(super::fourcc("F0Ac"), 0x4630_4163);
        assert_eq!(super::decode(super::fourcc("fpe2"), &[0x1F, 0x40]), Some(2000.0));
        assert_eq!(super::decode(super::fourcc("flt "), &1234.5f32.to_le_bytes()), Some(1234.5));
        assert_eq!(super::decode(super::fourcc("ui8 "), &[2]), Some(2.0));
        // Read on a MacBookPro11,3: PSTR 62.24 W, PCPC 29.34 W (sp87), TC1C 88 °C (sp78).
        assert_eq!(super::decode(super::fourcc("sp87"), &[0x1F, 0x1F]), Some(62.2421875));
        assert_eq!(super::decode(super::fourcc("sp87"), &[0x0E, 0xAC]), Some(29.34375));
        assert_eq!(super::decode(super::fourcc("sp78"), &[0x58, 0x00]), Some(88.0));
        assert_eq!(super::decode(super::fourcc("sp96"), &[0x0C, 0x9A]), Some(50.40625));
        assert_eq!(super::decode(super::fourcc("sp78"), &[0xFF, 0x00]), Some(-1.0));
    }
}
