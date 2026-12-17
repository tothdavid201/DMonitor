//! Processor: load from `/proc/stat`, clocks from cpufreq, power from RAPL (powercap).
//! Temperatures come from hwmon (coretemp / k10temp) and are merged in by id "cpu".

use super::super::procfs::{self, CpuTimes};
use super::{read, read_u64, Provider};
use crate::model::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

const SYS_CPU: &str = "/sys/devices/system/cpu";
const POWERCAP: &str = "/sys/class/powercap";

#[derive(Clone, Copy, PartialEq)]
enum CoreType {
    Plain,
    Performance,
    Efficient,
}

struct Core {
    logical: Vec<usize>,
    ty: CoreType,
}

struct Rapl {
    key: String,
    name: String,
    file: PathBuf,
    max_range: u64,
    last: Option<(u64, Instant)>,
}

pub struct CpuProvider {
    name: String,
    cores: Vec<Core>,
    threads: usize,
    prev_total: Option<CpuTimes>,
    prev: BTreeMap<usize, CpuTimes>,
    base_mhz: Option<f64>,
    rapl: Vec<Rapl>,
    limits: Vec<(&'static str, &'static str, f64)>,
}

/// Some(true) readable, Some(false) present but root-only, None no RAPL on this machine.
pub fn rapl_access() -> Option<bool> {
    let dir = super::dir_names(POWERCAP).into_iter().find(|d| d.starts_with("intel-rapl:"))?;
    Some(std::fs::read_to_string(PathBuf::from(POWERCAP).join(dir).join("energy_uj")).is_ok())
}

fn online_cpus() -> Vec<usize> {
    let mut v = read(format!("{}/online", SYS_CPU)).map(|s| procfs::parse_cpu_list(&s)).unwrap_or_default();
    if v.is_empty() {
        v = super::dir_names(SYS_CPU).iter().filter_map(|n| n.strip_prefix("cpu")?.parse().ok()).collect();
    }
    v.sort_unstable();
    v
}

fn topology(cpus: &[usize]) -> Vec<Core> {
    let atom: Vec<usize> = read("/sys/devices/cpu_atom/cpus").map(|s| procfs::parse_cpu_list(&s)).unwrap_or_default();
    let hybrid = !atom.is_empty() && read("/sys/devices/cpu_core/cpus").is_some();
    // (package, core id) -> logical CPUs, in order of first appearance.
    let mut order: Vec<(u64, u64)> = Vec::new();
    let mut map: BTreeMap<(u64, u64), Vec<usize>> = BTreeMap::new();
    for &c in cpus {
        let t = PathBuf::from(format!("{}/cpu{}/topology", SYS_CPU, c));
        let key = match (read_u64(t.join("physical_package_id")), read_u64(t.join("core_id"))) {
            (Some(p), Some(id)) => (p, id),
            _ => (u64::MAX, c as u64), // no topology (some VMs): one core per CPU
        };
        if !map.contains_key(&key) {
            order.push(key);
        }
        map.entry(key).or_default().push(c);
    }
    order
        .into_iter()
        .map(|k| {
            let logical = map.remove(&k).unwrap_or_default();
            let ty = if !hybrid {
                CoreType::Plain
            } else if logical.iter().all(|c| atom.contains(c)) {
                CoreType::Efficient
            } else {
                CoreType::Performance
            };
            Core { logical, ty }
        })
        .collect()
}

fn rapl_domains(intel: bool) -> Vec<Rapl> {
    let mut out = Vec::new();
    let dirs: Vec<String> = super::dir_names(POWERCAP).into_iter().filter(|d| d.starts_with("intel-rapl:")).collect();
    let packages = dirs.iter().filter(|d| read(PathBuf::from(POWERCAP).join(d).join("name")).map(|n| n.starts_with("package")).unwrap_or(false)).count();
    for d in dirs {
        let p = PathBuf::from(POWERCAP).join(&d);
        let Some(raw) = read(p.join("name")) else { continue };
        let idx = d.split(':').nth(1).unwrap_or("0").to_string();
        let multi = packages > 1;
        let (key, name) = match raw.as_str() {
            n if n.starts_with("package") => {
                let i = n.trim_start_matches("package-");
                (format!("package{}", if multi { i } else { "" }), if multi { format!("Package #{}", i) } else { "Package".to_string() })
            }
            "core" => (format!("cores{}", if multi { idx.as_str() } else { "" }), if intel { "IA Cores".into() } else { "Cores".into() }),
            "uncore" => (format!("gt{}", if multi { idx.as_str() } else { "" }), if intel { "GT".into() } else { "Uncore".into() }),
            "dram" => (format!("dram{}", if multi { idx.as_str() } else { "" }), "DRAM".into()),
            "psys" => ("psys".into(), "Platform (PSys)".into()),
            other => (format!("rapl_{}", other), procfs::pretty_label(other)),
        };
        out.push(Rapl { key, name, file: p.join("energy_uj"), max_range: read_u64(p.join("max_energy_range_uj")).unwrap_or(0), last: None });
    }
    out
}

/// PL1 / PL2 / PL4 of the first package (constraint files are readable without root).
fn power_limits() -> Vec<(&'static str, &'static str, f64)> {
    let mut out = Vec::new();
    let Some(d) = super::dir_names(POWERCAP).into_iter().find(|d| d.starts_with("intel-rapl:") && d.matches(':').count() == 1) else { return out };
    let p = PathBuf::from(POWERCAP).join(d);
    for i in 0..4 {
        let Some(name) = read(p.join(format!("constraint_{}_name", i))) else { continue };
        let Some(uw) = read_u64(p.join(format!("constraint_{}_power_limit_uw", i))) else { continue };
        if uw == 0 {
            continue;
        }
        let w = uw as f64 / 1e6;
        match name.as_str() {
            "long_term" => out.push(("pl1", "Power Max (PL1)", w)),
            "short_term" => out.push(("pl2", "Short Power Max (PL2)", w)),
            "peak_power" => out.push(("pl4", "Max Peak Power (PL4)", w)),
            _ => {}
        }
    }
    out
}

impl CpuProvider {
    pub fn new() -> Self {
        let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let name = procfs::parse_cpu_model(&cpuinfo).map(|n| n.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_else(|| "Processor".into());
        let cpus = online_cpus();
        let cores = topology(&cpus);
        let base_mhz = read_u64(format!("{}/cpu0/cpufreq/base_frequency", SYS_CPU)).map(|k| k as f64 / 1000.0);
        let intel = cpuinfo.contains("GenuineIntel");
        let mut p = Self { name, threads: cpus.len(), cores, prev_total: None, prev: BTreeMap::new(), base_mhz, rapl: rapl_domains(intel), limits: power_limits() };
        p.sample_load(); // first reading, so the next one has a delta
        for r in &mut p.rapl {
            r.last = read_u64(&r.file).map(|e| (e, Instant::now()));
        }
        p
    }

    /// (total load, per logical CPU load)
    fn sample_load(&mut self) -> (Option<f64>, BTreeMap<usize, f64>) {
        let text = std::fs::read_to_string("/proc/stat").unwrap_or_default();
        let (total, cpus) = procfs::parse_stat(&text);
        let mut per = BTreeMap::new();
        for (n, t) in cpus {
            if let Some(prev) = self.prev.insert(n, t) {
                if let Some(l) = t.load_since(&prev) {
                    per.insert(n, l);
                }
            }
        }
        let tot = match (total, self.prev_total) {
            (Some(t), Some(p)) => t.load_since(&p),
            _ => None,
        };
        if total.is_some() {
            self.prev_total = total;
        }
        (tot, per)
    }

    /// Current clock of each logical CPU in MHz.
    fn clocks(&self) -> BTreeMap<usize, f64> {
        let mut m = BTreeMap::new();
        for c in self.cores.iter().flat_map(|c| &c.logical) {
            if let Some(k) = read_u64(format!("{}/cpu{}/cpufreq/scaling_cur_freq", SYS_CPU, c)) {
                m.insert(*c, k as f64 / 1000.0);
            }
        }
        if m.is_empty() {
            // No cpufreq (virtual machines, some ARM boards): /proc/cpuinfo still has a value.
            let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
            m.extend(procfs::parse_cpuinfo_mhz(&text));
        }
        m
    }
}

impl Provider for CpuProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        let mut hw = Hardware::new("cpu", self.name.clone(), HardwareKind::Cpu);

        // ---- Clocks ----
        let clocks = self.clocks();
        if !clocks.is_empty() {
            let core_clocks: Vec<Option<f64>> = self.cores.iter().map(|c| c.logical.iter().filter_map(|l| clocks.get(l)).cloned().fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))).collect();
            let valid: Vec<f64> = core_clocks.iter().flatten().copied().collect();
            let max = valid.iter().cloned().fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            let avg = (!valid.is_empty()).then(|| valid.iter().sum::<f64>() / valid.len() as f64);
            let s = hw.add(SensorKind::Clock, "cores", "Cores (Max)", Unit::MHz, max);
            let (mut pi, mut ei) = (0, 0);
            for (i, (core, clk)) in self.cores.iter().zip(core_clocks.iter()).enumerate() {
                let label = match core.ty {
                    CoreType::Performance => {
                        pi += 1;
                        format!("P-Core #{}", pi - 1)
                    }
                    CoreType::Efficient => {
                        ei += 1;
                        format!("E-Core #{}", ei - 1)
                    }
                    CoreType::Plain => format!("Core #{}", i),
                };
                s.child(&format!("c{}", i), label, *clk);
            }
            hw.add(SensorKind::Clock, "avg", "Cores (Average)", Unit::MHz, avg);
            if let Some(b) = self.base_mhz {
                hw.add(SensorKind::Clock, "base", "Base Clock", Unit::MHz, Some(b));
            }
        }

        // ---- Utilization ----
        let (total, per) = self.sample_load();
        let s = hw.add(SensorKind::Utilization, "total", "Processor", Unit::Percent, total);
        for (i, (_, v)) in per.iter().enumerate() {
            s.child(&format!("t{}", i), format!("CPU #{}", i), Some(*v));
        }

        // ---- Powers (RAPL energy counters, µJ) ----
        for r in &mut self.rapl {
            let Some(e) = read_u64(&r.file) else { continue };
            let now = Instant::now();
            if let Some((prev, t)) = r.last {
                let dt = now.duration_since(t).as_secs_f64();
                hw.add(SensorKind::Power, &r.key, r.name.clone(), Unit::Watt, procfs::rapl_watts(prev, e, r.max_range, dt));
            }
            // A dropped step still moves the baseline, so the next tick reads normally.
            r.last = Some((e, now));
        }
        for &(key, name, w) in &self.limits {
            hw.add(SensorKind::Power, key, name, Unit::Watt, Some(w));
        }

        hw.tooltip = Some(format!("{} cores / {} threads", self.cores.len(), self.threads));
        out.push(hw);
    }
}
