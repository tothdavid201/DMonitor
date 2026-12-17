//! Storage devices: NVMe SMART / health log, temperatures, used space and I/O rates.

use super::pdh::{CounterId, PdhQuery};
use super::{win, Provider};
use crate::model::*;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const PROP_DEVICE: u32 = 0; // StorageDeviceProperty
const PROP_PROTOCOL_SPECIFIC: u32 = 50; // StorageDeviceProtocolSpecificProperty
const PROP_TEMPERATURE: u32 = 52; // StorageDeviceTemperatureProperty
const BUS_NVME: u32 = 17;

fn open_drive(index: u32, access: u32) -> Option<HANDLE> {
    let path = win::wide(&format!(r"\\.\PhysicalDrive{}", index));
    let h = unsafe {
        CreateFileW(&path, access, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None)
    }
    .ok()?;
    (!h.is_invalid()).then_some(h)
}

fn ioctl(h: HANDLE, buf: &mut [u8], in_len: usize) -> Option<usize> {
    let mut ret = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(buf.as_ptr() as *const _),
            in_len as u32,
            Some(buf.as_mut_ptr() as *mut _),
            buf.len() as u32,
            Some(&mut ret),
            None,
        )
        .ok()?;
    }
    Some(ret as usize)
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn cstr_at(b: &[u8], off: u32) -> String {
    let off = off as usize;
    if off == 0 || off >= b.len() {
        return String::new();
    }
    let end = b[off..].iter().position(|&c| c == 0).map(|p| off + p).unwrap_or(b.len());
    String::from_utf8_lossy(&b[off..end]).trim().to_string()
}

struct Descriptor {
    vendor: String,
    product: String,
    serial: String,
    bus: u32,
}

fn query_descriptor(h: HANDLE) -> Option<Descriptor> {
    let mut buf = vec![0u8; 1024];
    buf[0..4].copy_from_slice(&PROP_DEVICE.to_le_bytes());
    let n = ioctl(h, &mut buf, 12)?;
    if n < 36 {
        return None;
    }
    Some(Descriptor {
        vendor: cstr_at(&buf, u32_at(&buf, 12)),
        product: cstr_at(&buf, u32_at(&buf, 16)),
        serial: cstr_at(&buf, u32_at(&buf, 24)).trim_end_matches('.').to_string(),
        bus: u32_at(&buf, 28),
    })
}

fn query_temperature(h: HANDLE) -> Option<f64> {
    let mut buf = vec![0u8; 512];
    buf[0..4].copy_from_slice(&PROP_TEMPERATURE.to_le_bytes());
    let n = ioctl(h, &mut buf, 12)?;
    if n < 24 + 16 {
        return None;
    }
    let count = u16::from_le_bytes([buf[12], buf[13]]);
    if count == 0 {
        return None;
    }
    let t = i16::from_le_bytes([buf[26], buf[27]]);
    (t > -40 && t < 150).then_some(t as f64)
}

struct NvmeHealth {
    composite_k: u16,
    spare: u8,
    used: u8,
    read_units: u128,
    write_units: u128,
    power_cycles: u128,
    power_on_hours: u128,
    unsafe_shutdowns: u128,
    media_errors: u128,
    sensors: [u16; 8],
}

fn u128_at(b: &[u8], o: usize) -> u128 {
    u128::from_le_bytes(b[o..o + 16].try_into().unwrap())
}

fn query_nvme_health(h: HANDLE) -> Option<NvmeHealth> {
    const LOG_LEN: usize = 512;
    let total = 8 + 40 + LOG_LEN;
    let mut buf = vec![0u8; total];
    buf[0..4].copy_from_slice(&PROP_PROTOCOL_SPECIFIC.to_le_bytes());
    buf[4..8].copy_from_slice(&0u32.to_le_bytes());
    let p = 8;
    buf[p..p + 4].copy_from_slice(&3u32.to_le_bytes()); // ProtocolTypeNvme
    buf[p + 4..p + 8].copy_from_slice(&2u32.to_le_bytes()); // NVMeDataTypeLogPage
    buf[p + 8..p + 12].copy_from_slice(&2u32.to_le_bytes()); // NVME_LOG_PAGE_HEALTH_INFO
    buf[p + 12..p + 16].copy_from_slice(&0u32.to_le_bytes());
    buf[p + 16..p + 20].copy_from_slice(&40u32.to_le_bytes()); // ProtocolDataOffset
    buf[p + 20..p + 24].copy_from_slice(&(LOG_LEN as u32).to_le_bytes());
    ioctl(h, &mut buf, total)?;
    let data_off = u32_at(&buf, p + 16) as usize;
    let data_len = u32_at(&buf, p + 20) as usize;
    let start = p + data_off;
    if data_len < 200 || start + 216 > buf.len() {
        return None;
    }
    let d = &buf[start..];
    let mut sensors = [0u16; 8];
    for (i, s) in sensors.iter_mut().enumerate() {
        *s = u16::from_le_bytes([d[200 + i * 2], d[201 + i * 2]]);
    }
    let composite_k = u16::from_le_bytes([d[1], d[2]]);
    if composite_k == 0 {
        return None;
    }
    Some(NvmeHealth {
        composite_k,
        spare: d[3],
        used: d[5],
        read_units: u128_at(d, 32),
        write_units: u128_at(d, 48),
        power_cycles: u128_at(d, 112),
        power_on_hours: u128_at(d, 128),
        unsafe_shutdowns: u128_at(d, 144),
        media_errors: u128_at(d, 160),
        sensors,
    })
}

/// A drive as found by the last scan. No handle is kept open between samples: an open handle
/// can keep Windows from safely removing a USB disk, and the scan is repeated so drives plugged
/// in (or out) later are noticed.
struct Drive {
    index: u32,
    name: String,
    serial: String,
    nvme: bool,
    /// The NVMe SMART log needs a read/write handle on this system.
    smart_rw: bool,
}

/// Closes the handle when it goes out of scope.
struct Opened(HANDLE);

impl Drop for Opened {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Every physical drive with its name, serial and how to read its health.
fn scan_drives() -> Vec<Drive> {
    let mut drives = Vec::new();
    for index in 0..24u32 {
        let Some(handle) = open_drive(index, 0).map(Opened) else { continue };
        let Some(desc) = query_descriptor(handle.0) else { continue };
        let nvme = desc.bus == BUS_NVME;
        // SMART log needs read/write access on most systems (admin); fall back to the plain handle.
        let smart_rw = nvme
            && query_nvme_health(handle.0).is_none()
            && open_drive(index, GENERIC_READ.0 | GENERIC_WRITE.0).map(Opened).is_some_and(|h| query_nvme_health(h.0).is_some());
        let vendor = desc.vendor.trim();
        let mut name = desc.product.clone();
        if !vendor.is_empty() && !vendor.eq_ignore_ascii_case("nvme") && !name.to_lowercase().contains(&vendor.to_lowercase()) {
            name = format!("{} {}", vendor, name);
        }
        if name.is_empty() {
            name = format!("Disk {}", index);
        }
        drives.push(Drive { index, name, serial: desc.serial, nvme, smart_rw });
    }
    drives
}

pub struct StorageProvider {
    drives: Vec<Drive>,
    scanned: std::time::Instant,
    q: Option<PdhQuery>,
    c_idle: Option<CounterId>,
    c_rb: Option<CounterId>,
    c_wb: Option<CounterId>,
    c_rio: Option<CounterId>,
    c_wio: Option<CounterId>,
    c_lat: Option<CounterId>,
}

impl StorageProvider {
    pub fn new() -> Self {
        let drives = scan_drives();
        let mut q = PdhQuery::new();
        let mut ids = [None; 6];
        if let Some(q) = q.as_mut() {
            let names = [
                "% Idle Time",
                "Disk Read Bytes/sec",
                "Disk Write Bytes/sec",
                "Disk Reads/sec",
                "Disk Writes/sec",
                "Avg. Disk sec/Transfer",
            ];
            for (i, n) in names.iter().enumerate() {
                ids[i] = q.add(&format!(r"\PhysicalDisk(*)\{}", n));
            }
            q.collect();
        }
        Self {
            drives,
            scanned: std::time::Instant::now(),
            q,
            c_idle: ids[0],
            c_rb: ids[1],
            c_wb: ids[2],
            c_rio: ids[3],
            c_wio: ids[4],
            c_lat: ids[5],
        }
    }
}

fn disk_index(instance: &str) -> Option<(u32, Vec<String>)> {
    let mut parts = instance.split_whitespace();
    let idx = parts.next()?.parse().ok()?;
    Some((idx, parts.filter(|p| p.ends_with(':')).map(|s| s.to_string()).collect()))
}

impl Provider for StorageProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        if self.scanned.elapsed() > std::time::Duration::from_secs(30) {
            self.drives = scan_drives();
            self.scanned = std::time::Instant::now();
        }
        let mut arrays: [Vec<(String, f64)>; 6] = Default::default();
        if let Some(q) = self.q.as_ref() {
            q.collect();
            let ids = [self.c_idle, self.c_rb, self.c_wb, self.c_rio, self.c_wio, self.c_lat];
            for (i, id) in ids.iter().enumerate() {
                if let Some(id) = id {
                    arrays[i] = q.array(*id);
                }
            }
        }
        let find = |arr: &Vec<(String, f64)>, idx: u32| {
            arr.iter().find(|(n, _)| disk_index(n).map(|d| d.0) == Some(idx)).map(|(_, v)| *v)
        };
        let letters_for = |idx: u32| -> Vec<String> {
            arrays[0]
                .iter()
                .filter_map(|(n, _)| disk_index(n))
                .find(|(i, _)| *i == idx)
                .map(|(_, l)| l)
                .unwrap_or_default()
        };

        for d in &self.drives {
            // Opened for this sample only (see `Drive`); a drive that is gone is skipped until
            // the next scan drops it.
            let Some(handle) = open_drive(d.index, 0).map(Opened) else { continue };
            let id_key = if d.serial.is_empty() { format!("disk{}", d.index) } else { d.serial.clone() };
            let mut hw = Hardware::new(format!("disk/{}", id_key), d.name.clone(), HardwareKind::Storage);
            hw.tooltip = Some(format!(
                "PhysicalDrive{}{}",
                d.index,
                if d.serial.is_empty() { String::new() } else { format!("  ·  S/N {}", d.serial) }
            ));
            let smart = match (d.nvme, d.smart_rw) {
                (false, _) => None,
                (true, false) => query_nvme_health(handle.0),
                (true, true) => open_drive(d.index, GENERIC_READ.0 | GENERIC_WRITE.0).map(Opened).and_then(|h| query_nvme_health(h.0)),
            };

            // Temperatures
            if let Some(s) = smart.as_ref() {
                hw.add(SensorKind::Temperature, "composite", "Assembly", Unit::Celsius, Some(s.composite_k as f64 - 273.15));
                for (i, &k) in s.sensors.iter().enumerate() {
                    if k > 0 {
                        hw.add(
                            SensorKind::Temperature,
                            &format!("s{}", i + 1),
                            format!("Sensor {}", i + 1),
                            Unit::Celsius,
                            Some(k as f64 - 273.15),
                        );
                    }
                }
            } else if let Some(t) = query_temperature(handle.0) {
                hw.add(SensorKind::Temperature, "composite", "Assembly", Unit::Celsius, Some(t));
            }

            // Health counters
            if let Some(s) = smart.as_ref() {
                hw.add(SensorKind::Counter, "health", "Health Status", Unit::Percent, Some(100.0 - (s.used as f64).min(100.0)));
                hw.add(SensorKind::Counter, "spare", "Available Spare", Unit::Percent, Some(s.spare as f64));
                hw.add(SensorKind::Counter, "poh", "Power-On Hours", Unit::Hours, Some(s.power_on_hours as f64));
                hw.add(SensorKind::Counter, "cycles", "Power Cycle Count", Unit::Count, Some(s.power_cycles as f64));
                hw.add(SensorKind::Counter, "unsafe", "Unsafe Shutdowns", Unit::Count, Some(s.unsafe_shutdowns as f64));
                hw.add(SensorKind::Counter, "media", "Media Errors", Unit::Count, Some(s.media_errors as f64));
                let tb = |units: u128| units as f64 * 512_000.0 / 1e12;
                hw.add(SensorKind::Data, "read", "Data Read", Unit::TeraByte, Some(tb(s.read_units)));
                hw.add(SensorKind::Data, "written", "Data Written", Unit::TeraByte, Some(tb(s.write_units)));
            }

            // Utilization (space + activity)
            for letter in letters_for(d.index) {
                let root = win::wide(&format!("{}\\", letter));
                let (mut free, mut total) = (0u64, 0u64);
                if unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
                    let used_pct = (total - free) as f64 / total as f64 * 100.0;
                    let l = letter.trim_end_matches(':');
                    hw.add(SensorKind::Utilization, &format!("used_{}", l), format!("Used Space ({})", letter), Unit::Percent, Some(used_pct));
                    hw.add(
                        SensorKind::Data,
                        &format!("free_{}", l),
                        format!("Available Capacity ({})", letter),
                        Unit::GigaByte,
                        Some(free as f64 / 1e9),
                    );
                }
            }
            if let Some(idle) = find(&arrays[0], d.index) {
                hw.add(SensorKind::Utilization, "activity", "Activity", Unit::Percent, Some((100.0 - idle).clamp(0.0, 100.0)));
            }

            // Speed
            if let Some(v) = find(&arrays[1], d.index) {
                hw.add(SensorKind::Throughput, "rrate", "Read Rate", Unit::MBps, Some(v / 1e6));
            }
            if let Some(v) = find(&arrays[2], d.index) {
                hw.add(SensorKind::Throughput, "wrate", "Write Rate", Unit::MBps, Some(v / 1e6));
            }
            if let Some(v) = find(&arrays[3], d.index) {
                hw.add(SensorKind::Throughput, "riops", "Read IOPS", Unit::KIops, Some(v / 1000.0));
            }
            if let Some(v) = find(&arrays[4], d.index) {
                hw.add(SensorKind::Throughput, "wiops", "Write IOPS", Unit::KIops, Some(v / 1000.0));
            }
            if let Some(v) = find(&arrays[5], d.index) {
                hw.add(SensorKind::Throughput, "lat", "Average Latency", Unit::Ms, Some(v * 1000.0));
            }
            out.push(hw);
        }
    }
}
