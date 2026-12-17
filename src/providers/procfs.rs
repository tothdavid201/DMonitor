//! Parsers for Linux `/proc` and `/sys` text formats. Pure functions (no file access),
//! so they are unit-tested on every platform.

use std::collections::HashMap;

/// Jiffies of one `cpu` line of `/proc/stat`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

impl CpuTimes {
    /// Load in percent between two readings.
    pub fn load_since(&self, prev: &CpuTimes) -> Option<f64> {
        let dt = self.total.checked_sub(prev.total)?;
        let db = self.busy.checked_sub(prev.busy)?;
        (dt > 0).then(|| (db as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
    }
}

/// Longest gap between two RAPL readings that still counts (refresh is at most 10 s); over it
/// the counter may have wrapped more than once.
const RAPL_MAX_GAP_S: f64 = 60.0;
/// No CPU power domain draws more; a higher value is a counter that was reset or jumped.
const RAPL_MAX_W: f64 = 1000.0;

/// Watts between two RAPL `energy_uj` readings `dt` seconds apart (the counter wraps at
/// `max_range_uj`). None when the step is no real reading: too short to measure, too long, or
/// implausible, as after a suspend, where the monotonic clock stood still while the counter kept
/// counting or was reset (which reads as a wrap).
pub fn rapl_watts(prev_uj: u64, now_uj: u64, max_range_uj: u64, dt: f64) -> Option<f64> {
    if !(0.05..=RAPL_MAX_GAP_S).contains(&dt) {
        return None;
    }
    let de = if now_uj >= prev_uj { now_uj - prev_uj } else { now_uj.saturating_add(max_range_uj.saturating_sub(prev_uj)) };
    let w = de as f64 / 1e6 / dt;
    (w.is_finite() && (0.0..=RAPL_MAX_W).contains(&w)).then_some(w)
}

/// `/proc/stat`: the total line and each `cpuN` line (N = logical CPU number).
pub fn parse_stat(text: &str) -> (Option<CpuTimes>, Vec<(usize, CpuTimes)>) {
    let mut total = None;
    let mut cpus = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(head) = it.next() else { continue };
        let Some(rest) = head.strip_prefix("cpu") else { continue };
        let v: Vec<u64> = it.map_while(|x| x.parse().ok()).collect();
        if v.len() < 4 {
            continue;
        }
        // user nice system idle iowait irq softirq steal (guest time is already in user/nice)
        let sum: u64 = v.iter().take(8).sum();
        let idle = v[3] + v.get(4).copied().unwrap_or(0);
        let t = CpuTimes { busy: sum.saturating_sub(idle), total: sum };
        if rest.is_empty() {
            total = Some(t);
        } else if let Ok(n) = rest.parse() {
            cpus.push((n, t));
        }
    }
    (total, cpus)
}

/// `btime` of `/proc/stat`: boot time in seconds since the epoch.
pub fn parse_btime(text: &str) -> Option<i64> {
    text.lines().find_map(|l| l.strip_prefix("btime").and_then(|v| v.trim().parse().ok()))
}

/// `/proc/meminfo` as name → kB.
pub fn parse_meminfo(text: &str) -> HashMap<String, u64> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.split_whitespace().next()?.parse().ok()?))
        })
        .collect()
}

/// `/proc/net/dev`: (interface, received bytes, sent bytes).
pub fn parse_net_dev(text: &str) -> Vec<(String, u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let v: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (v.len() >= 9).then(|| (name.trim().to_string(), v[0], v[8]))
        })
        .collect()
}

/// `/sys/block/<dev>/stat` (same fields as `/proc/diskstats` after the name).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskStat {
    pub reads: u64,
    pub read_sectors: u64,
    pub read_ms: u64,
    pub writes: u64,
    pub write_sectors: u64,
    pub write_ms: u64,
    pub io_ms: u64,
}

pub fn parse_block_stat(text: &str) -> Option<DiskStat> {
    let v: Vec<u64> = text.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (v.len() >= 10).then(|| DiskStat { reads: v[0], read_sectors: v[2], read_ms: v[3], writes: v[4], write_sectors: v[6], write_ms: v[7], io_ms: v[9] })
}

/// CPU list format of sysfs: `0-3,8,10-11`.
pub fn parse_cpu_list(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.trim().split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    if b >= a && b - a < 4096 {
                        out.extend(a..=b);
                    }
                }
            }
            None => {
                if let Ok(n) = part.parse() {
                    out.push(n);
                }
            }
        }
    }
    out
}

/// `model name` (x86) or `Model` / `Hardware` (ARM) from `/proc/cpuinfo`.
pub fn parse_cpu_model(text: &str) -> Option<String> {
    for key in ["model name", "Model", "Hardware", "cpu model"] {
        if let Some(v) = text.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == key).then(|| v.trim().to_string())
        }) {
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// `cpu MHz` per `processor` from `/proc/cpuinfo` (used when cpufreq is missing, e.g. in VMs).
pub fn parse_cpuinfo_mhz(text: &str) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let mut cur: Option<usize> = None;
    for l in text.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        match k.trim() {
            "processor" => cur = v.trim().parse().ok(),
            "cpu MHz" => {
                if let (Some(n), Ok(mhz)) = (cur, v.trim().parse::<f64>()) {
                    out.push((n, mhz));
                }
            }
            _ => {}
        }
    }
    out
}

/// One line of `/proc/self/mounts`: (device, mount point, file system type).
pub fn parse_mounts(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            Some((unescape_mount(it.next()?), unescape_mount(it.next()?), it.next()?.to_string()))
        })
        .collect()
}

/// Mount table fields escape spaces and friends as `\040`-style octal.
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            let v = (b[i + 1] - b'0') as u32 * 64 + (b[i + 2] - b'0') as u32 * 8 + (b[i + 3] - b'0') as u32;
            out.push(v as u8);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A mount point as shown in sensor names, which end up in screenshots, logs and reports:
/// without the login name that desktop mounts carry. `/run/media/<user>/USB` and
/// `/media/<user>/USB` → `USB`, `/home/<user>/data` → `~/data`; others stay as they are.
pub fn mount_label(mnt: &str) -> String {
    for base in ["/run/media/", "/media/"] {
        if let Some((user, rest)) = mnt.strip_prefix(base).and_then(|r| r.split_once('/')) {
            if !user.is_empty() && !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    if let Some(r) = mnt.strip_prefix("/home/").filter(|r| !r.is_empty()) {
        return match r.split_once('/') {
            Some((_, rest)) => format!("~/{}", rest),
            None => "~".to_string(),
        };
    }
    mnt.to_string()
}

/// Device name from a `pci.ids` database (`/usr/share/hwdata/pci.ids` and friends).
pub fn pci_ids_lookup(db: &str, vendor: u16, device: u16) -> Option<String> {
    let v = format!("{:04x}", vendor);
    let d = format!("{:04x}", device);
    // The id in the first 4 bytes; a line whose 4th byte falls inside a non-ASCII character has
    // none (and must not be sliced there).
    let id_is = |l: &str, id: &str| l.len() > 4 && l.get(..4).is_some_and(|p| p.eq_ignore_ascii_case(id));
    let mut in_vendor = false;
    for line in db.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                return None; // next vendor: not found
            }
            in_vendor = id_is(line, &v);
            continue;
        }
        if in_vendor && !line.starts_with("\t\t") {
            let l = &line[1..];
            if id_is(l, &d) {
                return Some(l[4..].trim().to_string());
            }
        }
    }
    None
}

/// Readable GPU name from a vendor id and a `pci.ids` device name:
/// `Navi 22 [Radeon RX 6700 XT]` → `AMD Radeon RX 6700 XT`.
pub fn gpu_display_name(vendor: u16, device_name: &str) -> String {
    let brand = match vendor {
        0x1002 => "AMD",
        0x10de => "NVIDIA",
        0x8086 => "Intel",
        _ => "",
    };
    let inner = match (device_name.find('['), device_name.rfind(']')) {
        (Some(a), Some(b)) if b > a + 1 => &device_name[a + 1..b],
        _ => device_name,
    };
    if brand.is_empty() || inner.to_ascii_lowercase().starts_with(&brand.to_ascii_lowercase()) {
        inner.to_string()
    } else {
        format!("{} {}", brand, inner)
    }
}

/// `cpu_fan` → `CPU Fan`, `Tctl` stays `Tctl`.
pub fn pretty_label(raw: &str) -> String {
    const UPPER: &[&str] = &["cpu", "gpu", "pch", "vrm", "soc", "ddr", "dimm", "ssd", "nvme", "acpi", "pcie", "sys", "aux", "vcore", "mb"];
    raw.split(['_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            if UPPER.contains(&w.to_ascii_lowercase().as_str()) {
                w.to_ascii_uppercase()
            } else {
                let mut c = w.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// NVMe SMART / Health Information log page (log id 0x02, 512 bytes).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NvmeHealth {
    pub composite_k: u16,
    pub spare: u8,
    pub used: u8,
    pub read_units: u128,
    pub write_units: u128,
    pub power_cycles: u128,
    pub power_on_hours: u128,
    pub unsafe_shutdowns: u128,
    pub media_errors: u128,
    pub sensors: [u16; 8],
}

pub fn parse_nvme_health(d: &[u8]) -> Option<NvmeHealth> {
    if d.len() < 216 {
        return None;
    }
    let u128_at = |o: usize| u128::from_le_bytes(d[o..o + 16].try_into().unwrap());
    let composite_k = u16::from_le_bytes([d[1], d[2]]);
    if composite_k == 0 {
        return None;
    }
    let mut sensors = [0u16; 8];
    for (i, s) in sensors.iter_mut().enumerate() {
        *s = u16::from_le_bytes([d[200 + i * 2], d[201 + i * 2]]);
    }
    Some(NvmeHealth {
        composite_k,
        spare: d[3],
        used: d[5],
        read_units: u128_at(32),
        write_units: u128_at(48),
        power_cycles: u128_at(112),
        power_on_hours: u128_at(128),
        unsafe_shutdowns: u128_at(144),
        media_errors: u128_at(160),
        sensors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_and_load() {
        let a = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 50 0 25 400 25 0 0 0 0 0\ncpu1 50 0 25 400 25 0 0 0 0 0\nintr 1\nbtime 1700000000\n";
        let b = "cpu  200 0 100 850 50 0 0 0 0 0\ncpu0 150 0 75 400 25 0 0 0 0 0\ncpu1 50 0 25 450 25 0 0 0 0 0\n";
        let (ta, ca) = parse_stat(a);
        let (tb, cb) = parse_stat(b);
        assert_eq!(ca.len(), 2);
        assert_eq!(ta.unwrap(), CpuTimes { busy: 150, total: 1000 });
        // total: busy +150 over +200 jiffies
        assert_eq!(tb.unwrap().load_since(&ta.unwrap()).unwrap().round(), 75.0);
        assert_eq!(cb[0].1.load_since(&ca[0].1).unwrap().round(), 100.0);
        assert_eq!(cb[1].1.load_since(&ca[1].1).unwrap().round(), 0.0);
        assert_eq!(parse_btime(a), Some(1_700_000_000));
    }

    #[test]
    fn meminfo_netdev_blockstat() {
        let m = parse_meminfo("MemTotal:       16318412 kB\nMemAvailable:    8000000 kB\nHugePages_Total:       0\n");
        assert_eq!(m["MemTotal"], 16318412);
        assert_eq!(m["HugePages_Total"], 0);
        let n = parse_net_dev(
            "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo:  1000 10 0 0 0 0 0 0  1000 10 0 0 0 0 0 0\n  eth0: 123456 100 0 0 0 0 0 0 654321 90 0 0 0 0 0 0\n",
        );
        assert_eq!(n, vec![("lo".into(), 1000, 1000), ("eth0".into(), 123456, 654321)]);
        let s = parse_block_stat("   12345     100  2000000    5000    6789      50  1000000    3000        0    7000    8000\n").unwrap();
        assert_eq!((s.reads, s.read_sectors, s.read_ms, s.writes, s.write_sectors, s.write_ms, s.io_ms), (12345, 2000000, 5000, 6789, 1000000, 3000, 7000));
    }

    #[test]
    fn lists_and_mounts() {
        assert_eq!(parse_cpu_list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
        assert_eq!(parse_cpu_list(""), Vec::<usize>::new());
        let m = parse_mounts("/dev/nvme0n1p2 / ext4 rw 0 0\n/dev/sda1 /media/My\\040Disk vfat rw 0 0\nproc /proc proc rw 0 0\n");
        assert_eq!(m[1].1, "/media/My Disk");
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn cpuinfo() {
        let t = "processor\t: 0\nmodel name\t: Intel(R) Core(TM) i7-11800H @ 2.30GHz\ncpu MHz\t\t: 2304.000\n\nprocessor\t: 1\nmodel name\t: Intel(R) Core(TM) i7-11800H @ 2.30GHz\ncpu MHz\t\t: 4600.125\n";
        assert_eq!(parse_cpu_model(t).as_deref(), Some("Intel(R) Core(TM) i7-11800H @ 2.30GHz"));
        assert_eq!(parse_cpuinfo_mhz(t), vec![(0, 2304.0), (1, 4600.125)]);
        assert_eq!(parse_cpu_model("processor : 0\nBogoMIPS : 108\nModel : Raspberry Pi 5\n").as_deref(), Some("Raspberry Pi 5"));
    }

    #[test]
    fn pci_names() {
        let db = "# comment\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t73df  Navi 22 [Radeon RX 6700/6700 XT/6750 XT / 6800M/6850M XT]\n\t\t1002 0e36  sub\n10de  NVIDIA Corporation\n\t2520  GA106M [GeForce RTX 3060 Mobile / Max-Q]\n8086  Intel Corporation\n\t9a60  TigerLake-H GT1 [UHD Graphics]\n";
        let amd = pci_ids_lookup(db, 0x1002, 0x73df).unwrap();
        assert_eq!(gpu_display_name(0x1002, &amd), "AMD Radeon RX 6700/6700 XT/6750 XT / 6800M/6850M XT");
        assert_eq!(gpu_display_name(0x10de, &pci_ids_lookup(db, 0x10de, 0x2520).unwrap()), "NVIDIA GeForce RTX 3060 Mobile / Max-Q");
        assert_eq!(gpu_display_name(0x8086, &pci_ids_lookup(db, 0x8086, 0x9a60).unwrap()), "Intel UHD Graphics");
        assert_eq!(pci_ids_lookup(db, 0x1002, 0x2520), None);
    }

    /// Lines whose 4th byte falls inside a non-ASCII character are skipped, not sliced (panic).
    #[test]
    fn pci_ids_non_ascii() {
        let db = "abc\u{e9}  Odd vendor\n\txyz\u{e9}  odd device\n1002  AMD\n\t123\u{e9}  odd\n\t73df  Navi 22 [Radeon RX 6700 XT]\nab\u{20ac}  next\n";
        assert_eq!(pci_ids_lookup(db, 0x1002, 0x73df).as_deref(), Some("Navi 22 [Radeon RX 6700 XT]"));
        assert_eq!(pci_ids_lookup(db, 0x1002, 0x1234), None);
        assert_eq!(pci_ids_lookup(db, 0xabcd, 0x0001), None);
        assert_eq!(pci_ids_lookup("a\u{e9}\u{e9}  x\n\ta\u{e9}\u{e9}  y\n", 0x1002, 0x73df), None);
    }

    #[test]
    fn rapl_power() {
        // 15 J in 1 s
        assert_eq!(rapl_watts(1_000_000, 16_000_000, 262_143_328_850, 1.0), Some(15.0));
        // A real wrap: 10 J up to the top, 5 J after it, over 1 s
        assert_eq!(rapl_watts(262_133_328_850, 5_000_000, 262_143_328_850, 1.0), Some(15.0));
        // After a suspend the counter restarted low: read as a wrap, kilowatts: dropped
        assert_eq!(rapl_watts(100_000_000_000, 3_000_000, 262_143_328_850, 1.0), None);
        // Energy kept counting through a suspend the monotonic clock did not see
        assert_eq!(rapl_watts(0, 5_000_000_000, 262_143_328_850, 1.0), None);
        // Too short to measure, or so long the counter may have wrapped more than once
        assert_eq!(rapl_watts(0, 10_000, 262_143_328_850, 0.01), None);
        assert_eq!(rapl_watts(0, 1_000_000, 262_143_328_850, 3600.0), None);
        assert_eq!(rapl_watts(0, 1_000_000, 262_143_328_850, f64::NAN), None);
        // At the 10 s refresh it still reads
        assert_eq!(rapl_watts(0, 100_000_000, 262_143_328_850, 10.0), Some(10.0));
    }

    #[test]
    fn mount_labels_hide_the_login_name() {
        assert_eq!(mount_label("/run/media/alice/USB STICK"), "USB STICK");
        assert_eq!(mount_label("/media/alice/USB"), "USB");
        assert_eq!(mount_label("/media/alice/USB/inner"), "USB/inner");
        assert_eq!(mount_label("/home/alice"), "~");
        assert_eq!(mount_label("/home/alice/data"), "~/data");
        // No login name in these
        assert_eq!(mount_label("/"), "/");
        assert_eq!(mount_label("/home"), "/home");
        assert_eq!(mount_label("/media/USB"), "/media/USB");
        assert_eq!(mount_label("/mnt/data"), "/mnt/data");
        assert_eq!(mount_label("/boot"), "/boot");
        assert_eq!(mount_label("/var/lib/home/x"), "/var/lib/home/x");
    }

    #[test]
    fn labels_and_sorting() {
        assert_eq!(pretty_label("cpu_fan"), "CPU Fan");
        assert_eq!(pretty_label("Tctl"), "Tctl");
        assert_eq!(pretty_label("Package id 0"), "Package Id 0");
        let mut v = vec!["hwmon10", "hwmon2", "hwmon1"];
        v.sort_by_key(|s| crate::providers::natural_key(s));
        assert_eq!(v, vec!["hwmon1", "hwmon2", "hwmon10"]);
    }

    #[test]
    fn nvme_log() {
        let mut d = vec![0u8; 512];
        d[1..3].copy_from_slice(&(310u16).to_le_bytes());
        d[3] = 100;
        d[5] = 3;
        d[32] = 0x10;
        d[128] = 42;
        d[200..202].copy_from_slice(&(305u16).to_le_bytes());
        let h = parse_nvme_health(&d).unwrap();
        assert_eq!((h.composite_k, h.spare, h.used, h.read_units, h.power_on_hours, h.sensors[0]), (310, 100, 3, 16, 42, 305));
        assert!(parse_nvme_health(&[0u8; 512]).is_none());
    }
}
