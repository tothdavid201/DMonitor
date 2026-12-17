//! PawnIO integration: a signed, open-source kernel driver (https://pawnio.eu) that
//! runs small verified modules. DMonitor embeds the official IntelMSR module
//! (LGPL-2.1, see assets/pawnio/COPYING) and only ever *reads* model-specific
//! registers: per-core temperatures, VID and power/current limits.
//! Needs the PawnIO driver installed and DMonitor running as administrator.

use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::core::{s, HSTRING};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_WITH_ALTERED_SEARCH_PATH};

static INTEL_MSR_MODULE: &[u8] = include_bytes!("../../assets/pawnio/IntelMSR.bin");

type FnOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnExecute = unsafe extern "system" fn(HANDLE, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type FnClose = unsafe extern "system" fn(HANDLE) -> i32;

/// The English text (the translation key) and its one value, if any.
static STATUS: Mutex<(&str, Option<String>)> = Mutex::new(("", None));
static MSR_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Human-readable state of the PawnIO integration (shown in Settings), in the language picked
/// now: it is set once at start, and the language can change later.
pub fn status() -> String {
    let (key, arg) = STATUS.lock().map(|s| s.clone()).unwrap_or(("", None));
    match arg {
        Some(a) => crate::i18n::subst(crate::i18n::t(key), &[&a]),
        None => crate::i18n::t(key).to_string(),
    }
}

/// `key` is the fixed English text with `{}` where `arg` goes.
pub fn set_status(key: &'static str, arg: Option<String>) {
    if let Ok(mut g) = STATUS.lock() {
        *g = (key, arg);
    }
}

/// True once per-core CPU sensors are being read through PawnIO.
pub fn msr_active() -> bool {
    MSR_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_msr_active(on: bool) {
    MSR_ACTIVE.store(on, Ordering::Relaxed);
}

/// Folder of the installed PawnIO (contains PawnIOLib.dll), if any.
pub fn install_dir() -> Option<PathBuf> {
    let from_reg = super::win::reg_string(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO", "InstallLocation").map(PathBuf::from);
    // Not %ProgramFiles%: an elevated DMonitor loads this DLL, and a program of this user could
    // point that variable at its own folder.
    let default = Some(super::win::program_files_dir().join("PawnIO"));
    [from_reg, default].into_iter().flatten().find(|d| d.join("PawnIOLib.dll").exists())
}

pub fn installed() -> bool {
    install_dir().is_some()
}

pub struct PawnIo {
    execute: FnExecute,
    close: FnClose,
    handle: HANDLE,
}

// The handle is only used from the sampler thread.
unsafe impl Send for PawnIo {}

impl PawnIo {
    fn open_with(module: &[u8]) -> Result<Self, String> {
        let dir = install_dir().ok_or(crate::i18n::t("PawnIO driver is not installed"))?;
        let dll = HSTRING::from(dir.join("PawnIOLib.dll").as_os_str());
        unsafe {
            let lib = LoadLibraryExW(&dll, None, LOAD_WITH_ALTERED_SEARCH_PATH).map_err(|e| format!("cannot load PawnIOLib.dll: {e}"))?;
            let open: FnOpen = std::mem::transmute(GetProcAddress(lib, s!("pawnio_open")).ok_or("pawnio_open missing")?);
            let load: FnLoad = std::mem::transmute(GetProcAddress(lib, s!("pawnio_load")).ok_or("pawnio_load missing")?);
            let execute: FnExecute = std::mem::transmute(GetProcAddress(lib, s!("pawnio_execute")).ok_or("pawnio_execute missing")?);
            let close: FnClose = std::mem::transmute(GetProcAddress(lib, s!("pawnio_close")).ok_or("pawnio_close missing")?);
            let mut handle = HANDLE::default();
            let hr = open(&mut handle);
            if hr < 0 {
                return Err(if hr as u32 == 0x8007_0005 {
                    crate::i18n::t("access denied: DMonitor must run as administrator").into()
                } else {
                    format!("cannot open the PawnIO driver (0x{:08X})", hr as u32)
                });
            }
            let hr = load(handle, module.as_ptr(), module.len());
            if hr < 0 {
                close(handle);
                return Err(format!("the PawnIO module was rejected (0x{:08X})", hr as u32));
            }
            Ok(Self { execute, close, handle })
        }
    }

    fn execute(&self, name: &CStr, input: &[u64], out_len: usize) -> Option<Vec<u64>> {
        let mut out = vec![0u64; out_len];
        let mut written = 0usize;
        let hr = unsafe {
            (self.execute)(self.handle, name.as_ptr() as *const u8, input.as_ptr(), input.len(), out.as_mut_ptr(), out.len(), &mut written)
        };
        (hr >= 0 && written >= out_len).then_some(out)
    }
}

impl Drop for PawnIo {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
        }
    }
}

/// Read-only access to Intel model-specific registers through the IntelMSR module.
pub struct IntelMsr {
    io: PawnIo,
}

impl IntelMsr {
    pub fn open() -> Result<Self, String> {
        PawnIo::open_with(INTEL_MSR_MODULE).map(|io| Self { io })
    }

    /// Reads an MSR on the CPU the calling thread currently runs on.
    pub fn read(&self, msr: u32) -> Option<u64> {
        self.io.execute(c"ioctl_read_msr", &[msr as u64], 1).and_then(|v| v.first().copied())
    }
}

pub fn is_intel_cpu() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let r = std::arch::x86_64::__cpuid(0);
        let mut v = Vec::with_capacity(12);
        for reg in [r.ebx, r.edx, r.ecx] {
            v.extend_from_slice(&reg.to_le_bytes());
        }
        v == b"GenuineIntel"
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Install PawnIO with winget in a visible console window (the user confirms there).
pub fn launch_installer() -> bool {
    let cmd = super::win::system32_dir().join("cmd.exe");
    std::process::Command::new(&cmd)
        .args(["/c", "start", "PawnIO setup", &cmd.display().to_string(), "/k", "winget install --id namazso.PawnIO -e && echo. && echo PawnIO installed - restart DMonitor."])
        .spawn()
        .is_ok()
}
