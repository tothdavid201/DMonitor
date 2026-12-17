//! macOS providers, all without a driver or administrator rights:
//! * sysinfo: CPU load and clocks, memory, volumes (space, read/write rates), network,
//!   GPU load / memory, and temperatures (SMC keys on Intel, IOHID sensors on Apple silicon);
//! * the SMC directly for fan speeds, total system power and (Intel) CPU package power;
//! * the battery provider shared with the other platforms.
//!
//! Not available on macOS: CPU package power on Apple silicon and per-core voltages (Apple
//! exposes them only to `powermetrics`, which needs root) and drive health (SMART). Intel
//! Macs also give per-core temperatures and named fans through the SMC (`smc.rs`).

mod smc;

use super::Provider;
use crate::model::*;
use std::collections::{HashMap, HashSet};
use sysinfo::{Components, Disks, Gpus, Networks, System};

pub fn create_all() -> Vec<Box<dyn Provider>> {
    vec![Box::new(MacProvider::new()), Box::new(super::battery::BatteryProvider::new()), Box::new(smc::SmcProvider::new())]
}

pub fn access_status() -> String {
    crate::i18n::t("No driver or administrator rights needed. Drive health is not available on macOS, CPU power only on Intel Macs.").to_string()
}

/// `hw.model`, e.g. "Mac14,2" or "MacBookPro16,1".
pub(crate) fn model_id() -> Option<String> {
    let mut buf = [0u8; 128];
    let mut len = buf.len();
    let r = unsafe { libc::sysctlbyname(c"hw.model".as_ptr(), buf.as_mut_ptr() as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0) };
    if r != 0 || len == 0 {
        return None;
    }
    let end = buf[..len].iter().position(|&b| b == 0).unwrap_or(len);
    Some(String::from_utf8_lossy(&buf[..end]).trim().to_string()).filter(|s| !s.is_empty())
}

pub(crate) fn board_name() -> String {
    model_id().map(|m| format!("Apple {}", m)).unwrap_or_else(|| "Mac".into())
}

#[derive(Clone, Copy, PartialEq)]
enum TempTarget {
    CpuCores,
    CpuSoc,
    Cpu,
    Gpu,
    Storage,
    Battery,
    Board,
}

/// Where a sensor label belongs (Intel SMC names and Apple silicon IOHID names).
fn temp_target(label: &str) -> TempTarget {
    let l = label.to_ascii_lowercase();
    if l.contains("pacc") || l.contains("eacc") {
        TempTarget::CpuCores
    } else if l.contains("tdie") || l.contains("tdev") || l.starts_with("pmu") || l.starts_with("soc") {
        TempTarget::CpuSoc
    } else if l.contains("cpu") || l.contains("peci") {
        TempTarget::Cpu
    } else if l.contains("gpu") {
        TempTarget::Gpu
    } else if l.contains("nand") || l.contains("ssd") || l.contains("nvme") {
        TempTarget::Storage
    } else if l.contains("battery") || l.contains("gas gauge") {
        TempTarget::Battery
    } else {
        TempTarget::Board
    }
}

fn key_of(label: &str) -> String {
    label.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// Sensors that share a label (two "Battery" sensors) get a number each, so their keys and
/// names stay apart.
fn numbered(list: &mut [(String, f64)]) {
    let labels: Vec<String> = list.iter().map(|x| x.0.clone()).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (label, _) in list.iter_mut() {
        if labels.iter().filter(|l| **l == *label).count() > 1 {
            let n = seen.entry(label.clone()).or_insert(0);
            *n += 1;
            *label = format!("{} #{}", label, n);
        }
    }
}

/// The ports' names macOS shows ("Wi-Fi", "Thunderbolt 1") by device ("en0", "en1").
fn port_names() -> HashMap<String, String> {
    let out = std::process::Command::new("/usr/sbin/networksetup").arg("-listallhardwareports").output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    parse_ports(&text)
}

fn parse_ports(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut port: Option<String> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Hardware Port: ") {
            port = Some(p.trim().to_string());
        } else if let (Some(d), Some(p)) = (line.strip_prefix("Device: "), port.take()) {
            map.insert(d.trim().to_string(), p);
        }
    }
    map
}

fn max_of(v: &[(String, f64)]) -> Option<f64> {
    v.iter().map(|x| x.1).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
}

/// Many sensors of one kind → "<title> (Max)" with the sensors as children; few → plain rows.
fn add_temps(hw: &mut Hardware, key: &str, title: &str, list: &[(String, f64)]) {
    if list.len() >= 3 {
        let s = hw.add(SensorKind::Temperature, key, format!("{} (Max)", title), Unit::Celsius, max_of(list));
        for (label, v) in list {
            s.child(&key_of(label), label.clone(), Some(*v));
        }
    } else {
        for (label, v) in list {
            hw.add(SensorKind::Temperature, &key_of(label), label.clone(), Unit::Celsius, Some(*v));
        }
    }
}

/// Memory in use as Activity Monitor counts it ("Memory Used"): app memory (anonymous pages
/// that are not purgeable), wired memory and the compressor's pages, in bytes. sysinfo's
/// "available" also counts the file cache and purgeable memory as free, so a busy Mac
/// looked almost empty (a 16 GB MacBook Pro at 68 % in Activity Monitor showed 28 %).
#[allow(deprecated)] // libc points to the mach2 crate for these; the calls are unchanged.
fn used_bytes() -> Option<u64> {
    // Every mach_host_self() adds a reference to the host port that is never given back, so
    // the port is fetched once for the whole run.
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut info: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let r = unsafe { libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut info as *mut libc::vm_statistics64 as libc::host_info64_t, &mut count) };
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if r != libc::KERN_SUCCESS || page <= 0 {
        return None;
    }
    Some(used_pages(&info) * page as u64)
}

fn used_pages(v: &libc::vm_statistics64) -> u64 {
    let app = u64::from(v.internal_page_count).saturating_sub(u64::from(v.purgeable_count));
    app + u64::from(v.wire_count) + u64::from(v.compressor_page_count)
}

/// Seconds on a clock that keeps running while the Mac sleeps. std's Instant stops then, so
/// the bytes moved during a sleep (Power Nap, Time Machine) were divided by one awake second.
fn clock_secs() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}

/// Longest gap between two samples that still gives a rate (refresh is at most 10 s).
const MAX_RATE_GAP_S: f64 = 60.0;

/// The time a rate is taken over, or None when the gap was a sleep or a stall: an average over
/// it is no live speed (and would stick in Max), so that tick shows no rate.
fn rate_window(dt: f64) -> Option<f64> {
    (dt.is_finite() && dt <= MAX_RATE_GAP_S).then_some(dt.max(0.001))
}

pub struct MacProvider {
    sys: Option<System>,
    disks: Option<Disks>,
    nets: Option<Networks>,
    comps: Option<Components>,
    gpus: Option<Gpus>,
    cpu_name: String,
    totals: HashMap<String, (f64, f64)>,
    /// "Wi-Fi" for "en0" and so on (read once).
    ports: HashMap<String, String>,
    /// Mount points of the volumes read last tick: a volume sysinfo just found reports all its
    /// I/O since it was attached as one step, so it gets no rate before its second reading.
    io_seen: HashSet<String>,
    /// `clock_secs()` of the last sample.
    last: f64,
    ticks: u64,
}

impl MacProvider {
    pub fn new() -> Self {
        let mut sys = System::new().ok();
        if let Some(s) = sys.as_mut() {
            s.refresh_cpu_all();
            s.refresh_memory();
        }
        let cpu_name = sys.as_ref().and_then(|s| s.cpus().first().map(|c| c.brand().trim().to_string())).filter(|n| !n.is_empty()).unwrap_or_else(|| "Processor".into());
        Self {
            sys,
            disks: Disks::new_with_refreshed_list().ok(),
            nets: Networks::new_with_refreshed_list().ok(),
            comps: Components::new_with_refreshed_list().ok(),
            gpus: Gpus::new_with_refreshed_list().ok(),
            cpu_name,
            totals: HashMap::new(),
            ports: port_names(),
            io_seen: HashSet::new(),
            last: clock_secs(),
            ticks: 0,
        }
    }
}

impl Provider for MacProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        self.ticks += 1;
        let now = clock_secs();
        let rate_dt = rate_window(now - self.last);
        self.last = now;

        // ---- temperatures, sorted by device ----
        let mut temps: HashMap<u8, Vec<(String, f64)>> = HashMap::new();
        if let Some(c) = self.comps.as_mut() {
            c.refresh(self.ticks.is_multiple_of(30));
            for comp in c.iter() {
                let Some(t) = comp.temperature().map(|t| t as f64).filter(|t| (-40.0..150.0).contains(t) && *t != 0.0) else { continue };
                temps.entry(temp_target(comp.label()) as u8).or_default().push((comp.label().to_string(), t));
            }
            for v in temps.values_mut() {
                v.sort_by_key(|x| super::natural_key(&x.0));
                numbered(v);
            }
        }
        let take = |t: &mut HashMap<u8, Vec<(String, f64)>>, k: TempTarget| t.remove(&(k as u8)).unwrap_or_default();

        // ---- CPU ----
        if let Some(sys) = self.sys.as_mut() {
            sys.refresh_cpu_all();
            sys.refresh_memory();
            let mut hw = Hardware::new("cpu", self.cpu_name.clone(), HardwareKind::Cpu);
            add_temps(&mut hw, "cores", "Cores", &take(&mut temps, TempTarget::CpuCores));
            add_temps(&mut hw, "soc", "SoC", &take(&mut temps, TempTarget::CpuSoc));
            add_temps(&mut hw, "cpu", "CPU", &take(&mut temps, TempTarget::Cpu));
            let cpus = sys.cpus();
            // macOS only reports the rated maximum (sysctl / IOKit), never the live clock, so it
            // goes in the tooltip instead of a sensor that would look live.
            let rated = cpus.iter().map(|c| c.frequency()).max().unwrap_or(0);
            let s = hw.add(SensorKind::Utilization, "total", "Processor", Unit::Percent, Some(sys.global_cpu_usage() as f64));
            for (i, c) in cpus.iter().enumerate() {
                s.child(&format!("t{}", i), format!("CPU #{}", i), Some(c.usage() as f64));
            }
            let phys = System::physical_core_count().unwrap_or(cpus.len());
            hw.tooltip = Some(if rated > 0 {
                format!("{} cores / {} threads  ·  up to {:.2} GHz", phys, cpus.len(), rated as f64 / 1000.0)
            } else {
                format!("{} cores / {} threads", phys, cpus.len())
            });
            out.push(hw);

            // ---- Memory ----
            const GB: f64 = 1024.0 * 1024.0 * 1024.0;
            let total = sys.total_memory() as f64 / GB;
            if total > 0.0 {
                let used = match used_bytes() {
                    Some(b) => (b as f64 / GB).min(total),
                    None => (total - sys.available_memory() as f64 / GB).max(0.0),
                };
                let avail = (total - used).max(0.0);
                let mut hw = Hardware::new("memory", format!("System Memory ({:.0} GB)", total.round()), HardwareKind::Memory);
                hw.add(SensorKind::Utilization, "load", "Physical Memory", Unit::Percent, Some(used / total * 100.0));
                let swap_total = sys.total_swap() as f64 / GB;
                if swap_total > 0.0 {
                    hw.add(SensorKind::Utilization, "swap", "Swap", Unit::Percent, Some(sys.used_swap() as f64 / GB / swap_total * 100.0));
                }
                hw.add(SensorKind::Data, "used", "Used Memory", Unit::GigaByte, Some(used));
                hw.add(SensorKind::Data, "avail", "Available Memory", Unit::GigaByte, Some(avail));
                if swap_total > 0.0 {
                    hw.add(SensorKind::Data, "swap_used", "Swap Used", Unit::GigaByte, Some(sys.used_swap() as f64 / GB));
                }
                out.push(hw);
            }
        }

        // ---- GPU ----
        let gpu_temps = take(&mut temps, TempTarget::Gpu);
        if let Some(g) = self.gpus.as_mut() {
            g.refresh(self.ticks.is_multiple_of(30));
            for (i, gpu) in g.iter().enumerate() {
                let name = gpu.model().map(str::to_string).filter(|m| !m.is_empty()).unwrap_or_else(|| "GPU".into());
                let mut hw = Hardware::new(format!("gpu/{}", i), name, HardwareKind::Gpu);
                if i == 0 {
                    add_temps(&mut hw, "gpu", "GPU", &gpu_temps);
                }
                if let Some(u) = gpu.usage() {
                    hw.add(SensorKind::Utilization, "gpu", "GPU", Unit::Percent, Some(u as f64));
                }
                if let (Some(u), Some(t)) = (gpu.used_memory(), gpu.total_memory().filter(|&t| t > 0)) {
                    hw.add(SensorKind::Utilization, "vram", "Memory", Unit::Percent, Some(u as f64 / t as f64 * 100.0));
                }
                if let Some(u) = gpu.used_memory() {
                    hw.add(SensorKind::Utilization, "dedicated", "GPU Memory", Unit::MegaByte, Some(u as f64 / 1048576.0));
                }
                out.push(hw);
            }
        }

        // ---- Volumes ----
        // APFS keeps the sealed system volume ("/") and its data volume (/System/Volumes/Data)
        // in one container: both report the container's size, free space and I/O, so a
        // container is listed once, under "/" when it holds the system.
        let storage_temps = take(&mut temps, TempTarget::Storage);
        if let Some(d) = self.disks.as_mut() {
            d.refresh(self.ticks.is_multiple_of(30));
            let list: Vec<&sysinfo::Disk> = d.iter().collect();
            let io_seen = std::mem::replace(&mut self.io_seen, list.iter().map(|x| x.mount_point().to_string_lossy().to_string()).collect());
            let mut order: Vec<usize> = (0..list.len()).collect();
            order.sort_by_key(|&i| list[i].mount_point() != std::path::Path::new("/"));
            let mut seen: Vec<(u64, u64)> = Vec::new();
            for (n, i) in order.into_iter().enumerate() {
                let disk = list[i];
                let (total, free) = (disk.total_space(), disk.available_space());
                if total > 0 && seen.iter().any(|&(t, f)| t == total && f.abs_diff(free) < 1 << 30) {
                    continue;
                }
                seen.push((total, free));
                let mount = disk.mount_point().to_string_lossy().to_string();
                let name = disk.name().to_string_lossy().to_string();
                let mut hw = Hardware::new(format!("disk/{}", mount), if name.is_empty() { mount.clone() } else { name }, HardwareKind::Storage);
                hw.tooltip = Some(format!("{}  ·  {}", mount, disk.file_system().to_string_lossy()));
                if n == 0 {
                    for (label, v) in &storage_temps {
                        hw.add(SensorKind::Temperature, &key_of(label), label.clone(), Unit::Celsius, Some(*v));
                    }
                }
                if total > 0 {
                    hw.add(SensorKind::Utilization, "used_0", format!("Used Space ({})", mount), Unit::Percent, Some(total.saturating_sub(free) as f64 / total as f64 * 100.0));
                    hw.add(SensorKind::Data, "free_0", format!("Available Capacity ({})", mount), Unit::GigaByte, Some(free as f64 / 1e9));
                }
                if self.ticks > 1 {
                    let u = disk.usage();
                    let rate = |bytes: u64| rate_dt.filter(|_| io_seen.contains(&mount)).map(|dt| bytes as f64 / dt / 1e6);
                    hw.add(SensorKind::Throughput, "rrate", "Read Rate", Unit::MBps, rate(u.read_bytes));
                    hw.add(SensorKind::Throughput, "wrate", "Write Rate", Unit::MBps, rate(u.written_bytes));
                }
                out.push(hw);
            }
        }

        // ---- Network ----
        if let Some(n) = self.nets.as_mut() {
            n.refresh(true);
            let mut names: Vec<_> = n.iter().map(|(k, v)| (k.to_string_lossy().to_string(), v.received(), v.transmitted())).collect();
            names.sort();
            for (name, rx, tx) in names {
                if name.starts_with("lo") {
                    continue;
                }
                // Bytes per second; none for a tick after a sleep (the bytes still count in the totals).
                let (down, up) = if self.ticks > 1 { (rate_dt.map(|dt| rx as f64 / dt), rate_dt.map(|dt| tx as f64 / dt)) } else { (Some(0.0), Some(0.0)) };
                let t = self.totals.entry(name.clone()).or_insert((0.0, 0.0));
                if self.ticks > 1 {
                    t.0 += rx as f64;
                    t.1 += tx as f64;
                }
                // en* are the Wi-Fi / Ethernet ports; Thunderbolt ports, tunnels, bridges and AWDL
                // only once they carried traffic.
                let port = self.ports.get(&name);
                let idle_port = !name.starts_with("en") || port.is_some_and(|p| p.starts_with("Thunderbolt"));
                if idle_port && t.0 + t.1 < 1.0 {
                    continue;
                }
                let title = match port {
                    Some(p) => format!("{} ({})", p, name),
                    None => name.clone(),
                };
                let mut hw = Hardware::new(format!("net/{}", name), title, HardwareKind::Network);
                hw.add(SensorKind::Throughput, "down", "Download Speed", Unit::Mbps, down.map(|v| v * 8.0 / 1e6));
                hw.add(SensorKind::Throughput, "up", "Upload Speed", Unit::Mbps, up.map(|v| v * 8.0 / 1e6));
                hw.add(SensorKind::Data, "down_total", "Downloaded (session)", Unit::MegaByte, Some(t.0 / 1e6));
                hw.add(SensorKind::Data, "up_total", "Uploaded (session)", Unit::MegaByte, Some(t.1 / 1e6));
                out.push(hw);
            }
        }

        // ---- Battery and the rest ----
        let mut bat = take(&mut temps, TempTarget::Battery);
        // The battery provider's gauge reading is "Battery" too: this one is the SMC's.
        for (label, _) in bat.iter_mut().filter(|(l, _)| l == "Battery") {
            *label = "Battery (SMC)".to_string();
        }
        if !bat.is_empty() {
            // Same id as the battery provider, so these merge into the battery.
            let mut hw = Hardware::new("battery0", "", HardwareKind::Battery);
            add_temps(&mut hw, "battery", "Battery", &bat);
            out.push(hw);
        }
        let board = take(&mut temps, TempTarget::Board);
        if !board.is_empty() {
            let mut hw = Hardware::new("mainboard", board_name(), HardwareKind::Mainboard);
            for (label, v) in &board {
                hw.add(SensorKind::Temperature, &key_of(label), label.clone(), Unit::Celsius, Some(*v));
            }
            out.push(hw);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn used_memory_counts_app_wired_and_compressed() {
        // vm_stat on a 16 GB MacBookPro11,3: anonymous 1 997 562, purgeable 345 633,
        // wired 952 792, occupied by compressor 243 162 pages of 4 KiB -> 10.86 GiB (68 %).
        let mut v: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
        v.internal_page_count = 1_997_562;
        v.purgeable_count = 345_633;
        v.wire_count = 952_792;
        v.compressor_page_count = 243_162;
        assert_eq!(super::used_pages(&v), 2_847_883);
        let gib = super::used_pages(&v) as f64 * 4096.0 / (1u64 << 30) as f64;
        assert!((gib - 10.86).abs() < 0.01, "{gib}");
    }

    #[test]
    fn the_live_figure_is_within_the_machine() {
        let used = super::used_bytes().expect("host_statistics64");
        let total = sysinfo::System::new().ok().map(|mut s| {
            s.refresh_memory();
            s.total_memory()
        });
        if let Some(total) = total {
            assert!(used > 0 && used <= total, "{used} of {total}");
        }
    }

    #[test]
    fn rates_skip_sleeps_and_stalls() {
        assert_eq!(super::rate_window(1.0), Some(1.0));
        assert_eq!(super::rate_window(10.0), Some(10.0));
        assert_eq!(super::rate_window(0.0), Some(0.001));
        // A sleep of an hour, or a stalled clock reading
        assert_eq!(super::rate_window(3600.0), None);
        assert_eq!(super::rate_window(f64::NAN), None);
        // The clock reads and never runs back
        let a = super::clock_secs();
        assert!(super::clock_secs() >= a && a > 0.0);
    }

    #[test]
    fn shared_labels_get_numbers() {
        let mut v = vec![("Battery".to_string(), 38.3), ("Battery".to_string(), 31.1), ("Gas Gauge".to_string(), 30.0)];
        super::numbered(&mut v);
        let labels: Vec<&str> = v.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(labels, ["Battery #1", "Battery #2", "Gas Gauge"]);
    }

    #[test]
    fn ports_are_named_by_device() {
        let text = "\nHardware Port: Thunderbolt Bridge\nDevice: bridge0\n\nHardware Port: Wi-Fi\nDevice: en0\n\nHardware Port: Thunderbolt 1\nDevice: en1\n";
        let m = super::parse_ports(text);
        assert_eq!(m.get("en0").map(String::as_str), Some("Wi-Fi"));
        assert_eq!(m.get("en1").map(String::as_str), Some("Thunderbolt 1"));
        assert_eq!(m.get("bridge0").map(String::as_str), Some("Thunderbolt Bridge"));
    }
}
