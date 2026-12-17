//! Update check against GitHub Releases and in-place self-update.
//!
//! * `check` asks `api.github.com` for the latest release (no account, no telemetry: one GET).
//! * `install` downloads this system's release asset, verifies its size and SHA-256 (GitHub's
//!   asset digest), puts the new version in place and starts it; the new version waits for
//!   this process to exit and then tidies up.
//!   - Windows: `DMonitor.exe`; the running exe is renamed to `dmonitor.exe.old` (removed later).
//!   - Linux: `DMonitor-linux-<arch>.tar.gz`; its `dmonitor` binary atomically replaces the
//!     running file (the old one stays readable for this process until it exits).
//!   - macOS: `DMonitor-macos.zip` with `DMonitor.app`; the bundle is swapped
//!     (`DMonitor.app` → `DMonitor.app.old`, removed later).
//! * HTTPS: WinHTTP on Windows, ureq + rustls (aws-lc-rs, Mozilla roots) elsewhere. Only `https://`
//!   URLs and redirects are followed.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const REPO: &str = "tothdavid201/DMonitor";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const AGENT: &str = concat!("DMonitor/", env!("CARGO_PKG_VERSION"));

/// The release asset meant for this OS and CPU.
pub fn asset_matches(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    #[cfg(windows)]
    return n.ends_with(".exe");
    #[cfg(target_os = "linux")]
    return n.contains("linux") && n.contains(std::env::consts::ARCH) && n.ends_with(".tar.gz");
    #[cfg(target_os = "macos")]
    return n.contains("macos") && n.ends_with(".zip");
}

pub fn releases_page() -> String {
    format!("https://github.com/{}/releases", REPO)
}

#[derive(Clone, Debug, Default)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub notes: String,
    pub published: String,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release, f32),
    /// The new exe is in place; the app restarts itself.
    Installed(Release),
    Failed(String),
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    ctx: Option<eframe::egui::Context>,
}

impl Updater {
    pub fn new(ctx: Option<eframe::egui::Context>) -> Self {
        Self { state: Arc::default(), ctx }
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn set(&self, s: State) {
        if let Ok(mut g) = self.state.lock() {
            *g = s;
        }
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state(), State::Checking | State::Downloading(..) | State::Installed(_))
    }

    /// Look for a newer release in the background.
    pub fn check(&self) {
        if self.busy() {
            return;
        }
        self.set(State::Checking);
        let me = self.clone();
        std::thread::spawn(move || {
            let s = match latest() {
                Ok(Some(r)) if is_newer(&r.version, CURRENT) => State::Available(r),
                Ok(_) => State::UpToDate,
                Err(e) => State::Failed(e),
            };
            me.set(s);
        });
    }

    /// Download, verify and swap in the new exe, then call `restart` on success.
    pub fn install(&self, rel: Release) {
        if self.busy() {
            return;
        }
        self.set(State::Downloading(rel.clone(), 0.0));
        let me = self.clone();
        std::thread::spawn(move || match download_and_swap(&me, &rel) {
            Ok(()) => me.set(State::Installed(rel)),
            Err(e) => me.set(State::Failed(e)),
        });
    }
}

// ------------------------------------------------------------ versions ----

fn parse(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (a, b) = (parse(candidate), parse(current));
    if a.is_empty() {
        return false;
    }
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

// ------------------------------------------------------------- GitHub ----

/// Latest published (non-draft, non-prerelease) release, `None` if the repo has none yet.
pub fn latest() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", REPO);
    let (status, body) = http_get(&url, Some("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28"), &mut |_, _| {})?;
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        return Err(tr!("GitHub answered HTTP {}", status));
    }
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| tr!("Unexpected answer from GitHub: {}", e))?;
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().map(asset_matches).unwrap_or(false)));
    Ok(Some(Release {
        version: s("tag_name").trim_start_matches(['v', 'V']).to_string(),
        url: s("html_url"),
        notes: s("body"),
        published: s("published_at").get(..10).unwrap_or_default().to_string(),
        asset_url: asset.and_then(|a| a["browser_download_url"].as_str()).map(str::to_string),
        asset_size: asset.and_then(|a| a["size"].as_u64()).unwrap_or(0),
        sha256: asset.and_then(|a| a["digest"].as_str()).and_then(|d| d.strip_prefix("sha256:")).map(|d| d.to_ascii_lowercase()),
    }))
}

// ------------------------------------------------------------- install ----

/// What the previous version is renamed to while the new one starts.
fn old_path(exe: &std::path::Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = app_bundle(exe) {
        return bundle.with_extension("app.old");
    }
    exe.with_extension("exe.old")
}

/// `/Applications/DMonitor.app` for `/Applications/DMonitor.app/Contents/MacOS/dmonitor`.
#[cfg(target_os = "macos")]
fn app_bundle(exe: &std::path::Path) -> Option<PathBuf> {
    let b = exe.parent()?.parent()?.parent()?;
    (b.extension().map(|e| e == "app").unwrap_or(false) && exe.parent()?.ends_with("Contents/MacOS")).then(|| b.to_path_buf())
}

fn download_and_swap(me: &Updater, rel: &Release) -> Result<(), String> {
    let url = rel.asset_url.as_deref().ok_or(if cfg!(windows) { crate::i18n::t("This release has no Windows .exe attached") } else { crate::i18n::t("This release has no download for this system") })?;
    if !url.starts_with("https://github.com/") {
        return Err(crate::i18n::t("Unexpected download location").into());
    }
    let (status, data) = http_get(url, None, &mut |got, total| {
        let total = if total > 0 { total } else { rel.asset_size };
        if total > 0 {
            if let Ok(mut g) = me.state.lock() {
                *g = State::Downloading(rel.clone(), (got as f64 / total as f64).min(1.0) as f32);
            }
            if let Some(c) = &me.ctx {
                c.request_repaint();
            }
        }
    })?;
    if status != 200 {
        return Err(tr!("Download failed: HTTP {}", status));
    }
    if rel.asset_size > 0 && data.len() as u64 != rel.asset_size {
        return Err(tr!("Download incomplete ({} of {} bytes)", data.len(), rel.asset_size));
    }
    // No published digest, no install: the check must not be skipped silently.
    let want = rel.sha256.as_deref().ok_or(crate::i18n::t("This release has no published checksum, so it is not installed automatically. Download it from the releases page."))?;
    if sha256_hex(&data)? != want {
        return Err(crate::i18n::t("Checksum mismatch: the download was corrupted or altered").into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    install_payload(&exe, &data)
}

#[cfg(windows)]
fn install_payload(exe: &std::path::Path, data: &[u8]) -> Result<(), String> {
    if data.len() < 1024 * 1024 || &data[..2] != b"MZ" {
        return Err(crate::i18n::t("The downloaded file is not a Windows program").into());
    }
    let new = exe.with_extension("exe.new");
    let old = old_path(exe);
    std::fs::write(&new, data).map_err(|e| tr!("Cannot write next to {}: {}", exe.display(), e))?;
    let _ = std::fs::remove_file(&old);
    // A running exe cannot be overwritten, but it can be renamed.
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(tr!("Cannot replace {}: {}", exe.display(), e));
    }
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&new);
        return Err(tr!("Cannot install the new version: {}", e));
    }
    Ok(())
}

/// Linux: take the `dmonitor` binary out of the .tar.gz and rename it over the running file.
#[cfg(target_os = "linux")]
fn install_payload(exe: &std::path::Path, data: &[u8]) -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let not_ours = || crate::i18n::t("The downloaded file is not a DMonitor package for this system").to_string();
    if data.len() < 2 || data[..2] != [0x1f, 0x8b] {
        return Err(not_ours());
    }
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
    let mut bin: Option<Vec<u8>> = None;
    for entry in archive.entries().map_err(|_| not_ours())? {
        let mut entry = entry.map_err(|_| not_ours())?;
        let is_bin = entry.header().entry_type().is_file() && entry.path().ok().and_then(|p| p.file_name().map(|n| n == "dmonitor")).unwrap_or(false);
        if is_bin && entry.size() < 256 << 20 {
            let mut v = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut v).map_err(|_| not_ours())?;
            bin = Some(v);
            break;
        }
    }
    let bin = bin.ok_or_else(not_ours)?;
    if bin.len() < 1024 * 1024 || bin[..4] != [0x7f, b'E', b'L', b'F'] {
        return Err(not_ours());
    }
    let new = exe.with_extension("new");
    std::fs::write(&new, &bin).map_err(|e| tr!("Cannot write next to {}: {}", exe.display(), e))?;
    let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
    // rename() swaps the directory entry in one step; this process keeps running the old file.
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::remove_file(&new);
        return Err(tr!("Cannot install the new version: {}", e));
    }
    Ok(())
}

/// macOS: unpack the .zip with the system's `ditto` (keeps the bundle's permissions and
/// signature intact), then swap the whole DMonitor.app.
#[cfg(target_os = "macos")]
fn install_payload(exe: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let not_ours = || crate::i18n::t("The downloaded file is not a DMonitor package for this system").to_string();
    if data.len() < 4 || data[..4] != *b"PK\x03\x04" {
        return Err(not_ours());
    }
    let target = app_bundle(exe);
    let base = target.as_deref().and_then(|b| b.parent()).or_else(|| exe.parent()).ok_or_else(not_ours)?.to_path_buf();
    let work = base.join(format!(".dmonitor-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| tr!("Cannot write next to {}: {}", exe.display(), e))?;
    let cleanup = |r: Result<(), String>| {
        let _ = std::fs::remove_dir_all(&work);
        r
    };
    let zip = work.join("update.zip");
    if let Err(e) = std::fs::write(&zip, data) {
        return cleanup(Err(tr!("Cannot write next to {}: {}", exe.display(), e)));
    }
    let ok = std::process::Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(&zip).arg(&work).status().map(|s| s.success()).unwrap_or(false);
    let new_app = work.join("DMonitor.app");
    let new_bin = new_app.join("Contents/MacOS/dmonitor");
    let magic = std::fs::read(&new_bin).ok().map(|b| b.len() > 1024 * 1024 && matches!(b[..4], [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe])).unwrap_or(false);
    if !ok || !magic {
        return cleanup(Err(not_ours()));
    }
    match target {
        Some(bundle) => {
            let old = old_path(exe);
            let _ = std::fs::remove_dir_all(&old);
            if let Err(e) = std::fs::rename(&bundle, &old) {
                return cleanup(Err(tr!("Cannot replace {}: {}", bundle.display(), e)));
            }
            if let Err(e) = std::fs::rename(&new_app, &bundle) {
                let _ = std::fs::rename(&old, &bundle);
                return cleanup(Err(tr!("Cannot install the new version: {}", e)));
            }
        }
        None => {
            // A bare binary (not inside an .app): replace just the file.
            let new = exe.with_extension("new");
            if let Err(e) = std::fs::copy(&new_bin, &new).and_then(|_| std::fs::rename(&new, exe)) {
                let _ = std::fs::remove_file(&new);
                return cleanup(Err(tr!("Cannot install the new version: {}", e)));
            }
        }
    }
    cleanup(Ok(()))
}

/// `dmonitor --install-update [--force]`: same as the UI's "Install & restart", without the restart.
pub fn install_cli(force: bool) -> Result<String, String> {
    let rel = latest()?.ok_or("No release published yet")?;
    if !force && !is_newer(&rel.version, CURRENT) {
        return Ok(format!("Already up to date ({})", CURRENT));
    }
    let me = Updater::new(None);
    download_and_swap(&me, &rel)?;
    Ok(format!("Installed {} (was {}), SHA-256 verified", rel.version, CURRENT))
}

/// Start the freshly installed exe; it waits for this process to exit first.
pub fn restart_into_new() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut args = vec!["--wait-pid".to_string(), std::process::id().to_string(), "--updated-from".to_string(), CURRENT.to_string()];
    if crate::platform::is_elevated() {
        args.push("--no-elevate".into()); // an elevated parent already gives an elevated child
    }
    args.extend(crate::config::config_args());
    std::process::Command::new(exe).args(args).spawn().is_ok()
}

/// Called early in `main` of the new version: wait for the old instance, then tidy up.
pub fn finish_restart(args: &[String]) {
    if let Some(pid) = args.iter().position(|a| a == "--wait-pid").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<u32>().ok()) {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
            use windows::Win32::System::Threading::{
                OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
                PROCESS_TERMINATE,
            };
            unsafe {
                let full = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
                if let Ok(h) = full.or_else(|_| OpenProcess(PROCESS_SYNCHRONIZE, false, pid)) {
                    // Up to 0.1.8 an update (or restart) with "Keep running in the tray" on hid the
                    // old copy in the tray instead of quitting it, so it never let go. Close it,
                    // but only if it is the copy this one replaced (this very exe, or the .old
                    // file the update renamed it to), never another program that got its process
                    // id: it has installed this version and saved its settings already.
                    if WaitForSingleObject(h, 15_000) == WAIT_TIMEOUT {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
                        let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
                        let me = std::env::current_exe().ok();
                        let ours = named && me.is_some_and(|exe| [exe.clone(), old_path(&exe)].iter().any(|p| p.display().to_string().to_lowercase() == path));
                        if ours && TerminateProcess(h, 0).is_ok() {
                            WaitForSingleObject(h, 5_000);
                        }
                    }
                    let _ = CloseHandle(h);
                }
            }
        }
        #[cfg(unix)]
        {
            // kill(pid, 0) fails once the old instance has exited.
            for _ in 0..150 {
                if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let old = old_path(&exe);
        for _ in 0..10 {
            let gone = if old.is_dir() { std::fs::remove_dir_all(&old).is_ok() } else { std::fs::remove_file(&old).is_ok() };
            if !old.exists() || gone {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}

#[cfg(unix)]
fn sha256_hex(data: &[u8]) -> Result<String, String> {
    use sha2::Digest;
    Ok(sha2::Sha256::digest(data).iter().map(|b| format!("{:02x}", b)).collect())
}

#[cfg(windows)]
fn sha256_hex(data: &[u8]) -> Result<String, String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    if st.0 != 0 {
        return Err(format!("SHA-256 failed (0x{:08X})", st.0));
    }
    Ok(out.iter().map(|b| format!("{:02x}", b)).collect())
}

// ---------------------------------------------------------------- HTTP ----

/// HTTPS GET with ureq and rustls (aws-lc-rs provider, Mozilla's root certificates).
/// `https_only` also refuses a redirect to plain http.
#[cfg(unix)]
fn http_get(url: &str, headers: Option<&str>, progress: &mut dyn FnMut(u64, u64)) -> Result<(u16, Vec<u8>), String> {
    use std::io::Read;
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    if !url.starts_with("https://") {
        return Err("Only https:// URLs are supported".into());
    }
    let host = url.trim_start_matches("https://").split('/').next().unwrap_or("").to_string();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(5)
        .user_agent(AGENT)
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .build()
        .into();
    let mut req = agent.get(url);
    for line in headers.unwrap_or("").split("\r\n") {
        if let Some((k, v)) = line.split_once(':') {
            req = req.header(k.trim(), v.trim());
        }
    }
    let resp = req.call().map_err(|e| tr!("Cannot reach {}: {}", host, e))?;
    let status = resp.status().as_u16();
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let mut reader = resp.into_body().into_with_config().limit(256 << 20).reader();
    let mut body = Vec::with_capacity(total.min(64 << 20) as usize);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| tr!("Download interrupted: {}", e))?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&buf[..n]);
        progress(body.len() as u64, total);
    }
    Ok((status, body))
}

#[cfg(windows)]
struct Handle(*mut core::ffi::c_void);
#[cfg(windows)]
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = windows::Win32::Networking::WinHttp::WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// Minimal HTTPS GET over WinHTTP (system proxy, TLS and redirects handled by Windows).
#[cfg(windows)]
fn http_get(url: &str, headers: Option<&str>, progress: &mut dyn FnMut(u64, u64)) -> Result<(u16, Vec<u8>), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::*;
    let rest = url.strip_prefix("https://").ok_or("Only https:// URLs are supported")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let err = |what: &str| format!("{} failed: {}", what, windows::core::Error::from_thread());
    unsafe {
        let session = Handle(WinHttpOpen(&HSTRING::from(AGENT), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(err("WinHttpOpen"));
        }
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if conn.0.is_null() {
            return Err(err("Connect"));
        }
        let req = Handle(WinHttpOpenRequest(conn.0, &HSTRING::from("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if req.0.is_null() {
            return Err(err("Request"));
        }
        if let Some(h) = headers {
            let w: Vec<u16> = h.encode_utf16().collect();
            WinHttpAddRequestHeaders(req.0, &w, WINHTTP_ADDREQ_FLAG_ADD).map_err(|e| e.to_string())?;
        }
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).map_err(|e| tr!("Cannot reach {}: {}", host, e.message()))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| tr!("No answer from {}: {}", host, e.message()))?;

        let query_u32 = |flag: u32| -> Result<u32, String> {
            let mut v: u32 = 0;
            let mut len = std::mem::size_of::<u32>() as u32;
            WinHttpQueryHeaders(req.0, flag | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut v as *mut u32 as *mut _), &mut len, std::ptr::null_mut())
                .map(|_| v)
                .map_err(|e| e.message())
        };
        let status = query_u32(WINHTTP_QUERY_STATUS_CODE).map_err(|e| tr!("Bad answer from {}: {}", host, e))? as u16;
        let total = query_u32(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as u64;
        let mut body = Vec::with_capacity(total.min(64 << 20) as usize);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read).map_err(|e| tr!("Download interrupted: {}", e.message()))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > 256 << 20 {
                return Err("Response too large".into());
            }
            progress(body.len() as u64, total);
        }
        Ok((status, body))
    }
}

#[cfg(test)]
mod tests {
    use super::is_newer;
    #[test]
    fn versions() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }
}
