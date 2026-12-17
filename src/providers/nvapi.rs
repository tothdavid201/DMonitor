//! NVIDIA NVAPI (nvapi64.dll): extra GPU temperatures that NVML does not expose,
//! such as Hot Spot and Memory Junction, plus the board/memory thermal targets.
//! Functions are resolved through `nvapi_QueryInterface` by their well-known ids.

use std::ffi::c_void;
use windows::core::s;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type QueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
type FnInit = unsafe extern "C" fn() -> i32;
type FnEnum = unsafe extern "C" fn(*mut [*mut c_void; 64], *mut u32) -> i32;
type FnBusId = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type FnThermalSettings = unsafe extern "C" fn(*mut c_void, u32, *mut ThermalSettings) -> i32;
type FnThermalSensors = unsafe extern "C" fn(*mut c_void, *mut ThermalSensors) -> i32;
type FnDynamicPstates = unsafe extern "C" fn(*mut c_void, *mut DynamicPstates) -> i32;
type FnVoltage = unsafe extern "C" fn(*mut c_void, *mut VoltageStatus) -> i32;

const ID_INITIALIZE: u32 = 0x0150_E828;
const ID_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
const ID_GET_BUS_ID: u32 = 0x1BE0_B8E5;
const ID_GET_THERMAL_SETTINGS: u32 = 0xE364_0A56;
const ID_THERMAL_GET_SENSORS: u32 = 0x65FE_3AAD;
const ID_DYNAMIC_PSTATES_INFO_EX: u32 = 0x60DE_D2ED;
const ID_CLIENT_VOLT_RAILS_GET_STATUS: u32 = 0x465F_9BCF;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct UtilDomain {
    present: u32,
    percentage: u32,
}

/// NV_GPU_DYNAMIC_PSTATES_INFO_EX: domains 0 = GPU, 1 = frame buffer, 2 = video engine, 3 = bus.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DynamicPstates {
    version: u32,
    flags: u32,
    util: [UtilDomain; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VoltageStatus {
    version: u32,
    flags: u32,
    info: [u32; 8],
    value_uv: u32,
    info2: [u32; 8],
}

#[derive(Default, Debug, Clone)]
pub struct NvLoads {
    pub gpu: Option<f64>,
    pub frame_buffer: Option<f64>,
    pub video_engine: Option<f64>,
    pub bus_interface: Option<f64>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ThermalSensor {
    controller: i32,
    default_min: i32,
    default_max: i32,
    current: i32,
    target: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ThermalSettings {
    version: u32,
    count: u32,
    sensor: [ThermalSensor; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ThermalSensors {
    version: u32,
    mask: u32,
    reserved: [i32; 8],
    temperatures: [i32; 32],
}

pub struct NvGpu {
    handle: *mut c_void,
    pub bus: u32,
    sensor_mask: u32,
}

pub struct NvApi {
    thermal_settings: Option<FnThermalSettings>,
    thermal_sensors: Option<FnThermalSensors>,
    dynamic_pstates: Option<FnDynamicPstates>,
    voltage: Option<FnVoltage>,
    pub gpus: Vec<NvGpu>,
}

#[derive(Default, Debug, Clone)]
pub struct NvTemps {
    pub hot_spot: Option<f64>,
    pub memory_junction: Option<f64>,
    pub memory: Option<f64>,
    pub board: Option<f64>,
    pub power_supply: Option<f64>,
}

unsafe fn resolve<T: Copy>(qi: QueryInterface, id: u32) -> Option<T> {
    let p = unsafe { qi(id) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy::<*const c_void, T>(&p) })
    }
}

impl NvApi {
    pub fn load() -> Option<Self> {
        unsafe {
            // From System32 by full path, not the DLL search order (which starts with the exe's
            // own folder) of a process that runs elevated.
            let path = windows::core::HSTRING::from(super::win::system32_dir().join("nvapi64.dll").as_os_str());
            let lib = LoadLibraryW(&path).ok()?;
            let qi_ptr = GetProcAddress(lib, s!("nvapi_QueryInterface"))?;
            let qi: QueryInterface = std::mem::transmute(qi_ptr);
            let init: FnInit = resolve(qi, ID_INITIALIZE)?;
            if init() != 0 {
                return None;
            }
            let enum_gpus: FnEnum = resolve(qi, ID_ENUM_PHYSICAL_GPUS)?;
            let bus_id: Option<FnBusId> = resolve(qi, ID_GET_BUS_ID);
            let mut handles = [std::ptr::null_mut::<c_void>(); 64];
            let mut count = 0u32;
            if enum_gpus(&mut handles, &mut count) != 0 {
                return None;
            }
            let mut api = NvApi {
                thermal_settings: resolve(qi, ID_GET_THERMAL_SETTINGS),
                thermal_sensors: resolve(qi, ID_THERMAL_GET_SENSORS),
                dynamic_pstates: resolve(qi, ID_DYNAMIC_PSTATES_INFO_EX),
                voltage: resolve(qi, ID_CLIENT_VOLT_RAILS_GET_STATUS),
                gpus: Vec::new(),
            };
            for &h in handles.iter().take(count.min(64) as usize) {
                let mut bus = u32::MAX;
                if let Some(f) = bus_id {
                    let _ = f(h, &mut bus);
                }
                let mut g = NvGpu { handle: h, bus, sensor_mask: 0 };
                g.sensor_mask = api.probe_mask(&g);
                api.gpus.push(g);
            }
            Some(api)
        }
    }

    fn read_sensors(&self, g: &NvGpu, mask: u32) -> Option<ThermalSensors> {
        let f = self.thermal_sensors?;
        let mut t = ThermalSensors {
            version: (std::mem::size_of::<ThermalSensors>() as u32) | (2 << 16),
            mask,
            reserved: [0; 8],
            temperatures: [0; 32],
        };
        (unsafe { f(g.handle, &mut t) } == 0).then_some(t)
    }

    /// Find how many thermal sensor slots the GPU supports (same approach as LibreHardwareMonitor).
    fn probe_mask(&self, g: &NvGpu) -> u32 {
        let mut mask = 0u32;
        for bit in 0..32 {
            let m = 1u32 << bit;
            if self.read_sensors(g, m).is_none() {
                break;
            }
            mask |= m;
        }
        mask
    }

    /// Load per engine domain (GPU, frame buffer, video engine, bus interface).
    pub fn loads(&self, g: &NvGpu) -> NvLoads {
        let mut out = NvLoads::default();
        let Some(f) = self.dynamic_pstates else { return out };
        let mut d = DynamicPstates { version: (std::mem::size_of::<DynamicPstates>() as u32) | (1 << 16), ..Default::default() };
        if unsafe { f(g.handle, &mut d) } != 0 {
            return out;
        }
        let get = |i: usize| (d.util[i].present & 1 != 0 && d.util[i].percentage <= 100).then_some(d.util[i].percentage as f64);
        out.gpu = get(0);
        out.frame_buffer = get(1);
        out.video_engine = get(2);
        out.bus_interface = get(3);
        out
    }

    /// Current GPU core voltage in volts.
    pub fn core_voltage(&self, g: &NvGpu) -> Option<f64> {
        let f = self.voltage?;
        let mut v = VoltageStatus { version: (std::mem::size_of::<VoltageStatus>() as u32) | (1 << 16), flags: 0, info: [0; 8], value_uv: 0, info2: [0; 8] };
        if unsafe { f(g.handle, &mut v) } != 0 {
            return None;
        }
        let volts = v.value_uv as f64 / 1_000_000.0;
        (volts > 0.3 && volts < 1.6).then_some(volts)
    }

    pub fn temps(&self, g: &NvGpu) -> NvTemps {
        let mut out = NvTemps::default();
        if g.sensor_mask != 0 {
            if let Some(t) = self.read_sensors(g, g.sensor_mask) {
                let val = |i: usize| -> Option<f64> {
                    if g.sensor_mask & (1 << i) == 0 {
                        return None;
                    }
                    let c = t.temperatures[i] as f64 / 256.0;
                    (c > 0.0 && c < 150.0).then_some(c)
                };
                out.hot_spot = val(1);
                out.memory_junction = val(9);
            }
        }
        if let Some(f) = self.thermal_settings {
            let mut s = ThermalSettings { version: (std::mem::size_of::<ThermalSettings>() as u32) | (2 << 16), ..Default::default() };
            if unsafe { f(g.handle, 15, &mut s) } == 0 {
                for sensor in s.sensor.iter().take(s.count.min(3) as usize) {
                    let c = sensor.current as f64;
                    if !(1.0..150.0).contains(&c) {
                        continue;
                    }
                    match sensor.target {
                        2 => out.memory = Some(c),
                        4 => out.power_supply = Some(c),
                        8 => out.board = Some(c),
                        _ => {}
                    }
                }
            }
        }
        out
    }
}
