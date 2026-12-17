<p align="center"><img src="assets/dmonitor_128.png" width="96" alt="DMonitor logo"></p>

<h1 align="center">DMonitor</h1>
<p align="center"><b>English</b> · <a href="README.hu.md">Magyar</a></p>
<p align="center">A modern hardware sensor monitor for Windows, Linux and macOS, written in Rust. A clean tree view of every sensor, with saved templates, graphs and one-click snapshots.</p>

<p align="center">
  <b>⬇ Download:</b>
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor.exe"><b>Windows</b></a> (DMonitor.exe)
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-linux-x86_64.tar.gz"><b>Linux</b></a> (x86_64)
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-macos.zip"><b>macOS</b></a> (Apple silicon + Intel)
</p>
<p align="center">
  <a href="https://tothdavid201.github.io/DMonitor/">Website</a>
  &nbsp;·&nbsp;
  <a href="CODE_SIGNING_POLICY.md">Code signing &amp; privacy</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/tothdavid201/DMonitor/releases">Releases</a>
</p>

![DMonitor](docs/screenshot.png)

## Features

| | |
|---|---|
| **Tree view** | Device → sensor type → sensor (→ sub-sensor, e.g. per-core clocks), with Value / Min / Max / Average / History columns |
| **Overview cards** | Above the table: CPU, each GPU, memory, the system drive and the battery at a glance, the hottest temperature on a colored tile (as in the tray), the load, clock and power beside it and a small graph. Click a card for its big graph; the buttons under it switch to the device's other values (load, power, clock…), and what you pick there becomes the card's small graph, with its value written on the card. **Turn them on or off** with the four-squares button next to *Expand* / *Collapse* (or Settings → Display); they are on at the first start. |
| **Flexible columns** | Drag a column title to **reorder**, drag its edge to **resize**, double-click the edge to **auto-fit**. Right-click the header: show / hide columns, order, reset. In wide windows the columns **stretch proportionally** (the history graph the most); the widths you set act as minimums. |
| **Drag & drop** | Drag a **device** header to reorder devices, a **type group** (e.g. Clocks) to reorder types in every device, **favorites** to reorder favorites. Right-click a device: Up / Down / reset order. |
| **Templates** | Saved views: visible types, devices, order, expanded groups, hidden sensors and the column layout (order + width). One click or `Ctrl+1…9`. Built in: *All sensors, Temperatures, Thermals & Fans, Performance, GPU, Storage, Battery*. A `•` marks a modified template, with Save / Revert buttons. A startup template can be set. |
| **Type chips** | Click: show / hide a type. **Shift/Ctrl+click or double-click: only this type, expanded in every device.** Right-click: expand / collapse everywhere. |
| **Group headers** | Click: expand / collapse. **Shift+click: expand / collapse the same type in every device.** |
| **Snapshot** 📷 | Renders the visible rows **at full length** (not just what fits on screen) onto a clean PNG card: logo, time, template name, mini graphs (the computer's name only if you turn it on). Saved to `Pictures/DMonitor` and copied to the clipboard. `Ctrl+S` / `F12`, 1×/2×/3× resolution. |
| **Favorites** ★ | Pin any sensor (double-click / right-click); favorites show at the top. |
| **Tray / menu bar** | Pick sensors in Settings → *Tray* (or right-click any temperature, load or power sensor → **Show in tray**), as many as you like. Each one becomes a small tile with its value, and the tile's color follows the temperature: cyan when cool, then green, yellow from *Warm from*, red from *Hot from* (load from 0 to 100 %). Windows and Linux show one icon per sensor, the macOS menu bar shows the tiles side by side. They keep updating while the window is minimized. With **Keep running in the tray**, closing or minimizing the window hides it in the tray (the DMonitor icon stands there when no sensor is picked). Click a tile to open DMonitor, right-click it to remove it or quit. Settings → *Tray* lists them with a live preview. Windows puts new icons under the **^** arrow next to the clock at first: drag them onto the taskbar (or use the *Taskbar settings…* button) and Windows keeps them there. |
| **Start at sign-in** | Settings → *Startup*: **Start DMonitor when I sign in**, and **Start minimized** (with *Keep running in the tray* on, it starts hidden in the tray). On Windows, while DMonitor runs as administrator (the default), this is a Task Scheduler task named *DMonitor* that starts it as administrator without a UAC prompt, on battery too; otherwise it is an entry under Startup apps. macOS: a LaunchAgent (move `DMonitor.app` to Applications first). Linux: an entry in `~/.config/autostart`. |
| **Privacy** | Settings → *Privacy* says it in plain words: everything stays on this computer, nothing is collected or sent (no telemetry, no account). The only automatic connection is the update check to GitHub, which you can turn off. The computer's name is hidden by default (header, snapshots, copied text); *Show the computer name* brings it back. Crash reports leave out your user folder, login name and computer name. See [Code signing and privacy](#code-signing-and-privacy). |
| **Detail graph** | Click a sensor for a large graph of the last 15 minutes, with hover values and Now / Min / Max / Avg. |
| **Search** | `Ctrl+F`: filter by device, type or sensor name. |
| **CSV logging** | `F5`: every sensor to CSV (`Documents/DMonitor/Logs`), Excel friendly. |
| **Language** | The first start follows the system language (Hungarian on a Hungarian system, English otherwise); switch in Settings → *Language* (instantly, no restart). Sensor names stay in English. |
| **More** | Device summary in the device row (e.g. `70°C · 12% · 4.55 GHz · 16.6 W`), colored values with adjustable temperature thresholds, °C/°F, always on top, compact rows, copy as text (`Ctrl+Shift+C`), reset Min/Max (`Ctrl+R`), expand / collapse all (`Ctrl+E` / `Ctrl+Shift+E`), hidden devices / sensors. |

![Snapshot](docs/snapshot-temperatures.png)

## Platforms

| | Windows 10 / 11 (x64) | Linux (x86_64) | macOS 11+ (Apple silicon and Intel) |
|---|---|---|---|
| **Download** | [`DMonitor.exe`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor.exe), a single portable exe | [`DMonitor-linux-x86_64.tar.gz`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-linux-x86_64.tar.gz): binary, icon, `.desktop` file | [`DMonitor-macos.zip`](https://github.com/tothdavid201/DMonitor/releases/latest/download/DMonitor-macos.zip): `DMonitor.app`, universal |
| **Temperatures** | CPU per core (PawnIO), package, ACPI / ASUS EC, GPU, NVMe, battery | Every hwmon chip: CPU per core (coretemp / k10temp), GPU (amdgpu / NVML / nouveau), NVMe / SATA (drivetemp), Wi-Fi, ACPI, super-I/O, laptop EC | SMC (Intel) or IOHID sensors (Apple silicon): CPU / SoC dies, per-core on Intel, GPU, SSD, battery |
| **Fans, voltages** | ASUS EC fans, NVIDIA GPU voltage | Every hwmon fan / voltage / current the kernel exposes | Fans (SMC: named, % of maximum) |
| **Power** | CPU package / cores / GT / DRAM (RAPL), NVIDIA GPU | CPU package / cores / DRAM (RAPL, **root**), PL1 / PL2, AMD and NVIDIA GPU | Total system power (SMC, where the Mac reports it), CPU package power (SMC, Intel Macs) |
| **Clocks, loads** | Per core and per thread, GPU engines and **GPU Total** (the busiest engine, as in Task Manager) | Per core and per thread, AMD / Intel / NVIDIA GPU | Per thread load, GPU load (the CPU's rated clock is in its tooltip) |
| **Storage** | NVMe health (SMART), activity, rates, IOPS, latency, space | Activity, rates, IOPS, latency, space per mount; NVMe health (**root**) | Space and read / write rates per volume |
| **Crash Watch** | Event Log: blue screens, shutdowns, app crashes, GPU resets, WHEA | systemd journal: kernel panics (pstore), unexpected shutdowns, core dumps, GPU hangs / Xid, MCE, OOM killer, I/O errors | Panic and crash reports, the kernel's "previous shutdown cause" |
| **Tray** | Notification area, one tile per sensor | System tray (StatusNotifierItem: KDE and most desktops; GNOME with the AppIndicator extension), one tile per sensor | Menu bar, the tiles side by side in one item |
| **Self-update** | Swaps the exe | Replaces the binary (when its file is writable by you) | Swaps `DMonitor.app` |

**Windows:** download and run, nothing to install (settings live next to the exe in portable mode, or in `%APPDATA%\DMonitor`). Releases are not code-signed yet, so Windows shows a SmartScreen warning ("Unknown publisher") for the downloaded exe: click **More info → Run anyway**. Every release lists the SHA-256 of its files, and the built-in updater checks it. See [Code signing and privacy](#code-signing-and-privacy).

**Linux:** unpack and run `./dmonitor` (X11 or Wayland, OpenGL). No driver and no root needed; root only adds CPU package power (the RAPL energy counters are root-only since Linux 5.10) and NVMe health: `sudo ./dmonitor --dump` shows them once. Crash Watch reads the system journal: on most distributions your user can (groups `systemd-journal`, `adm` or `wheel`), and only a persistent journal shows how the previous boot ended. `README.txt` in the archive shows how to add DMonitor to the app menu.

**macOS:** unzip and move `DMonitor.app` to Applications. The app is not notarized by Apple (it is ad-hoc signed), so the first start needs **right-click → Open** (or System Settings → Privacy & Security → *Open Anyway*). No driver and no admin rights are used. Not available on macOS: CPU package power on Apple silicon and per-core voltages (Apple exposes them only to `powermetrics`, which needs root), drive health (SMART) and live CPU clocks (macOS reports only the rated maximum, which DMonitor shows in the CPU's tooltip). The system and data volumes of an APFS container (`/` and `/System/Volumes/Data`) share their space, so they show as one drive.

## Crash Watch ♥

While it runs, DMonitor keeps a **black box**: the last 10 minutes of every sensor in memory and in small rotating CSV segments on disk (fsynced every 2–3 s), so the final minutes survive a blue screen or a power cut.

| What it detects | How |
|---|---|
| **Blue screen (BSOD)** | After the reboot: `WER-SystemErrorReporting 1001`, `Kernel-Power 41` with a stop code. The stop code's name and meaning (e.g. `0x116 VIDEO_TDR_FAILURE` → GPU driver) |
| **Unexpected shutdown / freeze** | `Kernel-Power 41` without a stop code, `EventLog 6008`, a held power button. Normal Windows shutdowns (`1074`/`6006`/`13`) are **not** reported |
| **App crashes** | Live, every 5 s: `Application Error 1000`. App name, faulting module (e.g. an NVIDIA driver DLL), exception code with an explanation (`c0000005`, `c000001d`, …) |
| **GPU driver resets** | `Display 4101`, `nvlddmkm` Xid, `LiveKernelEvent 141/117/1b0/193` |
| **Hardware errors** | `WHEA-Logger` (fatal and corrected), firmware CPU throttling, low memory, disk errors |
| **DMonitor's own crashes** | Panic hook and native exception filter (signal handler on Linux / macOS), reported at the next start |

On **Linux** the same reports come from the systemd journal: kernel panics kept in pstore, a previous boot that ended without a shutdown entry, `systemd-coredump` app crashes, GPU hangs (amdgpu / i915) and NVIDIA Xid errors, machine-check / EDAC hardware errors, CPU thermal throttling, the out-of-memory killer and disk I/O errors. On **macOS** they come from the panic and crash reports in `DiagnosticReports` and the "previous shutdown cause" the kernel logs at boot (power button, power loss, thermal protection, watchdog).

Every incident gets a **report** (Crash Watch window + `report.html` + `sensors.csv`):
* **Likely causes:** the meaning of the stop code or exception, plus sensor-based rules: CPU ≥ 95 °C, GPU ≥ 88 °C, SSD ≥ 72 °C, GPU thermal throttling or power limit, clock drops under load, full RAM / commit / VRAM, empty battery, stopped fan, load vs. idle pattern.
* **Final readings:** last, max (last 30 s), max and average (5 minutes).
* **Graphs** of the minutes before the incident.

After a system crash the window opens by itself; live incidents raise a notification with a "View report" link. The ♥ button in the header turns red for new reports. Reports live in the `crash/incidents` folder of the settings folder (see *Build and run*).

## Sensor sources on Windows (no kernel driver needed)

| Device | Source | Data |
|---|---|---|
| CPU | PDH *Processor Information*, *Energy Meter* (Intel RAPL), topology API | Effective clock per core (P/E core aware), load per thread, Package / IA Cores / GT / DRAM power |
| CPU (PawnIO, admin) | [PawnIO](https://pawnio.eu) driver + the bundled `IntelMSR` module, **read-only** | **Per-core temperatures** (Cores (Max) + Core #n), **Package**, **VID** per core, **PL1 / PL2 / PL4** |
| Mainboard | ACPI thermal zones (PDH), **ASUS ATK ACPI** (`\\.\ATKACPI`) | `\_TZ.*` temperatures; on ASUS machines CPU / PCH / GPU temperature and fan RPM |
| GPU (any vendor) | DXGI + PDH *GPU Engine* / *GPU Adapter Memory* | 3D / Copy / Video / Compute load, dedicated and shared memory |
| NVIDIA GPU | NVML (`nvml.dll`) + NVAPI (`nvapi64.dll`) | **GPU voltage**, GPU / **Hot Spot** (+ Memory Junction / Board when present), GPU power + Power Limit, Graphics / Memory / Video clocks, GPU / Memory / **Frame Buffer** / **Video Engine** / **Bus Interface** / 3D / Copy load, Dedicated / Shared Memory, PCIe, Power / Temperature / Utilization limits, P-state |
| NVMe SSD | `IOCTL_STORAGE_QUERY_PROPERTY` (NVMe SMART log) | Temperatures, health %, spare, power-on hours, cycles, unsafe shutdowns, media errors, TB read / written |
| Disks | PDH *PhysicalDisk*, `GetDiskFreeSpaceEx` | Used space, activity, read / write MB/s, IOPS, latency |
| Battery | Battery IOCTL (`starship-battery`) | Voltage, charge / discharge W, design / full / current capacity, wear, charge level, cycle count |
| Memory | `GlobalMemoryStatusEx` | Physical and virtual (commit) usage |
| Network | PDH *Network Adapter / Interface* | Down / up speed, session traffic (virtual adapters only after traffic) |

**Administrator mode:** DMonitor starts as administrator by default (UAC prompt) because the per-core CPU data needs it. Decline the prompt and it keeps running without admin rights; everything except PawnIO still works. Turn it off in Settings → *Hardware access* → "Always start as administrator", or use `--no-elevate`.

**PawnIO:** a free, signed, open-source driver (Windows only). If it is missing, Settings → *Hardware access* installs it with one button (`winget install namazso.PawnIO`). The status bar tells you when per-core temperatures are off. DMonitor ships the official `IntelMSR.bin` module ([PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) 0.2.12, LGPL-2.1, license: `assets/pawnio/COPYING`) and only reads registers.

### Linux and macOS

| Device | Linux | macOS |
|---|---|---|
| CPU | `/proc/stat`, cpufreq, topology (P/E cores), RAPL (`/sys/class/powercap`), hwmon `coretemp` / `k10temp` / `zenpower` | sysinfo: load per thread, rated clock; IOHID / SMC temperatures |
| Mainboard | hwmon: ACPI, PCH, super-I/O (`nct6775`, `it87`, …), laptop EC (`asus`, `thinkpad`, `dell_smm`, …); name from DMI | SMC fans and total power, other SMC / IOHID temperatures |
| GPU | NVML (NVIDIA, same sensors as on Windows without the NVAPI extras), amdgpu sysfs (load, VRAM) + hwmon (edge / junction / memory, fan, power, clocks), i915 / xe clock | sysinfo: load, memory; GPU temperatures |
| Storage | `/sys/block/*/stat`, `statvfs`, NVMe SMART log ioctl (root), hwmon `nvme` / `drivetemp` | sysinfo: volumes (space, read / write rates); SSD temperature |
| Battery, memory, network | `starship-battery`, `/proc/meminfo`, `/proc/net/dev` | `starship-battery`, sysinfo |

## Updates

At start (and once a day while running) DMonitor looks for the latest release on GitHub. When there is a newer one, a green **Update** button and a notification appear. **Install & restart** downloads the package for your system (`DMonitor.exe`, `DMonitor-linux-x86_64.tar.gz` or `DMonitor-macos.zip`), checks its size and SHA-256 (against GitHub's published digest), puts the new version in place (Windows: swaps the exe; Linux: replaces the binary in one atomic step; macOS: swaps `DMonitor.app`) and restarts. HTTPS uses WinHTTP on Windows and rustls elsewhere, and only `https://` addresses on GitHub are accepted. You can skip a version ("Skip this version") or turn the check off in Settings → *Updates*. The check is a single request to `api.github.com`; nothing about your PC is sent.

**Publishing a new version** (for developers): one command sets the version in `Cargo.toml`, checks that it builds, commits, tags (with the release notes in the tag message) and pushes:

```powershell
.\scripts\release.ps1 0.2.0 -Notes "- New: ...`n- Fixed: ..."
```

The tag starts the release workflow (`.github/workflows/release.yml`) on GitHub Actions: it builds and tests `DMonitor.exe` on a GitHub-hosted Windows runner, signs it once code signing is set up (the signing step is in place but not active), builds and smoke-tests the Linux and macOS packages (`.github/workflows/build-unix.yml`), then creates the GitHub release with all three files at once. Release files are never built on a personal computer. Running copies of DMonitor offer the update at their next start (or within a day). To build the packages yourself: `scripts/package-linux.sh` on Linux, `scripts/package-macos.sh` on a Mac.

### Limitations

Windows, not supported yet: SuperIO voltages / fans on desktop boards, GPU power rails (Core Power Supply / Frame Buffer / 8-PIN voltage and current), GPU Crossbar / System Domain clocks, IccMax, and per-core temperatures on AMD CPUs (that needs another PawnIO module). No SATA SMART attributes yet (NVMe only), and no AMD/Intel dGPU temperatures (load and memory only).

Linux: sensors appear only for chips that have a kernel driver loaded (for desktop super-I/O chips you may need `sensors-detect` or the `nct6775` / `it87` module). No SATA SMART attributes, no NVAPI-only NVIDIA readings (hot spot, memory junction, core voltage), and Intel GPU load is not shown. The binary is x86_64 only for now.

macOS: see *Platforms* above. The app is ad-hoc signed, not notarized.

## Build and run

```powershell
cargo build --release
.\target\release\dmonitor.exe
```

On Linux and macOS: `cargo build --release && ./target/release/dmonitor` (Rust stable and a C compiler; no other packages needed).

* `dmonitor --dump` / `--dump-file <file>`: print every sensor (to the console or a file), with the hardware access status (PawnIO, root-only readings) and provider timings
* `dmonitor.exe --no-elevate`: start without asking for admin rights (Windows)
* `dmonitor.exe --export-logo <dir>`: export the logo PNGs and `.ico`
* `dmonitor.exe --check-update`: is there a newer release on GitHub?
* `dmonitor.exe --install-update [--force]`: download and install the latest release without the UI
* `dmonitor.exe --crash-analyze-days <n>`: report on the latest unexpected shutdown / blue screen of the last n days from the real event log (no sensor data; Windows)

Settings and templates live in `config.json` in the settings folder: `%APPDATA%\DMonitor` on Windows, `~/.config/DMonitor` on Linux (`$XDG_CONFIG_HOME`), `~/Library/Application Support/DMonitor` on macOS. **Portable mode** (Settings → Templates & data): with a `dmonitor.json` next to the program the app uses that and writes nothing to the user folder, handy on a USB stick.

## Structure

```
src/
  main.rs          window, icon, CLI switches
  app.rs           the whole UI: tree table, template bar, type chips, graph, settings, shortcuts
  theme.rs         dark theme, colors, system UI font + Phosphor icons
  fonts.rs         UI font per OS (Segoe UI, San Francisco, fontconfig's sans-serif), egui's font as fallback
  platform.rs      OS helpers: admin / root, computer name, open a folder or a link
  i18n/            UI language: t() / tr!() lookup, Hungarian dictionaries (hu_ui.rs, hu_crash.rs)
  model.rs         Hardware → SensorGroup → Sensor model, units
  monitor.rs       background thread: sampling, min/max/avg/history, CSV log
  config.rs        settings + view templates (ViewState)
  snapshot.rs      full-length PNG rendering (tiny-skia + ab_glyph)
  autostart.rs     start at sign-in: Task Scheduler task or Run key (Windows), LaunchAgent (macOS), XDG autostart (Linux)
  tray.rs          tray tiles (one icon each on Windows and Linux, one strip in the macOS menu bar; tray-icon, drawn with tiny-skia + ab_glyph)
  crash/           Crash Watch: recorder.rs (black box), events.rs (Windows Event Log), journal.rs (Linux journal), diag.rs (macOS reports), analysis.rs (causes), report.rs (HTML), mod.rs (watcher, session, panic hook)
  crash_view.rs    Crash Watch window
  update.rs        update check (GitHub Releases; WinHTTP or rustls), download, SHA-256, exe / binary / app swap
  update_view.rs   update button, window and settings
  logo.rs          procedural logo (the app icon and the exe .ico are rendered from it, build.rs)
  providers/       Windows: cpu (+ PawnIO MSR), system (ACPI + ASUS ATK), memory, gpu (DXGI/PDH/NVML/NVAPI), nvapi, pawnio, storage (NVMe SMART), network, pdh, win
                   shared: battery, nvgpu (NVML sensors), procfs (Linux text parsers, unit-tested everywhere)
                   linux/: cpu, memory, gpu, storage, network, hwmon    macos/: sysinfo provider, smc (fans, power)
```

Renderer: eframe/egui **glow (OpenGL)** on every OS. wgpu was tried too, but with DX12 it used ~380 MB of memory because it creates a probe device on both GPUs. With OpenGL it is about 170 MB without NVML, and the exe is about 11 MB.

## Code signing and privacy

Releases are **not code-signed yet**. Free signing through SignPath Foundation is planned once the project qualifies for it; until then every release lists the SHA-256 of its files and the updater checks it before installing. When signing starts, only files built by GitHub Actions from this repository's tagged source will be signed, each request approved by the maintainer: [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md).

DMonitor sends no telemetry, sensor data or crash data anywhere. Its only automatic network request is the update check (one request to `api.github.com` at start and once a day, identifying itself only as `DMonitor/<version>`), which Settings → *Updates* turns off. Downloads (an update, the PawnIO driver) happen only when you click them.

## Disclaimer and trademarks

DMonitor is provided as is, without warranty of any kind (see the [MIT license](LICENSE)). Sensor readings come from the hardware and its drivers and can be inaccurate or missing; Crash Watch's causes are educated guesses from the logs, not a diagnosis. Installing the optional PawnIO driver is your choice; DMonitor only reads through it.

Windows, macOS, Linux, NVIDIA, Intel, AMD, ASUS and the other product names mentioned are trademarks of their owners. DMonitor is an independent project and is not affiliated with or endorsed by them.

## License

[MIT](LICENSE). DMonitor is built from open-source crates and fonts under their own licenses; their full texts are in [`licenses/`](licenses), in the program (Settings → About → *Open-source licenses*, or `dmonitor --licenses`) and in the Linux and macOS packages. The bundled PawnIO `IntelMSR` module (release 0.2.12, unmodified) is LGPL-2.1 ([`assets/pawnio/COPYING`](assets/pawnio/COPYING)). Details: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
