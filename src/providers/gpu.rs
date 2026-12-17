//! GPUs: enumerated through DXGI, engine utilization / memory from the
//! Windows GPU performance counters (works for any vendor), plus rich
//! telemetry from NVML on NVIDIA cards.

use super::pdh::{CounterId, PdhQuery};
use super::Provider;
use crate::model::*;
use nvml_wrapper::Nvml;
use std::collections::HashMap;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

struct Adapter {
    name: String,
    vendor: u32,
    device: u32,
    /// Which one of this model (0 for the first): part of the id, which has to stay the same
    /// across restarts for pins, favorites and hidden devices. The LUID changes at every boot.
    slot: usize,
    luid: String, // "LUID_0X00000000_0X00011747" (upper-case, PDH style)
    dedicated_total: u64,
    nvml_index: Option<u32>,
    nv_bus: Option<u32>,
}

struct EngineQuery {
    q: PdhQuery,
    engine: CounterId,
    dedicated: Option<CounterId>,
    shared: Option<CounterId>,
}

impl EngineQuery {
    fn new() -> Option<Self> {
        let mut q = PdhQuery::new()?;
        let engine = q.add(r"\GPU Engine(*)\Utilization Percentage")?;
        let dedicated = q.add(r"\GPU Adapter Memory(*)\Dedicated Usage");
        let shared = q.add(r"\GPU Adapter Memory(*)\Shared Usage");
        q.collect();
        Some(Self { q, engine, dedicated, shared })
    }
}

pub struct GpuProvider {
    adapters: Vec<Adapter>,
    nvml: Option<Nvml>,
    nvapi: Option<super::nvapi::NvApi>,
    query: Option<EngineQuery>,
    pending: Option<EngineQuery>,
    ticks: u32,
}

/// NVML from System32 by full path (where drivers since 2019 put it), not through the DLL search
/// order of a process that runs elevated; older drivers keep it elsewhere, so then the usual way.
fn load_nvml() -> Option<Nvml> {
    let sys = super::win::system32_dir().join("nvml.dll");
    if sys.is_file() {
        if let Ok(n) = Nvml::builder().lib_path(sys.as_os_str()).init() {
            return Some(n);
        }
    }
    Nvml::init().ok()
}

fn list_adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return out };
    let mut i = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(i) } {
        i += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else { continue };
        if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 || desc.VendorId == 0x1414 {
            continue;
        }
        let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(128);
        let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
        let luid = format!("LUID_0X{:08X}_0X{:08X}", desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart);
        if out.iter().any(|a: &Adapter| a.luid == luid) {
            continue;
        }
        let slot = out.iter().filter(|a| a.vendor == desc.VendorId && a.device == desc.DeviceId).count();
        out.push(Adapter {
            name,
            vendor: desc.VendorId,
            device: desc.DeviceId,
            slot,
            luid,
            dedicated_total: desc.DedicatedVideoMemory as u64,
            nvml_index: None,
            nv_bus: None,
        });
    }
    out
}

fn luid_of(instance: &str) -> Option<String> {
    let up = instance.to_ascii_uppercase();
    let start = up.find("LUID_")?;
    let rest = &up[start..];
    // LUID_0X........_0X........
    let end = rest.match_indices('_').nth(2).map(|(i, _)| i).unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn engine_of(instance: &str) -> Option<(u32, String)> {
    let i = instance.find("_eng_")?;
    let rest = &instance[i + 5..];
    let (num, rest) = rest.split_once('_')?;
    let ty = rest.strip_prefix("engtype_")?;
    Some((num.parse().ok()?, ty.to_string()))
}

fn engine_label(ty: &str) -> Option<&'static str> {
    let t = ty.to_ascii_lowercase();
    Some(match t.as_str() {
        "3d" => "3D",
        "copy" => "Copy",
        "videodecode" => "Video Decode",
        "videoencode" => "Video Encode",
        "videoprocessing" => "Video Processing",
        "cuda" => "CUDA",
        _ if t.starts_with("compute") => "Compute",
        _ if t.starts_with("graphics") => "Graphics",
        _ => return None,
    })
}

impl GpuProvider {
    pub fn new(use_nvml: bool) -> Self {
        let mut adapters = list_adapters();
        let nvml = if use_nvml && adapters.iter().any(|a| a.vendor == 0x10DE) { load_nvml() } else { None };
        if let Some(nvml) = nvml.as_ref() {
            let count = nvml.device_count().unwrap_or(0);
            for idx in 0..count {
                let Ok(dev) = nvml.device_by_index(idx) else { continue };
                let Ok(pci) = dev.pci_info() else { continue };
                let did = pci.pci_device_id;
                if let Some(a) = adapters
                    .iter_mut()
                    .find(|a| a.vendor == 0x10DE && a.nvml_index.is_none() && ((a.device << 16) | a.vendor) == did)
                {
                    a.nvml_index = Some(idx);
                    a.nv_bus = Some(pci.bus);
                }
            }
        }
        let nvapi = if use_nvml && adapters.iter().any(|a| a.vendor == 0x10DE) { super::nvapi::NvApi::load() } else { None };
        Self { adapters, nvml, nvapi, query: EngineQuery::new(), pending: None, ticks: 0 }
    }

    fn add_nvml(&self, hw: &mut Hardware, idx: u32, bus: Option<u32>) -> (bool, bool) {
        let Some(nvml) = self.nvml.as_ref() else { return (false, false) };
        let Ok(d) = nvml.device_by_index(idx) else { return (false, false) };
        let api = self.nvapi.as_ref();
        let nv = api.and_then(|a| a.gpus.iter().find(|g| Some(g.bus) == bus).or(if a.gpus.len() == 1 { a.gpus.first() } else { None }));
        let mut x = super::nvgpu::Extras::default();
        if let (Some(a), Some(g)) = (api, nv) {
            x.core_voltage = a.core_voltage(g);
            let t = a.temps(g);
            for (key, name, v) in [
                ("hotspot", "Hot Spot", t.hot_spot),
                ("memjunction", "Memory Junction", t.memory_junction),
                ("memory", "Memory", t.memory),
                ("board", "Board", t.board),
                ("psu", "Power Supply", t.power_supply),
            ] {
                if let Some(v) = v {
                    x.temps.push((key, name, v));
                }
            }
            let l = a.loads(g);
            x.gpu = l.gpu;
            x.frame_buffer = l.frame_buffer;
            x.video_engine = l.video_engine;
            x.bus_interface = l.bus_interface;
        }
        super::nvgpu::add_sensors(hw, &d, &x)
    }
}

impl Provider for GpuProvider {
    fn update(&mut self, out: &mut Vec<Hardware>) {
        // Refresh the wildcard query periodically so new processes' engine instances are picked up.
        self.ticks += 1;
        if let Some(p) = self.pending.take() {
            self.query = Some(p);
        } else if self.ticks % 15 == 0 {
            self.pending = EngineQuery::new();
        }

        // luid -> engine# -> (type, summed utilization)
        let mut engines: HashMap<String, HashMap<u32, (String, f64)>> = HashMap::new();
        let mut dedicated: HashMap<String, f64> = HashMap::new();
        let mut shared: HashMap<String, f64> = HashMap::new();
        if let Some(eq) = self.query.as_ref() {
            eq.q.collect();
            for (inst, v) in eq.q.array(eq.engine) {
                let (Some(luid), Some((num, ty))) = (luid_of(&inst), engine_of(&inst)) else { continue };
                let e = engines.entry(luid).or_default().entry(num).or_insert((ty, 0.0));
                e.1 += v;
            }
            if let Some(c) = eq.dedicated {
                for (inst, v) in eq.q.array(c) {
                    if let Some(l) = luid_of(&inst) {
                        *dedicated.entry(l).or_default() += v;
                    }
                }
            }
            if let Some(c) = eq.shared {
                for (inst, v) in eq.q.array(c) {
                    if let Some(l) = luid_of(&inst) {
                        *shared.entry(l).or_default() += v;
                    }
                }
            }
        }
        if let Some(p) = self.pending.as_ref() {
            p.q.collect();
        }

        for a in &self.adapters {
            let mut hw = Hardware::new(format!("gpu/{:04x}:{:04x}/{}", a.vendor, a.device, a.slot), a.name.clone(), HardwareKind::Gpu);
            hw.tooltip = Some(format!("Vendor 0x{:04X}  ·  Device 0x{:04X}", a.vendor, a.device));
            let (nv_util, nv_mem) = match a.nvml_index {
                Some(i) => self.add_nvml(&mut hw, i, a.nv_bus),
                None => (false, false),
            };
            if let Some(eng) = engines.get(&a.luid) {
                let mut by_type: Vec<(&'static str, f64)> = Vec::new();
                for (ty, v) in eng.values() {
                    let v = v.min(100.0);
                    if let Some(label) = engine_label(ty) {
                        match by_type.iter_mut().find(|(l, _)| *l == label) {
                            Some(e) => e.1 = e.1.max(v),
                            None => by_type.push((label, v)),
                        }
                    }
                }
                if !nv_mem && a.dedicated_total > 256 * 1048576 {
                    if let Some(&d) = dedicated.get(&a.luid) {
                        hw.add(SensorKind::Utilization, "vram", "Memory", Unit::Percent, Some(d / a.dedicated_total as f64 * 100.0));
                    }
                }
                let order = ["3D", "Copy", "Compute", "Graphics", "CUDA", "Video Decode", "Video Encode", "Video Processing"];
                by_type.sort_by_key(|(l, _)| order.iter().position(|o| o == l).unwrap_or(99));
                for (label, v) in by_type {
                    // NVIDIA already reports its video engine through NVML/NVAPI ("Video Engine").
                    if nv_util && label.starts_with("Video") {
                        continue;
                    }
                    let key = format!("eng_{}", label.replace(' ', "").to_lowercase());
                    hw.add(SensorKind::Utilization, &key, label, Unit::Percent, Some(v));
                }
            }
            // The memory amounts are listed under Utilization too.
            if let Some(&d) = dedicated.get(&a.luid) {
                hw.add(SensorKind::Utilization, "dedicated", "Dedicated Memory", Unit::MegaByte, Some(d / 1048576.0));
            }
            if let Some(&s) = shared.get(&a.luid) {
                hw.add(SensorKind::Utilization, "shared", "Shared Memory", Unit::MegaByte, Some(s / 1048576.0));
            }
            super::add_gpu_total(&mut hw);
            out.push(hw);
        }
    }
}
