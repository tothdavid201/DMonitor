//! CPU: name, per-core effective clocks, utilization and RAPL package power
//! (via the Windows "Energy Meter" counters - no kernel driver needed).

use super::pawnio::{self, IntelMsr};
use super::pdh::{CounterId, PdhQuery};
use super::{win, Provider};
use crate::model::*;
use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore, GROUP_AFFINITY};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadGroupAffinity};

const MSR_IA32_THERM_STATUS: u32 = 0x19C;
const MSR_IA32_PACKAGE_THERM_STATUS: u32 = 0x1B1;
const MSR_IA32_TEMPERATURE_TARGET: u32 = 0x1A2;
const MSR_IA32_PERF_STATUS: u32 = 0x198;
const MSR_RAPL_POWER_UNIT: u32 = 0x606;
const MSR_PKG_POWER_LIMIT: u32 = 0x610;
const MSR_VR_CURRENT_CONFIG: u32 = 0x601;

/// Per-core sensors read through PawnIO (Intel MSRs).
struct MsrReader {
    msr: IntelMsr,
    tjmax: f64,
    power_unit: f64,
}

/// Run `f` with the current thread pinned to one logical processor.
fn on_cpu<T>(group: u16, index: u32, f: impl FnOnce() -> T) -> T {
    let mut prev = GROUP_AFFINITY::default();
    let aff = GROUP_AFFINITY { Mask: 1usize << index, Group: group, Reserved: [0; 3] };
    let pinned = unsafe { SetThreadGroupAffinity(GetCurrentThread(), &aff, Some(&mut prev)) }.as_bool();
    let r = f();
    if pinned {
        unsafe {
            let _ = SetThreadGroupAffinity(GetCurrentThread(), &prev, None);
        }
    }
    r
}

struct Core {
    logical: Vec<(u16, u32)>, // (group, index)
    efficiency: u8,
}

pub struct CpuProvider {
    name: String,
    cores: Vec<Core>,
    hybrid: bool,
    max_eff: u8,
    q: Option<PdhQuery>,
    perf: Option<CounterId>,
    freq: Option<CounterId>,
    util: Option<CounterId>,
    energy: Option<CounterId>,
    has_dram: bool,
    msr: Option<MsrReader>,
}

fn topology() -> Vec<Core> {
    let mut len: u32 = 0;
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len);
    }
    if len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u8; len as usize];
    let ok = unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, Some(buf.as_mut_ptr() as *mut _), &mut len)
    };
    if ok.is_err() {
        return Vec::new();
    }
    let mut cores = Vec::new();
    let mut off = 0usize;
    while off + 8 <= len as usize {
        let size = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap()) as usize;
        if size == 0 {
            break;
        }
        let rec = &buf[off..off + size];
        // PROCESSOR_RELATIONSHIP starts at offset 8
        let p = &rec[8..];
        let efficiency = p[1];
        let group_count = u16::from_le_bytes([p[22], p[23]]) as usize;
        let mut logical = Vec::new();
        for g in 0..group_count {
            let base = 24 + g * 16;
            if base + 10 > p.len() {
                break;
            }
            let mask = u64::from_le_bytes(p[base..base + 8].try_into().unwrap());
            let group = u16::from_le_bytes([p[base + 8], p[base + 9]]);
            for bit in 0..64u32 {
                if mask & (1u64 << bit) != 0 {
                    logical.push((group, bit));
                }
            }
        }
        cores.push(Core { logical, efficiency });
        off += size;
    }
    cores
}

fn parse_instance(name: &str) -> Option<(u16, u32)> {
    let (g, i) = name.split_once(',')?;
    Some((g.trim().parse().ok()?, i.trim().parse().ok()?))
}

/// Intel models (family 6) whose MSR 0x601 carries PL4: Tiger/Rocket/Alder/Raptor/Meteor/Arrow/Lunar Lake.
fn has_pl4_msr() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let eax = std::arch::x86_64::__cpuid(1).eax;
        let family = (eax >> 8) & 0xF;
        let model = ((eax >> 12) & 0xF0) | ((eax >> 4) & 0xF);
        family == 6 && matches!(model, 0x8C | 0x8D | 0xA7 | 0x97 | 0x9A | 0xBE | 0xB7 | 0xBA | 0xBF | 0xAA | 0xAC | 0xB5 | 0xC5 | 0xC6 | 0xBD)
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn init_msr(cores: &[Core]) -> Option<MsrReader> {
    pawnio::set_msr_active(false);
    if !pawnio::is_intel_cpu() {
        pawnio::set_status("Per-core sensors via PawnIO are available for Intel CPUs", None);
        return None;
    }
    if !pawnio::installed() {
        pawnio::set_status("PawnIO driver not installed: per-core CPU temperatures are unavailable", None);
        return None;
    }
    if !super::win::is_elevated() {
        pawnio::set_status("PawnIO is installed, but DMonitor is not running as administrator", None);
        return None;
    }
    let msr = match IntelMsr::open() {
        Ok(m) => m,
        Err(e) => {
            pawnio::set_status("PawnIO error: {}", Some(e.to_string()));
            return None;
        }
    };
    let (g, i) = cores.first().and_then(|c| c.logical.first().copied()).unwrap_or((0, 0));
    let (target, unit) = on_cpu(g, i, || (msr.read(MSR_IA32_TEMPERATURE_TARGET), msr.read(MSR_RAPL_POWER_UNIT)));
    let tjmax = target.map(|v| ((v >> 16) & 0xFF) as f64).filter(|t| *t >= 60.0 && *t <= 130.0).unwrap_or(100.0);
    let power_unit = unit.map(|v| 1.0 / (1u64 << (v & 0xF)) as f64).unwrap_or(0.125);
    pawnio::set_status("Active: per-core temperatures, VID and power limits via PawnIO (TjMax {} °C)", Some(format!("{:.0}", tjmax)));
    pawnio::set_msr_active(true);
    Some(MsrReader { msr, tjmax, power_unit })
}

impl CpuProvider {
    fn core_label(&self, i: usize, core: &Core, pi: &mut usize, ei: &mut usize) -> String {
        if self.hybrid {
            if core.efficiency == self.max_eff {
                *pi += 1;
                format!("P-Core #{}", *pi - 1)
            } else {
                *ei += 1;
                format!("E-Core #{}", *ei - 1)
            }
        } else {
            format!("Core #{}", i)
        }
    }

    fn add_msr_sensors(&self, hw: &mut Hardware) {
        let Some(m) = self.msr.as_ref() else { return };
        let mut temps: Vec<Option<f64>> = Vec::new();
        let mut vids: Vec<Option<f64>> = Vec::new();
        for core in &self.cores {
            let Some(&(g, i)) = core.logical.first() else {
                temps.push(None);
                vids.push(None);
                continue;
            };
            let (t, v) = on_cpu(g, i, || (m.msr.read(MSR_IA32_THERM_STATUS), m.msr.read(MSR_IA32_PERF_STATUS)));
            // Bit 31 = reading valid; bits 22:16 = degrees below TjMax.
            temps.push(t.filter(|v| v & (1 << 31) != 0).map(|v| m.tjmax - ((v >> 16) & 0x7F) as f64));
            // Bits 47:32 = core voltage in 1/8192 V.
            vids.push(v.map(|v| ((v >> 32) & 0xFFFF) as f64 / 8192.0).filter(|v| *v > 0.2 && *v < 2.0));
        }
        let max = |v: &[Option<f64>]| v.iter().flatten().copied().fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));

        let s = hw.add(SensorKind::Temperature, "cores", "Cores (Max)", Unit::Celsius, max(&temps));
        let (mut pi, mut ei) = (0, 0);
        let labels: Vec<String> = self.cores.iter().enumerate().map(|(i, c)| self.core_label(i, c, &mut pi, &mut ei)).collect();
        for (i, t) in temps.iter().enumerate() {
            s.child(&format!("c{}", i), labels[i].clone(), *t);
        }
        let pkg = m.msr.read(MSR_IA32_PACKAGE_THERM_STATUS).map(|v| m.tjmax - ((v >> 16) & 0x7F) as f64);
        if let Some(p) = pkg.filter(|p| *p > 0.0 && *p < 150.0) {
            hw.add(SensorKind::Temperature, "package", "Package", Unit::Celsius, Some(p));
        }

        if vids.iter().any(|v| v.is_some()) {
            let s = hw.add(SensorKind::Voltage, "vid", "VID (Max)", Unit::Volt, max(&vids));
            for (i, v) in vids.iter().enumerate() {
                s.child(&format!("c{}", i), labels[i].clone(), *v);
            }
        }

        if let Some(v) = m.msr.read(MSR_PKG_POWER_LIMIT) {
            let pl1 = (v & 0x7FFF) as f64 * m.power_unit;
            let pl2 = ((v >> 32) & 0x7FFF) as f64 * m.power_unit;
            if pl1 > 0.0 {
                hw.add(SensorKind::Power, "pl1", "Power Max (PL1)", Unit::Watt, Some(pl1));
            }
            if pl2 > 0.0 {
                hw.add(SensorKind::Power, "pl2", "Short Power Max (PL2)", Unit::Watt, Some(pl2));
            }
        }
        // Since Tiger Lake, MSR 0x601 bits 12:0 hold the PL4 peak power limit (in RAPL power units).
        if has_pl4_msr() {
            if let Some(v) = m.msr.read(MSR_VR_CURRENT_CONFIG) {
                let pl4 = (v & 0x1FFF) as f64 * m.power_unit;
                if pl4 > 0.0 {
                    hw.add(SensorKind::Power, "pl4", "Max Peak Power (PL4)", Unit::Watt, Some(pl4));
                }
            }
        }
    }

    pub fn new() -> Self {
        let name = win::reg_string(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString")
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_else(|| "Processor".to_string());
        let cores = topology();
        let max_eff = cores.iter().map(|c| c.efficiency).max().unwrap_or(0);
        let min_eff = cores.iter().map(|c| c.efficiency).min().unwrap_or(0);
        let mut q = PdhQuery::new();
        let (mut perf, mut freq, mut util, mut energy) = (None, None, None, None);
        if let Some(q) = q.as_mut() {
            perf = q.add(r"\Processor Information(*)\% Processor Performance");
            freq = q.add(r"\Processor Information(*)\Processor Frequency");
            util = q.add(r"\Processor Information(*)\% Processor Utility");
            energy = q.add(r"\Energy Meter(*)\Power");
            q.collect();
        }
        let msr = init_msr(&cores);
        Self {
            name,
            cores,
            hybrid: max_eff != min_eff,
            max_eff,
            q,
            perf,
            freq,
            util,
            energy,
            has_dram: false,
            msr,
        }
    }
}

impl Provider for CpuProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        let mut hw = Hardware::new("cpu", self.name.clone(), HardwareKind::Cpu);
        let Some(q) = self.q.as_ref() else {
            out.push(hw);
            return;
        };
        q.collect();

        // ---- Clocks ----
        let perf = self.perf.map(|c| q.array(c)).unwrap_or_default();
        let freq = self.freq.map(|c| q.array(c)).unwrap_or_default();
        let base = freq
            .iter()
            .find(|(n, _)| n == "_Total")
            .map(|(_, v)| *v)
            .or_else(|| freq.first().map(|(_, v)| *v));
        let lookup = |list: &Vec<(String, f64)>, key: (u16, u32)| {
            list.iter().find(|(n, _)| parse_instance(n) == Some(key)).map(|(_, v)| *v)
        };
        if let Some(base) = base {
            let mut core_clocks: Vec<Option<f64>> = Vec::new();
            for core in &self.cores {
                let mut best: Option<f64> = None;
                for &lp in &core.logical {
                    let f = lookup(&freq, lp).unwrap_or(base);
                    if let Some(p) = lookup(&perf, lp) {
                        let c = f * p / 100.0;
                        best = Some(best.map_or(c, |b: f64| b.max(c)));
                    }
                }
                core_clocks.push(best);
            }
            let valid: Vec<f64> = core_clocks.iter().flatten().copied().collect();
            let max = valid.iter().cloned().fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            let avg = (!valid.is_empty()).then(|| valid.iter().sum::<f64>() / valid.len() as f64);
            let s = hw.add(SensorKind::Clock, "cores", "Cores (Max)", Unit::MHz, max);
            let (mut pi, mut ei) = (0, 0);
            for (i, (core, clk)) in self.cores.iter().zip(core_clocks.iter()).enumerate() {
                let label = if self.hybrid {
                    if core.efficiency == self.max_eff {
                        pi += 1;
                        format!("P-Core #{}", pi - 1)
                    } else {
                        ei += 1;
                        format!("E-Core #{}", ei - 1)
                    }
                } else {
                    format!("Core #{}", i)
                };
                s.child(&format!("c{}", i), label, *clk);
            }
            hw.add(SensorKind::Clock, "avg", "Cores (Average)", Unit::MHz, avg);
            hw.add(SensorKind::Clock, "base", "Base Clock", Unit::MHz, Some(base));
        }

        // ---- Utilization ----
        let util = self.util.map(|c| q.array(c)).unwrap_or_default();
        let total = util.iter().find(|(n, _)| n == "_Total").map(|(_, v)| v.min(100.0));
        let s = hw.add(SensorKind::Utilization, "total", "Processor", Unit::Percent, total);
        let mut threads: Vec<((u16, u32), f64)> =
            util.iter().filter_map(|(n, v)| parse_instance(n).map(|k| (k, v.min(100.0)))).collect();
        threads.sort_by_key(|(k, _)| *k);
        for (i, (_, v)) in threads.iter().enumerate() {
            s.child(&format!("t{}", i), format!("CPU #{}", i), Some(*v));
        }

        // ---- Powers (RAPL through Energy Meter, values in mW) ----
        let energy = self.energy.map(|c| q.array(c)).unwrap_or_default();
        let get = |suffix: &str| {
            energy
                .iter()
                .find(|(n, _)| n.to_ascii_uppercase().ends_with(suffix))
                .map(|(_, v)| v / 1000.0)
        };
        if let Some(pkg) = get("_PKG") {
            hw.add(SensorKind::Power, "package", "Package", Unit::Watt, Some(pkg));
        }
        if let Some(pp0) = get("_PP0") {
            hw.add(SensorKind::Power, "cores", "IA Cores", Unit::Watt, Some(pp0));
        }
        if let Some(pp1) = get("_PP1") {
            hw.add(SensorKind::Power, "gt", "GT", Unit::Watt, Some(pp1));
        }
        if let Some(dram) = get("_DRAM") {
            if dram > 0.0 {
                self.has_dram = true;
            }
            if self.has_dram {
                hw.add(SensorKind::Power, "dram", "DRAM", Unit::Watt, Some(dram));
            }
        }

        self.add_msr_sensors(&mut hw);

        hw.tooltip = Some(format!(
            "{} cores / {} threads",
            self.cores.len(),
            self.cores.iter().map(|c| c.logical.len()).sum::<usize>()
        ));
        out.push(hw);
    }
}
