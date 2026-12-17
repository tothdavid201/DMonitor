//! Start DMonitor when the user signs in.
//!
//! - Windows: a Task Scheduler task when DMonitor runs as administrator, so it starts elevated
//!   without a UAC prompt at every sign-in; otherwise the per-user Run key (Startup apps).
//! - macOS: a LaunchAgent in ~/Library/LaunchAgents.
//! - Linux: an XDG autostart entry in ~/.config/autostart.
//!
//! Every entry starts DMonitor with `--autostart`, which may start it minimized.

/// Command-line switch the sign-in entry passes.
pub const ARG: &str = "--autostart";

/// Is DMonitor set to start at sign-in (by any of the ways above)?
pub fn is_enabled() -> bool {
    imp::is_enabled()
}

/// Turn starting at sign-in on or off. On Windows `elevated` picks the Task Scheduler task
/// (needs DMonitor to run as administrator now) instead of the Run key.
pub fn set(on: bool, elevated: bool) -> Result<(), String> {
    imp::set(on, elevated)
}

/// Windows: a sign-in task made by DMonitor 0.1.5 runs the exe wherever it was (often
/// Downloads). While running as administrator, move it to the protected copy. Elsewhere a no-op.
pub fn secure_existing() {
    #[cfg(windows)]
    imp::secure_existing();
}

/// Escape text for XML (task definition, plist).
#[cfg_attr(target_os = "linux", allow(dead_code))]
fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Output, Stdio};
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

    const TASK: &str = "DMonitor";
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "DMonitor";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn schtasks(args: &[&str]) -> std::io::Result<Output> {
        // From Windows, not %SystemRoot%: this also runs elevated at sign-in.
        Command::new(crate::providers::win::system32_dir().join("schtasks.exe")).args(args).stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output()
    }

    fn task_exists() -> bool {
        schtasks(&["/Query", "/TN", TASK]).map(|o| o.status.success()).unwrap_or(false)
    }

    fn run_value() -> Option<String> {
        let (sk, vn) = (HSTRING::from(RUN_KEY), HSTRING::from(VALUE));
        let mut size: u32 = 0;
        unsafe {
            if RegGetValueW(HKEY_CURRENT_USER, &sk, &vn, RRF_RT_REG_SZ, None, None, Some(&mut size)).0 != 0 || size == 0 {
                return None;
            }
            let mut buf = vec![0u16; size as usize / 2 + 1];
            if RegGetValueW(HKEY_CURRENT_USER, &sk, &vn, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).0 != 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string())
        }
    }

    pub fn is_enabled() -> bool {
        run_value().is_some() || task_exists()
    }

    fn set_run_value(on: bool) -> Result<(), String> {
        let (sk, vn) = (HSTRING::from(RUN_KEY), HSTRING::from(VALUE));
        unsafe {
            if !on {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &sk, &vn);
                return Ok(());
            }
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd: Vec<u16> = format!("\"{}\" {}", exe.display(), super::ARG).encode_utf16().chain(std::iter::once(0)).collect();
            let r = RegSetKeyValueW(HKEY_CURRENT_USER, &sk, &vn, REG_SZ.0, Some(cmd.as_ptr() as *const _), (cmd.len() * 2) as u32);
            if r.0 != 0 {
                return Err(std::io::Error::from_raw_os_error(r.0 as i32).to_string());
            }
        }
        Ok(())
    }

    fn delete_task() -> Result<(), String> {
        if !task_exists() {
            return Ok(());
        }
        let o = schtasks(&["/Delete", "/TN", TASK, "/F"]).map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(crate::i18n::t("Removing the startup task needs administrator rights.").into())
        }
    }

    const MARKER: &str = "Copied by DMonitor for starting at sign-in.txt";

    fn program_files() -> std::path::PathBuf {
        // From the machine's registry, not %ProgramFiles%, which a program of this user could
        // point at its own folder: the elevated task would then run a file it can replace.
        crate::providers::win::program_files_dir()
    }

    fn inside(path: &std::path::Path, dir: &std::path::Path) -> bool {
        let (p, d) = (path.display().to_string().to_lowercase(), dir.display().to_string().to_lowercase());
        p.starts_with(&(d.trim_end_matches('\\').to_string() + "\\"))
    }

    /// The elevated task starts DMonitor as administrator without asking, so the file it runs
    /// must be one only administrators can change. Downloads or the Desktop are writable by any
    /// program the user runs, which could swap the exe and get administrator rights at the next
    /// sign-in. So the task runs a copy in Program Files (the running exe if it is there already).
    fn protected_exe() -> Result<std::path::PathBuf, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let pf = program_files();
        if inside(&exe, &pf) {
            return Ok(exe);
        }
        let dir = pf.join("DMonitor");
        let target = dir.join("DMonitor.exe");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        match std::fs::copy(&exe, &target) {
            Ok(_) => {
                // A copy keeps the download's "from the internet" mark; the protected copy is ours.
                let _ = std::fs::remove_file(format!("{}:Zone.Identifier", target.display()));
                let _ = std::fs::write(dir.join(MARKER), "DMonitor copied itself here so that starting at sign-in can run it as administrator safely.\r\nTurning \"Start DMonitor when I sign in\" off removes this folder.\r\n");
                Ok(target)
            }
            // That copy is running right now: keep using it (it updates itself).
            Err(_) if target.exists() => Ok(target),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Remove the Program Files copy when DMonitor made it and it is not the one running.
    fn remove_protected_copy() {
        let dir = program_files().join("DMonitor");
        if !dir.join(MARKER).exists() {
            return;
        }
        if std::env::current_exe().is_ok_and(|e| inside(&e, &dir)) {
            return;
        }
        let _ = std::fs::remove_file(dir.join("DMonitor.exe"));
        let _ = std::fs::remove_file(dir.join(MARKER));
        // A task definition left behind by a registration that was cut short (`register`
        // writes it here) would keep the folder from being removed.
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.starts_with("dmonitor-autostart-") && n.ends_with(".xml") {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let _ = std::fs::remove_dir(&dir);
    }

    /// The command of the existing task, if any.
    fn task_command() -> Option<String> {
        let o = schtasks(&["/Query", "/TN", TASK, "/XML"]).ok().filter(|o| o.status.success())?;
        let x = String::from_utf8_lossy(&o.stdout).to_string();
        let a = x.find("<Command>")? + "<Command>".len();
        let b = x[a..].find("</Command>")? + a;
        Some(x[a..b].replace("&amp;", "&"))
    }

    pub fn secure_existing() {
        if !crate::platform::is_elevated() {
            return;
        }
        if let Some(cmd) = task_command() {
            if !inside(std::path::Path::new(cmd.trim_matches('"')), &program_files()) {
                let _ = create_task();
            }
        }
    }

    fn create_task() -> Result<(), String> {
        let exe = protected_exe()?;
        let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
        let user = match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
            (Ok(d), Ok(u)) if !d.is_empty() => format!("{}\\{}", d, u),
            (_, Ok(u)) => u,
            _ => return Err("unknown user".into()),
        };
        // In portable mode the protected copy must use the dmonitor.json the user keeps next to
        // their own copy, or it would start with other settings.
        let config = crate::config::portable_path().filter(|p| p.exists()).map(|p| p.display().to_string());
        let xml = super::task_xml(&exe.display().to_string(), &dir, &user, config.as_deref());
        // The definition goes next to the protected exe: a folder only administrators can change.
        let folder = exe.parent().ok_or("no folder for the task definition")?;
        register(TASK, &xml, folder).map_err(|_| crate::i18n::t("Creating the startup task needs administrator rights: start DMonitor as administrator, or turn off “Always start as administrator”.").into())
    }

    /// Register a task from its XML definition (schtasks reads it from a UTF-16 file).
    ///
    /// The file is written into `folder`, which must be one only administrators can change
    /// (the Program Files folder of the protected exe). The elevated schtasks registers whatever
    /// the file holds when it reads it, so a file in %TEMP% (writable by every program the user
    /// runs) could be swapped in between and register a task that runs another command as
    /// administrator at every sign-in.
    pub(super) fn register(name: &str, xml: &str, folder: &std::path::Path) -> Result<(), String> {
        use std::io::Write;
        let path = folder.join(format!("dmonitor-autostart-{}.xml", std::process::id()));
        let bytes: Vec<u8> = std::iter::once(0xFEFFu16).chain(xml.encode_utf16()).flat_map(|c| c.to_le_bytes()).collect();
        let _ = std::fs::remove_file(&path);
        // create_new: never write through a file (or link) that is already there.
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
        let written = file.write_all(&bytes);
        drop(file);
        if let Err(e) = written {
            let _ = std::fs::remove_file(&path);
            return Err(e.to_string());
        }
        let out = schtasks(&["/Create", "/TN", name, "/XML", &path.display().to_string(), "/F"]);
        let _ = std::fs::remove_file(&path);
        let o = out.map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
        }
    }

    pub fn set(on: bool, elevated: bool) -> Result<(), String> {
        if !on {
            set_run_value(false)?;
            delete_task()?;
            remove_protected_copy();
            return Ok(());
        }
        if elevated {
            create_task()?;
            set_run_value(false)
        } else {
            set_run_value(true)?;
            delete_task()?;
            remove_protected_copy();
            Ok(())
        }
    }

    #[cfg(test)]
    pub(super) fn path_inside(path: &str, dir: &str) -> bool {
        inside(std::path::Path::new(path), std::path::Path::new(dir))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    const LABEL: &str = "io.github.tothdavid201.dmonitor";

    fn plist() -> Option<std::path::PathBuf> {
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library/LaunchAgents").join(format!("{}.plist", LABEL)))
    }

    pub fn is_enabled() -> bool {
        plist().is_some_and(|p| p.exists())
    }

    pub fn set(on: bool, _elevated: bool) -> Result<(), String> {
        let path = plist().ok_or("no home folder")?;
        if !on {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_s = exe.display().to_string();
        // An app started from Downloads runs from a random read-only copy (App Translocation),
        // which is gone at the next sign-in.
        if exe_s.contains("/AppTranslocation/") {
            return Err(crate::i18n::t("Move DMonitor.app to the Applications folder first, then turn this on again.").into());
        }
        // Inside DMonitor.app: let LaunchServices open the bundle in the background.
        let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(|p| p.display().to_string());
        let args: Vec<String> = match bundle {
            Some(app) => vec!["/usr/bin/open".into(), "-g".into(), app, "--args".into(), super::ARG.into()],
            None => vec![exe_s, super::ARG.into()],
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, super::launch_agent(LABEL, &args)).map_err(|e| e.to_string())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    fn entry() -> Option<std::path::PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
        Some(base.join("autostart").join("dmonitor.desktop"))
    }

    pub fn is_enabled() -> bool {
        entry().is_some_and(|p| p.exists())
    }

    pub fn set(on: bool, _elevated: bool) -> Result<(), String> {
        let path = entry().ok_or("no home folder")?;
        if !on {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, super::desktop_entry(&exe.display().to_string())).map_err(|e| e.to_string())
    }
}

/// Task Scheduler definition: at this user's sign-in, run DMonitor with the highest rights the
/// user has (administrator, no UAC prompt), on battery too, with no time limit, at normal priority.
/// `config`: the portable settings file, when the task runs the protected copy, which does not
/// sit next to that file.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn task_xml(exe: &str, dir: &str, user: &str, config: Option<&str>) -> String {
    let arg = match config {
        Some(c) => format!("{} {} \"{}\"", ARG, crate::config::CONFIG_ARG, c),
        None => ARG.to_string(),
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Starts DMonitor when you sign in (set in DMonitor's settings).</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT5S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>{arg}</Arguments>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#,
        user = xml(user),
        exe = xml(exe),
        dir = xml(dir),
        arg = xml(&arg)
    )
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn launch_agent(label: &str, args: &[String]) -> String {
    let args: String = args.iter().map(|a| format!("    <string>{}</string>\n", xml(a))).collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{}</string>
  <key>ProgramArguments</key>
  <array>
{}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
</dict>
</plist>
"#,
        xml(label),
        args
    )
}

/// XDG autostart entry. The path is quoted as the Desktop Entry spec asks.
#[cfg_attr(not(any(all(unix, not(target_os = "macos")), test)), allow(dead_code))]
fn desktop_entry(exe: &str) -> String {
    let quoted: String = exe.chars().flat_map(|c| if matches!(c, '"' | '`' | '$' | '\\') { vec!['\\', c] } else { vec![c] }).collect();
    format!(
        "[Desktop Entry]\nType=Application\nName=DMonitor\nComment=Hardware sensors\nExec=\"{}\" {}\nIcon=dmonitor\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        quoted, ARG
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_definition_is_escaped_and_complete() {
        let x = task_xml(r"C:\Apps & Tools\DMonitor.exe", r"C:\Apps & Tools", r"PC\user", None);
        assert!(x.contains(r"<Command>C:\Apps &amp; Tools\DMonitor.exe</Command>"));
        assert!(x.contains("<Arguments>--autostart</Arguments>"));
        let p = task_xml(r"C:\Program Files\DMonitor\DMonitor.exe", r"C:\Program Files\DMonitor", r"PC\user", Some(r"D:\Tools & Co\dmonitor.json"));
        assert!(p.contains(r#"<Arguments>--autostart --config &quot;D:\Tools &amp; Co\dmonitor.json&quot;</Arguments>"#), "{p}");
        assert!(x.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(x.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(x.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert_eq!(x.matches(r"<UserId>PC\user</UserId>").count(), 2);
    }

    #[test]
    fn launch_agent_lists_the_arguments() {
        let p = launch_agent("x.y", &["/usr/bin/open".into(), "-g".into(), "/Applications/DMonitor.app".into(), "--args".into(), ARG.into()]);
        assert!(p.contains("<string>/Applications/DMonitor.app</string>"));
        assert!(p.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(p.contains("<string>--autostart</string>"));
    }

    #[cfg(windows)]
    #[test]
    fn program_files_check_is_by_folder() {
        assert!(imp::path_inside(r"C:\Program Files\DMonitor\DMonitor.exe", r"C:\Program Files"));
        assert!(imp::path_inside(r"c:\program files\dmonitor\dmonitor.exe", r"C:\Program Files\"));
        assert!(!imp::path_inside(r"C:\Program Files Evil\DMonitor.exe", r"C:\Program Files"));
        assert!(!imp::path_inside(r"C:\Users\u\Downloads\DMonitor.exe", r"C:\Program Files"));
    }

    #[test]
    fn desktop_entry_quotes_the_path() {
        let d = desktop_entry("/home/a b/$x/dmonitor");
        assert!(d.contains("Exec=\"/home/a b/\\$x/dmonitor\" --autostart\n"));
        assert!(d.starts_with("[Desktop Entry]\nType=Application\n"));
    }
}
