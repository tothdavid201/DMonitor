//! Small Win32 helpers shared by providers and the UI.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// Read a REG_SZ value from HKEY_LOCAL_MACHINE.
pub fn reg_string(subkey: &str, value: &str) -> Option<String> {
    let sk = HSTRING::from(subkey);
    let vn = HSTRING::from(value);
    let mut size: u32 = 0;
    unsafe {
        let r = RegGetValueW(HKEY_LOCAL_MACHINE, &sk, &vn, RRF_RT_REG_SZ, None, None, Some(&mut size));
        if r.0 != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize) / 2 + 1];
        let r = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &sk,
            &vn,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        );
        if r.0 != 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// System32, from Windows itself. Never from %SystemRoot% or %windir%: any program the user runs
/// can set those (HKCU\Environment), and an elevated DMonitor must not start a program from a
/// folder such a program chose.
pub fn system32_dir() -> std::path::PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n > 0 && n < buf.len() {
        std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]))
    } else {
        r"C:\Windows\System32".into()
    }
}

/// The Windows folder (explorer.exe), from Windows itself, for the same reason.
pub fn windows_dir() -> std::path::PathBuf {
    system32_dir().parent().map(|p| p.to_path_buf()).unwrap_or_else(|| r"C:\Windows".into())
}

/// Program Files, from the machine's registry (only administrators can change it), not from
/// %ProgramFiles%, which a program of this user can point at a folder it controls.
pub fn program_files_dir() -> std::path::PathBuf {
    reg_string(r"SOFTWARE\Microsoft\Windows\CurrentVersion", "ProgramFilesDir").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Program Files".into())
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".to_string())
}

pub fn wide(s: &str) -> HSTRING {
    HSTRING::from(s)
}

#[allow(dead_code)]
pub fn pcwstr(h: &HSTRING) -> PCWSTR {
    PCWSTR(h.as_ptr())
}

/// Relaunch the current executable elevated (UAC prompt), from the running app. Returns true
/// if launched. The new copy waits for this one to exit before it takes over.
pub fn restart_elevated() -> bool {
    let mut args = vec!["--wait-pid".into(), std::process::id().to_string(), "--no-elevate".into()];
    args.extend(crate::config::config_args());
    restart_elevated_with(&args)
}

/// Relaunch elevated with the given arguments. False if the UAC prompt was declined.
pub fn restart_elevated_with(args: &[String]) -> bool {
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOZONECHECKS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = HSTRING::from(exe.as_os_str());
    let verb = HSTRING::from("runas");
    let params = args.iter().map(|a| if a.contains(' ') { format!("\"{}\"", a) } else { a.clone() }).collect::<Vec<_>>().join(" ");
    let params = HSTRING::from(params);
    // This running process already passed Windows' download check (SmartScreen / zone check)
    // for this very file, so our own elevated relaunch skips the zone check instead of
    // showing the same warning a second time. The UAC prompt itself still appears.
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOZONECHECKS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // Fails (false) when the UAC prompt is declined; the app then simply runs without admin.
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// Open a folder (or select a file) in Explorer.
pub fn reveal_in_explorer(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let arg = if path.is_file() {
        format!("/select,\"{}\"", path.display())
    } else {
        format!("\"{}\"", path.display())
    };
    let _ = std::process::Command::new(windows_dir().join("explorer.exe")).raw_arg(arg).spawn();
}

/// Open a file with its default application (e.g. an HTML report in the browser).
pub fn open_path(path: &std::path::Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(path.as_os_str());
    let verb = HSTRING::from("open");
    unsafe {
        ShellExecuteW(None, &verb, &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}
