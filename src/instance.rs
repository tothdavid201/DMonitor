//! One DMonitor per user session. A second start hands over to the running one: it asks it to
//! show its window (even from the tray) and exits.
//!
//! - Windows: a named event in the session namespace. Its label lets a non-elevated second start
//!   signal an elevated first one (DMonitor runs as administrator by default).
//! - macOS, Linux: an exclusive lock on a file, and a Unix socket the second start writes to.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static SHOW: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

/// The window's context, so a request from a second start wakes the UI (also when hidden).
pub fn set_context(ctx: eframe::egui::Context) {
    let _ = CTX.set(ctx);
}

/// True once after a second start asked for the window.
pub fn take_show_request() -> bool {
    SHOW.swap(false, Ordering::SeqCst)
}

fn notify() {
    SHOW.store(true, Ordering::SeqCst);
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

/// Held for as long as this is the running instance.
pub struct Guard(imp::Inner);

impl Guard {
    /// Start answering second starts (after any elevated relaunch is decided).
    pub fn listen(&self) {
        imp::listen(&self.0);
    }
}

/// This process becomes the instance, or None when one is already running.
pub fn acquire() -> Option<Guard> {
    imp::acquire().map(Guard)
}

/// Ask the running instance to show its window.
pub fn signal_running() -> bool {
    imp::signal()
}

#[cfg(windows)]
mod imp {
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE};

    /// Per logon session ("Local\"), so other users on the same PC have their own.
    /// Tests use their own name, so they never meet a DMonitor that is running.
    fn name() -> HSTRING {
        HSTRING::from(if cfg!(test) { r"Local\io.github.tothdavid201.dmonitor.instance.test" } else { r"Local\io.github.tothdavid201.dmonitor.instance" })
    }

    pub struct Inner(HANDLE);
    // The handle is only waited on by the listener thread and closed with the process.
    unsafe impl Send for Inner {}
    unsafe impl Sync for Inner {}

    impl Drop for Inner {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub fn acquire() -> Option<Inner> {
        unsafe {
            // Anyone in the session may signal it, and its low integrity label lets a
            // non-elevated second start reach an elevated first one.
            let mut sd = PSECURITY_DESCRIPTOR::default();
            let have_sd = ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:(A;;GA;;;WD)S:(ML;;NW;;;LW)"), SDDL_REVISION_1, &mut sd, None).is_ok();
            let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
            let made = CreateEventW(if have_sd { Some(&sa) } else { None }, false, false, &name());
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            if have_sd {
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
            match made {
                Ok(h) if !existed => Some(Inner(h)),
                Ok(h) => {
                    let _ = CloseHandle(h);
                    None
                }
                // Access denied: it exists, made by an instance we may not open.
                Err(_) => None,
            }
        }
    }

    pub fn listen(inner: &Inner) {
        let h = inner.0 .0 as usize;
        let _ = std::thread::Builder::new().name("dmonitor-instance".into()).spawn(move || loop {
            let r = unsafe { WaitForSingleObject(HANDLE(h as *mut _), INFINITE) };
            if r.0 != 0 {
                break; // WAIT_OBJECT_0 is 0; anything else: the handle is gone
            }
            super::notify();
        });
    }

    pub fn signal() -> bool {
        unsafe {
            // We were just started by the user, so we may hand the right to come to the front on.
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
            match OpenEventW(EVENT_MODIFY_STATE, false, &name()) {
                Ok(h) => {
                    let ok = SetEvent(h).is_ok();
                    let _ = CloseHandle(h);
                    ok
                }
                Err(_) => false,
            }
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};

    /// Without a lock this copy runs unguarded: when the lock could not be taken for any reason
    /// other than another DMonitor holding it, starting matters more than staying single.
    pub struct Inner {
        _lock: Option<File>,
        listener: Option<UnixListener>,
    }

    impl Inner {
        fn unguarded() -> Self {
            Inner { _lock: None, listener: None }
        }
    }

    /// `d`, created (0700) when missing, if it is a real folder (not a link) that this user owns
    /// and nobody else may use.
    fn private_dir(d: PathBuf) -> Option<PathBuf> {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d);
        let m = std::fs::symlink_metadata(&d).ok()?;
        (m.file_type().is_dir() && m.uid() == unsafe { libc::getuid() } && m.mode() & 0o777 == 0o700).then_some(d)
    }

    /// A folder only this user can use: ~/Library/Caches/DMonitor on macOS (macOS deletes old
    /// files from the temp folder, also under a running app), the runtime folder or a private
    /// folder in /tmp on Linux. None: there is no such folder, so run without the guard.
    fn dir() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME").filter(|v| !v.is_empty())?;
            private_dir(PathBuf::from(home).join("Library/Caches/DMonitor"))
        }
        #[cfg(not(target_os = "macos"))]
        {
            // The runtime folder is only used when it is ours: under `sudo -E` it is the user's,
            // and a lock root leaves there would lock the user out.
            std::env::var_os("XDG_RUNTIME_DIR")
                .filter(|v| !v.is_empty())
                .and_then(|v| private_dir(PathBuf::from(v)))
                .or_else(|| private_dir(std::env::temp_dir().join(format!("dmonitor-{}", unsafe { libc::getuid() }))))
        }
    }

    /// Tests use their own files, so they never meet a DMonitor that is running.
    const STEM: &str = if cfg!(test) { "dmonitor-test" } else { "dmonitor" };

    fn socket(dir: &Path) -> PathBuf {
        dir.join(format!("{}.sock", STEM))
    }

    /// flock works on a read-only file, so a lock file we may not write (left by a run as root,
    /// or in a read-only or full folder) still does its job. Created when missing.
    fn open_lock(p: &Path) -> Option<File> {
        use std::os::unix::fs::OpenOptionsExt;
        File::open(p).ok().or_else(|| std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(p).ok())
    }

    pub fn acquire() -> Option<Inner> {
        let Some(dir) = dir() else { return Some(Inner::unguarded()) };
        let Some(lock) = open_lock(&dir.join(format!("{}.lock", STEM))) else { return Some(Inner::unguarded()) };
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            // Only a lock held by someone else means another DMonitor runs.
            let held = std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK);
            return if held { None } else { Some(Inner::unguarded()) };
        }
        // We hold the lock, so a socket file left over from a crash is stale.
        let sock = socket(&dir);
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).ok();
        Some(Inner { _lock: Some(lock), listener })
    }

    pub fn listen(inner: &Inner) {
        let Some(l) = inner.listener.as_ref().and_then(|l| l.try_clone().ok()) else { return };
        let _ = std::thread::Builder::new().name("dmonitor-instance".into()).spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut buf = [0u8; 8];
                let _ = s.read(&mut buf);
                super::notify();
            }
        });
    }

    pub fn signal() -> bool {
        dir().is_some_and(|d| UnixStream::connect(socket(&d)).and_then(|mut s| s.write_all(b"show")).is_ok())
    }
}

#[cfg(test)]
mod tests {
    /// The first acquire wins, a second one sees it running, and the signal reaches it.
    #[test]
    fn second_start_signals_the_first() {
        let first = super::acquire().expect("first instance");
        first.listen();
        assert!(super::acquire().is_none(), "a second instance must see the first");
        assert!(super::signal_running(), "signal");
        for _ in 0..50 {
            if super::take_show_request() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the show request did not arrive");
    }
}
