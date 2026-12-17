#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod instance;
mod licenses;
mod app;
mod autostart;
mod config;
mod crash;
mod fonts;
mod logo;
mod model;
mod monitor;
mod platform;
mod providers;
mod snapshot;
mod theme;
mod tray;
mod update;

use eframe::egui;

/// Release builds on Windows use the GUI subsystem; elsewhere stdout is always there.
#[cfg(not(windows))]
fn attach_console() {}

#[cfg(windows)]
fn attach_console() {
    use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    // Release builds use the GUI subsystem; attach to the parent console unless output is redirected.
    unsafe {
        let redirected = GetStdHandle(STD_OUTPUT_HANDLE).map(|h| !h.is_invalid() && !h.0.is_null()).unwrap_or(false);
        if !redirected {
            AttachConsole(ATTACH_PARENT_PROCESS).ok();
        }
    }
}

/// `dmonitor --dump [--dump-file <path>]` lists every sensor once (bug reports / scripting).
fn dump(file: Option<std::path::PathBuf>) {
    use std::fmt::Write as _;
    let opts = providers::ProviderOptions { nvml: true };
    let mut ps = providers::create_all(&opts);
    let mut list = Vec::new();
    for p in ps.iter_mut() {
        p.update(&mut list);
    }
    std::thread::sleep(std::time::Duration::from_millis(1000));
    list.clear();
    let mut timings = Vec::new();
    for p in ps.iter_mut() {
        let t = std::time::Instant::now();
        let before = list.len();
        p.update(&mut list);
        let names: Vec<String> = list[before..].iter().map(|h| h.kind.label().to_string()).collect();
        timings.push(format!("{:>7.1} ms  {}", t.elapsed().as_secs_f64() * 1000.0, names.join(", ")));
    }
    let mut out = String::new();
    for hw in providers::merge(list) {
        let _ = writeln!(out, "{}  [{}]", hw.name, hw.kind.label());
        for g in &hw.groups {
            let _ = writeln!(out, "  {}", g.kind.label());
            for s in &g.sensors {
                let v = s.value.map(|v| s.unit.format(v, false)).unwrap_or_else(|| "-".into());
                let _ = writeln!(out, "    {:<34} {}", s.name, v);
                for c in &s.children {
                    let v = c.value.map(|v| c.unit.format(v, false)).unwrap_or_else(|| "-".into());
                    let _ = writeln!(out, "      {:<32} {}", c.name, v);
                }
            }
        }
    }
    let _ = writeln!(out, "\nOS: {} {}", std::env::consts::OS, std::env::consts::ARCH);
    let _ = writeln!(out, "{}: {}", if cfg!(windows) { "Administrator" } else { "Root" }, platform::is_elevated());
    let _ = writeln!(out, "{}", providers::access_status());
    let _ = writeln!(out, "\nProvider timings:");
    for t in timings {
        let _ = writeln!(out, "  {}", t);
    }
    match file {
        Some(p) => {
            let _ = std::fs::write(p, out);
        }
        None => {
            attach_console();
            print!("{}", out);
        }
    }
}

/// `dmonitor --export-logo <dir>` writes the logo as PNGs and an .ico.
fn export_logo(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    for size in [16u32, 32, 48, 64, 128, 256, 512, 1024] {
        let pm = logo::render(size, true);
        let _ = pm.save_png(dir.join(format!("dmonitor_{}.png", size)));
    }
    let _ = logo::render(512, false).save_png(dir.join("dmonitor_mark_512.png"));
    let _ = std::fs::write(dir.join("dmonitor.ico"), logo::ico_bytes());
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    config::take_config_arg(&args); // before anything reads the settings
    i18n::set(config::Config::load().language);
    if args.iter().any(|a| a == "--dump" || a == "--dump-file") {
        let file = args.iter().position(|a| a == "--dump-file").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
        dump(file);
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--crash-analyze-days") {
        attach_console();
        let days = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(30);
        #[cfg(windows)]
        match crash::analyze_history(days) {
            Some(p) => println!("Report: {}", p.display()),
            None => println!("No unexpected shutdown or blue screen in the last {} days.", days),
        }
        #[cfg(not(windows))]
        println!("--crash-analyze-days reads the Windows Event Log and is available on Windows only ({} days requested).", days);
        return Ok(());
    }
    if args.iter().any(|a| a == "--check-update") {
        attach_console();
        match update::latest() {
            Ok(Some(r)) if update::is_newer(&r.version, update::CURRENT) => println!("Update available: {} -> {}  ({})", update::CURRENT, r.version, r.url),
            Ok(Some(r)) => println!("Up to date: {} (latest release {})", update::CURRENT, r.version),
            Ok(None) => println!("No release published yet ({})", update::CURRENT),
            Err(e) => println!("Update check failed: {}", e),
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--install-update") {
        attach_console();
        match update::install_cli(args.iter().any(|a| a == "--force")) {
            Ok(m) => println!("{}", m),
            Err(e) => println!("Update failed: {}", e),
        }
        return Ok(());
    }
    if args.iter().any(|a| a == "--licenses") {
        // write_all instead of println!, so a closed pipe (`| head`) is not a panic.
        let _ = std::io::Write::write_all(&mut std::io::stdout(), (licenses::full() + "\n").as_bytes());
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--export-logo") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "assets".into());
        export_logo(&dir);
        return Ok(());
    }

    // After a self-update: wait for the previous instance to exit (and remove its .old exe)
    // before taking over as the running instance.
    update::finish_restart(&args);

    // One DMonitor at a time: a second start shows the running one's window and exits. This
    // comes before the elevated relaunch, so starting it again never asks UAC for nothing.
    // Developer test runs (DMONITOR_TEST_WINDOW) stay out of the way of a DMonitor in use.
    let testing = std::env::var_os("DMONITOR_TEST_WINDOW").is_some();
    let mut instance = if testing { None } else { instance::acquire() };
    // After an update or a restart the old copy may still be on its way out: give it a moment
    // instead of handing over to it.
    if !testing && args.iter().any(|a| a == "--wait-pid") {
        for _ in 0..50 {
            if instance.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            instance = instance::acquire();
        }
    }
    if instance.is_none() && !testing {
        instance::signal_running();
        return Ok(());
    }

    // Windows: start elevated by default, as per-core CPU sensors need administrator rights.
    // If the UAC prompt is declined, DMonitor simply continues without them.
    #[cfg(windows)]
    if !args.iter().any(|a| a == "--no-elevate") && !providers::win::is_elevated() && config::Config::load().run_as_admin {
        // This copy already waited for the old one (--wait-pid): the elevated copy must not wait
        // for that process id again after the UAC prompt, when it may belong to something else.
        let mut pass: Vec<String> = Vec::new();
        let mut rest = args.iter().skip(1);
        while let Some(a) = rest.next() {
            if a == "--wait-pid" {
                rest.next();
            } else {
                pass.push(a.clone());
            }
        }
        pass.push("--no-elevate".into()); // never loop
        drop(instance.take()); // let go, so the elevated copy becomes the instance
        // We were just started by the user: pass the right to come to the front on to the
        // elevated copy, which otherwise opens behind the window that was active.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX); // ASFW_ANY
        }
        if providers::win::restart_elevated_with(&pass) {
            return Ok(());
        }
        // UAC declined: carry on here, as the instance again.
        instance = instance::acquire();
        if instance.is_none() {
            instance::signal_running();
            return Ok(());
        }
    }
    if let Some(g) = &instance {
        g.listen();
    }
    if let Some(v) = args.iter().position(|a| a == "--updated-from").and_then(|i| args.get(i + 1)) {
        app::UPDATED_FROM.set(v.clone()).ok();
    }

    crash::install_hooks();
    // Developer self-test: DMONITOR_SELFTEST_PANIC=<seconds> makes the UI panic after a delay.
    if let Some(secs) = std::env::var("DMONITOR_SELFTEST_PANIC").ok().and_then(|v| v.parse::<u64>().ok()) {
        app::SELFTEST_PANIC_AFTER.set(std::time::Duration::from_secs(secs)).ok();
    }

    let icon = {
        let pm = logo::render(256, true);
        egui::IconData { rgba: logo::rgba(&pm), width: 256, height: 256 }
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(match app::CHANNEL {
            Some(c) => format!("DMonitor ({})", c),
            None => "DMonitor".into(),
        })
        .with_app_id("DMonitor")
        .with_inner_size([1040.0, 860.0])
        // Room for the bars, the cards, a few table rows and the graph panel together.
        .with_min_inner_size([720.0, 520.0])
        .with_icon(icon);
    // Started at sign-in with "Start minimized": open without taking the focus; the app then
    // minimizes the window or hides it in the tray right after its first frame.
    if args.iter().any(|a| a == autostart::ARG) && config::Config::load().start_minimized {
        app::START_HIDDEN.set(true).ok();
        viewport = viewport.with_active(false);
    }
    // Developer testing: DMONITOR_TEST_WINDOW=<w>x<h> opens a window of that size without taking
    // the keyboard focus, so layout checks do not disturb whoever is using the PC.
    if let Some((w, h)) = std::env::var("DMONITOR_TEST_WINDOW").ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
    }) {
        // Off-screen as well: it never shows up on the desktop (captures still work).
        viewport = viewport.with_inner_size([w, h]).with_active(false).with_position([-12000.0, 100.0]);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let _instance = instance; // held until the window closes
    eframe::run_native("DMonitor", options, Box::new(|cc| Ok(Box::new(app::DMonitorApp::new(cc)))))
}
