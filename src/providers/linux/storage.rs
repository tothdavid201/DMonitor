//! Disks: I/O rates and activity from `/sys/block/*/stat`, used space of mounted
//! file systems (statvfs), and the NVMe SMART / health log when running as root.
//! Drive temperatures come from hwmon (nvme, drivetemp) and merge in by id.

use super::super::procfs::{self, DiskStat};
use super::{disk_key, read, Provider};
use crate::model::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Disk {
    block: String,
    key: String,
    name: String,
    serial: String,
    /// NVMe controller character device (`/dev/nvme0`) for the health log.
    nvme_ctrl: Option<String>,
    /// The kernel already reports its temperatures through hwmon.
    has_hwmon: bool,
    prev: Option<DiskStat>,
}

pub struct StorageProvider {
    disks: Vec<Disk>,
    mounts: HashMap<String, Vec<String>>,
    ticks: u64,
    last: Instant,
}

/// Some(true) the health log is readable, Some(false) NVMe present but root-only, None no NVMe.
pub fn nvme_health_access() -> Option<bool> {
    let ctrl = super::dir_names("/sys/class/nvme").into_iter().next()?;
    Some(std::fs::File::open(format!("/dev/{}", ctrl)).is_ok())
}

fn disk_name(block: &str) -> String {
    let dev = PathBuf::from("/sys/block").join(block).join("device");
    let model = read(dev.join("model")).or_else(|| read(dev.join("name"))).unwrap_or_default();
    let vendor = read(dev.join("vendor")).unwrap_or_default();
    let vendor = if vendor.eq_ignore_ascii_case("ATA") || model.to_lowercase().starts_with(&vendor.to_lowercase()) { String::new() } else { vendor };
    let name = format!("{} {}", vendor, model).split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        block.to_string()
    } else {
        name
    }
}

fn list_disks() -> Vec<Disk> {
    let mut out = Vec::new();
    for block in super::dir_names("/sys/block") {
        let base = PathBuf::from("/sys/block").join(&block);
        // Only real devices: loop, ram, zram, device-mapper and md have no "device" link.
        if !base.join("device").exists() || read(base.join("size")).map(|s| s == "0").unwrap_or(true) {
            continue;
        }
        let nvme_ctrl = block.starts_with("nvme").then(|| super::link_name(base.join("device"))).flatten().filter(|c| c.starts_with("nvme"));
        let serial = read(base.join("device/serial")).unwrap_or_default();
        let has_hwmon = super::dir_names(base.join("device")).iter().any(|n| n.starts_with("hwmon"));
        out.push(Disk { key: disk_key(&block), name: disk_name(&block), serial, nvme_ctrl, has_hwmon, prev: read(base.join("stat")).and_then(|s| procfs::parse_block_stat(&s)), block });
    }
    out
}

/// The whole-disk name behind a partition or a device-mapper volume (LUKS, LVM).
fn parent_disks(dev: &str, depth: u32) -> Vec<String> {
    let class = PathBuf::from("/sys/class/block").join(dev);
    if depth > 4 || !class.exists() {
        return Vec::new();
    }
    if class.join("partition").exists() {
        if let Some(parent) = std::fs::canonicalize(&class).ok().and_then(|p| p.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str().map(str::to_string))) {
            return vec![parent];
        }
    }
    let slaves = super::dir_names(class.join("slaves"));
    if slaves.is_empty() {
        return vec![dev.to_string()];
    }
    slaves.iter().flat_map(|s| parent_disks(s, depth + 1)).collect()
}

/// disk → mount points of the file systems stored on it (one per file system).
fn mount_map() -> HashMap<String, Vec<String>> {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let mut seen_src: HashMap<String, usize> = HashMap::new();
    let mut entries: Vec<(String, String)> = Vec::new(); // (source dev, mount point)
    for (src, mnt, fstype) in procfs::parse_mounts(&text) {
        if !src.starts_with("/dev/") || mnt.starts_with("/snap/") || (fstype == "vfat" && (mnt == "/boot/efi" || mnt == "/efi")) {
            continue;
        }
        let real = std::fs::canonicalize(&src).ok().and_then(|p| p.file_name().and_then(|n| n.to_str().map(str::to_string))).unwrap_or_default();
        if real.is_empty() {
            continue;
        }
        // Bind mounts and btrfs subvolumes repeat a device: keep its shortest mount point.
        match seen_src.get(&real) {
            Some(&i) if entries[i].1.len() <= mnt.len() => {}
            Some(&i) => entries[i].1 = mnt,
            None => {
                seen_src.insert(real.clone(), entries.len());
                entries.push((real, mnt));
            }
        }
    }
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for (dev, mnt) in entries {
        for disk in parent_disks(&dev, 0) {
            map.entry(disk).or_default().push(mnt.clone());
        }
    }
    for v in map.values_mut() {
        v.sort();
        v.dedup();
    }
    map
}

fn space(mount: &str) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(mount).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let total = st.f_blocks as u64 * st.f_frsize as u64;
    let free = st.f_bavail as u64 * st.f_frsize as u64;
    (total > 0).then_some((free, total))
}

// ------------------------------------------------------- NVMe health ----

#[repr(C)]
#[derive(Default)]
struct NvmeAdminCmd {
    opcode: u8,
    flags: u8,
    rsvd1: u16,
    nsid: u32,
    cdw2: u32,
    cdw3: u32,
    metadata: u64,
    addr: u64,
    metadata_len: u32,
    data_len: u32,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
    timeout_ms: u32,
    result: u32,
}
const _: () = assert!(std::mem::size_of::<NvmeAdminCmd>() == 72);
/// _IOWR('N', 0x41, struct nvme_admin_cmd)
const NVME_IOCTL_ADMIN_CMD: u32 = 0xC048_4E41;

/// Get Log Page 0x02 (SMART / Health Information). Needs root (CAP_SYS_ADMIN).
fn nvme_health(ctrl: &str) -> Option<procfs::NvmeHealth> {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(Path::new("/dev").join(ctrl)).ok()?;
    let mut buf = vec![0u8; 512];
    let mut cmd = NvmeAdminCmd {
        opcode: 0x02,
        nsid: 0xFFFF_FFFF,
        addr: buf.as_mut_ptr() as u64,
        data_len: buf.len() as u32,
        cdw10: ((buf.len() as u32 / 4 - 1) << 16) | 0x02,
        timeout_ms: 2000,
        ..Default::default()
    };
    let r = unsafe { libc::ioctl(f.as_raw_fd(), NVME_IOCTL_ADMIN_CMD as _, &mut cmd as *mut NvmeAdminCmd) };
    if r != 0 {
        return None;
    }
    procfs::parse_nvme_health(&buf)
}

impl StorageProvider {
    pub fn new() -> Self {
        Self { disks: list_disks(), mounts: mount_map(), ticks: 0, last: Instant::now() }
    }
}

impl Provider for StorageProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        self.ticks += 1;
        if self.ticks.is_multiple_of(30) {
            // Pick up drives and file systems that came or went (USB sticks).
            let mut fresh = list_disks();
            for d in &mut fresh {
                if let Some(old) = self.disks.iter().find(|o| o.block == d.block) {
                    d.prev = old.prev;
                }
            }
            self.disks = fresh;
            self.mounts = mount_map();
        }
        let dt = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();

        for d in &mut self.disks {
            let mut hw = Hardware::new(format!("disk/{}", d.key), d.name.clone(), HardwareKind::Storage);
            hw.tooltip = Some(format!("/dev/{}{}", d.block, if d.serial.is_empty() { String::new() } else { format!("  ·  S/N {}", d.serial) }));

            // Health (root only)
            if let Some(s) = d.nvme_ctrl.as_deref().and_then(nvme_health) {
                if !d.has_hwmon {
                    hw.add(SensorKind::Temperature, "composite", "Assembly", Unit::Celsius, Some(s.composite_k as f64 - 273.15));
                    for (i, &k) in s.sensors.iter().enumerate() {
                        if k > 0 {
                            hw.add(SensorKind::Temperature, &format!("s{}", i + 1), format!("Sensor {}", i + 1), Unit::Celsius, Some(k as f64 - 273.15));
                        }
                    }
                }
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

            // Used space per file system on this disk (named without the login name in the path)
            for (i, mnt) in self.mounts.get(&d.block).into_iter().flatten().enumerate() {
                if let Some((free, total)) = space(mnt) {
                    let label = procfs::mount_label(mnt);
                    hw.add(SensorKind::Utilization, &format!("used_{}", i), format!("Used Space ({})", label), Unit::Percent, Some((total - free) as f64 / total as f64 * 100.0));
                    hw.add(SensorKind::Data, &format!("free_{}", i), format!("Available Capacity ({})", label), Unit::GigaByte, Some(free as f64 / 1e9));
                }
            }

            // Activity and rates
            let cur = read(PathBuf::from("/sys/block").join(&d.block).join("stat")).and_then(|s| procfs::parse_block_stat(&s));
            if let (Some(c), Some(p)) = (cur, d.prev) {
                let ms = dt * 1000.0;
                let delta = |a: u64, b: u64| a.saturating_sub(b) as f64;
                hw.add(SensorKind::Utilization, "activity", "Activity", Unit::Percent, Some((delta(c.io_ms, p.io_ms) / ms * 100.0).clamp(0.0, 100.0)));
                hw.add(SensorKind::Throughput, "rrate", "Read Rate", Unit::MBps, Some(delta(c.read_sectors, p.read_sectors) * 512.0 / dt / 1e6));
                hw.add(SensorKind::Throughput, "wrate", "Write Rate", Unit::MBps, Some(delta(c.write_sectors, p.write_sectors) * 512.0 / dt / 1e6));
                let (r, w) = (delta(c.reads, p.reads), delta(c.writes, p.writes));
                hw.add(SensorKind::Throughput, "riops", "Read IOPS", Unit::KIops, Some(r / dt / 1000.0));
                hw.add(SensorKind::Throughput, "wiops", "Write IOPS", Unit::KIops, Some(w / dt / 1000.0));
                let lat = if r + w > 0.0 { (delta(c.read_ms, p.read_ms) + delta(c.write_ms, p.write_ms)) / (r + w) } else { 0.0 };
                hw.add(SensorKind::Throughput, "lat", "Average Latency", Unit::Ms, Some(lat));
            }
            if cur.is_some() {
                d.prev = cur;
            }
            out.push(hw);
        }
    }
}
