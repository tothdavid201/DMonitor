//! Persistent settings and saved view templates.

use crate::model::{group_key, HardwareKind, SensorKind};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColumnId {
    Value,
    Min,
    Max,
    Avg,
    Graph,
}

impl ColumnId {
    pub const ALL: [ColumnId; 5] = [ColumnId::Value, ColumnId::Min, ColumnId::Max, ColumnId::Avg, ColumnId::Graph];

    pub fn header(self) -> &'static str {
        match self {
            ColumnId::Value => crate::i18n::t("VALUE"),
            ColumnId::Min => crate::i18n::t("MIN"),
            ColumnId::Max => crate::i18n::t("MAX"),
            ColumnId::Avg => crate::i18n::t("AVG"),
            ColumnId::Graph => crate::i18n::t("HISTORY"),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ColumnId::Value => crate::i18n::t("Value"),
            ColumnId::Min => crate::i18n::t("Min"),
            ColumnId::Max => crate::i18n::t("Max"),
            ColumnId::Avg => crate::i18n::t("Average"),
            ColumnId::Graph => crate::i18n::t("History graph"),
        }
    }

    pub fn default_width(self) -> f32 {
        match self {
            ColumnId::Value => 112.0,
            ColumnId::Graph => 170.0,
            _ => 104.0,
        }
    }

    pub fn min_width(self) -> f32 {
        match self {
            ColumnId::Graph => 60.0,
            _ => 54.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub id: ColumnId,
    pub visible: bool,
    pub width: f32,
}

pub const NAME_MIN_W: f32 = 140.0;
pub const COL_MAX_W: f32 = 900.0;

/// Table layout: sensor-name column width plus the ordered value columns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Columns {
    pub name_width: f32,
    /// Stretch all columns proportionally (the graph the most) so the table fills wide windows.
    /// The widths above are then the minimum widths.
    pub stretch: bool,
    pub list: Vec<Column>,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            name_width: 340.0,
            stretch: true,
            list: ColumnId::ALL
                .iter()
                .map(|&id| Column { id, visible: id != ColumnId::Avg, width: id.default_width() })
                .collect(),
        }
    }
}

impl Columns {
    pub fn visible(&self) -> impl Iterator<Item = &Column> {
        self.list.iter().filter(|c| c.visible)
    }

    #[allow(dead_code)]
    pub fn is_visible(&self, id: ColumnId) -> bool {
        self.list.iter().any(|c| c.id == id && c.visible)
    }

    pub fn get_mut(&mut self, id: ColumnId) -> Option<&mut Column> {
        self.list.iter_mut().find(|c| c.id == id)
    }

    pub fn set_width(&mut self, id: ColumnId, w: f32) {
        if let Some(c) = self.get_mut(id) {
            // Not rounded: while stretched, a drag adds fractions of a pixel per frame.
            c.width = w.clamp(id.min_width(), COL_MAX_W);
        }
    }

    pub fn round_widths(&mut self) {
        self.name_width = self.name_width.round();
        for c in &mut self.list {
            c.width = c.width.round();
        }
    }

    /// Move `id` so it sits directly before `before` (or last when `None`).
    pub fn move_before(&mut self, id: ColumnId, before: Option<ColumnId>) {
        let Some(from) = self.list.iter().position(|c| c.id == id) else { return };
        let col = self.list.remove(from);
        let to = before.and_then(|b| self.list.iter().position(|c| c.id == b)).unwrap_or(self.list.len());
        self.list.insert(to, col);
    }

    pub fn shift(&mut self, id: ColumnId, delta: isize) {
        let Some(i) = self.list.iter().position(|c| c.id == id) else { return };
        let j = i as isize + delta;
        if j >= 0 && (j as usize) < self.list.len() {
            self.list.swap(i, j as usize);
        }
    }

    /// Repair layouts coming from older / hand-edited config files.
    pub fn sanitize(&mut self) {
        let mut seen = Vec::new();
        self.list.retain(|c| {
            let fresh = !seen.contains(&c.id);
            seen.push(c.id);
            fresh
        });
        for id in ColumnId::ALL {
            if !self.list.iter().any(|c| c.id == id) {
                self.list.push(Column { id, visible: false, width: id.default_width() });
            }
        }
        for c in &mut self.list {
            if !c.width.is_finite() || c.width <= 0.0 {
                c.width = c.id.default_width();
            }
            c.width = c.width.clamp(c.id.min_width(), COL_MAX_W);
        }
        if !self.name_width.is_finite() {
            self.name_width = 340.0;
        }
        self.name_width = self.name_width.clamp(NAME_MIN_W, 1600.0);
    }
}

/// Everything that defines "what is visible": the thing a template saves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    /// Sensor types shown. Types not listed are hidden.
    pub kinds: BTreeSet<SensorKind>,
    /// Hardware categories shown.
    pub hw_kinds: BTreeSet<HardwareKind>,
    /// Individual devices hidden (by hardware id).
    pub hidden_hw: BTreeSet<String>,
    /// Individual sensors hidden (by sensor id).
    pub hidden_sensors: BTreeSet<String>,
    /// Expand/collapse overrides by node key; missing = default.
    pub open: BTreeMap<String, bool>,
    /// Per-type expansion override applied to every device ("expand all Temperatures").
    pub open_kinds: BTreeMap<SensorKind, bool>,
    pub columns: Columns,
    /// Preferred device order (hardware ids); devices not listed keep their natural order after these.
    pub hw_order: Vec<String>,
    /// Preferred sensor-type order inside every device.
    pub kind_order: Vec<SensorKind>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            kinds: SensorKind::ALL.into_iter().collect(),
            hw_kinds: HardwareKind::ALL.into_iter().collect(),
            hidden_hw: BTreeSet::new(),
            hidden_sensors: BTreeSet::new(),
            open: BTreeMap::new(),
            open_kinds: BTreeMap::new(),
            columns: Columns::default(),
            hw_order: Vec::new(),
            kind_order: Vec::new(),
        }
    }
}

impl ViewState {
    pub fn only_kinds(kinds: &[SensorKind]) -> Self {
        Self { kinds: kinds.iter().copied().collect(), ..Default::default() }
    }

    pub fn only_hw(kinds: &[HardwareKind]) -> Self {
        Self { hw_kinds: kinds.iter().copied().collect(), ..Default::default() }
    }

    pub fn kind_rank(&self, k: SensorKind) -> usize {
        self.kind_order.iter().position(|x| *x == k).unwrap_or(1000 + k as usize)
    }

    pub fn hw_rank(&self, id: &str, natural: usize) -> usize {
        self.hw_order.iter().position(|x| x == id).unwrap_or(100_000 + natural)
    }

    pub fn is_hw_open(&self, hw_id: &str) -> bool {
        self.open.get(hw_id).copied().unwrap_or(true)
    }

    pub fn is_group_open(&self, hw_id: &str, kind: SensorKind) -> bool {
        if let Some(v) = self.open.get(&group_key(hw_id, kind)) {
            return *v;
        }
        self.open_kinds.get(&kind).copied().unwrap_or(true)
    }

    pub fn is_sensor_open(&self, sensor_id: &str) -> bool {
        self.open.get(sensor_id).copied().unwrap_or(false)
    }

    /// Expand or collapse a sensor type in every device at once.
    pub fn set_kind_open(&mut self, kind: SensorKind, open: bool) {
        let suffix = format!("#{:?}", kind);
        self.open.retain(|k, _| !k.ends_with(&suffix));
        self.open_kinds.insert(kind, open);
    }

    pub fn set_all_open(&mut self, open: bool) {
        self.open.clear();
        self.open_kinds.clear();
        if !open {
            for k in SensorKind::ALL {
                self.open_kinds.insert(k, false);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub name: String,
    pub icon: String,
    pub view: ViewState,
}

pub fn default_templates() -> Vec<Template> {
    use egui_phosphor::regular as ph;
    let mut perf = ViewState::only_kinds(&[SensorKind::Clock, SensorKind::Utilization, SensorKind::Power]);
    perf.open.insert("cpu/Clock/cores".into(), true);
    vec![
        Template { name: "All sensors".into(), icon: ph::SQUARES_FOUR.into(), view: ViewState::default() },
        Template { name: "Temperatures".into(), icon: ph::THERMOMETER.into(), view: ViewState::only_kinds(&[SensorKind::Temperature]) },
        Template {
            name: "Thermals & Fans".into(),
            icon: ph::FAN.into(),
            view: ViewState::only_kinds(&[SensorKind::Temperature, SensorKind::Fan, SensorKind::Power]),
        },
        Template { name: "Performance".into(), icon: ph::GAUGE.into(), view: perf },
        Template { name: "GPU".into(), icon: ph::GRAPHICS_CARD.into(), view: ViewState::only_hw(&[HardwareKind::Gpu]) },
        Template { name: "Storage".into(), icon: ph::HARD_DRIVES.into(), view: ViewState::only_hw(&[HardwareKind::Storage]) },
        Template {
            name: "Battery".into(),
            icon: ph::BATTERY_HIGH.into(),
            view: ViewState::only_hw(&[HardwareKind::Battery]),
        },
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub templates: Vec<Template>,
    pub active_template: Option<String>,
    pub startup_template: Option<String>,
    pub view: ViewState,
    pub favorites: Vec<String>,
    pub refresh_ms: u64,
    pub fahrenheit: bool,
    pub always_on_top: bool,
    pub nvml: bool,
    pub color_values: bool,
    pub show_summaries: bool,
    pub compact: bool,
    pub snapshot_dir: Option<PathBuf>,
    pub snapshot_clipboard: bool,
    pub snapshot_scale: f32,
    pub log_dir: Option<PathBuf>,
    pub warn_temp: f64,
    pub hot_temp: f64,
    pub crash_watch: bool,
    pub crash_watch_apps: bool,
    pub crash_auto_open: bool,
    pub crash_keep: usize,
    /// Relaunch elevated at start (needed for PawnIO per-core CPU sensors).
    pub run_as_admin: bool,
    /// Look for a newer release on GitHub at start (and once a day while running).
    pub check_updates: bool,
    /// A release the user chose to skip ("Skip this version").
    pub skip_version: Option<String>,
    /// UI language (the system's at the first start, see `Config::load`).
    pub language: crate::i18n::Lang,
    /// Sensor ids shown in the tray (Windows, Linux) or the menu bar (macOS), in order.
    pub tray: Vec<String>,
    /// Tray tiles filled with the temperature color (off: colored digits on a dark tile).
    pub tray_fill: bool,
    /// Closing the window hides it while tray icons are shown.
    pub tray_keep: bool,
    /// When started at sign-in: minimized, or hidden in the tray with `tray_keep`.
    pub start_minimized: bool,
    /// The one-time "your data stays on this computer" note was shown.
    pub privacy_seen: bool,
    /// Overview cards (CPU, GPU, memory, drive, battery) above the table.
    pub show_overview: bool,
    /// The sensor graphed on an overview card (hardware id → sensor id), as picked under the
    /// big graph. A device not listed graphs its hottest temperature (or its load).
    pub card_graph: BTreeMap<String, String>,
    /// Show this PC's name in the header, on snapshots and in copied text. Off by default:
    /// computer names often carry the owner's name, and snapshots are made to be shared.
    pub show_computer_name: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            templates: default_templates(),
            active_template: Some("All sensors".into()),
            startup_template: None,
            view: ViewState::default(),
            favorites: Vec::new(),
            refresh_ms: 1000,
            fahrenheit: false,
            always_on_top: false,
            nvml: true,
            color_values: true,
            show_summaries: true,
            compact: false,
            snapshot_dir: None,
            snapshot_clipboard: true,
            snapshot_scale: 2.0,
            log_dir: None,
            warn_temp: 75.0,
            hot_temp: 90.0,
            crash_watch: true,
            crash_watch_apps: true,
            crash_auto_open: true,
            crash_keep: 30,
            run_as_admin: true,
            check_updates: true,
            skip_version: None,
            language: crate::i18n::Lang::En,
            tray: Vec::new(),
            tray_fill: true,
            tray_keep: false,
            start_minimized: true,
            privacy_seen: false,
            show_overview: true,
            card_graph: BTreeMap::new(),
            show_computer_name: false,
        }
    }
}

/// Portable mode: a `dmonitor.json` next to the executable is used instead of the
/// per-user folder (%APPDATA% on Windows, ~/.config on Linux, ~/Library/Application Support on macOS).
pub fn portable_path() -> Option<PathBuf> {
    if let Some(p) = CONFIG_FILE.get() {
        return Some(p.clone());
    }
    std::env::current_exe().ok()?.parent().map(|d| d.join("dmonitor.json"))
}

/// `--config <file>`: the portable settings file to use instead of the one next to the exe.
/// The elevated sign-in task runs a protected copy in Program Files, which has to be told where
/// the user's own dmonitor.json is.
pub const CONFIG_ARG: &str = "--config";
pub static CONFIG_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Take `--config <file>` from the command line (an absolute path to a .json file only).
pub fn take_config_arg(args: &[String]) {
    if let Some(p) = args.iter().position(|a| a == CONFIG_ARG).and_then(|i| args.get(i + 1)).map(PathBuf::from) {
        if p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
            let _ = CONFIG_FILE.set(p);
        }
    }
}

/// The same `--config` for a copy this one starts (a restart after an update, or as administrator).
pub fn config_args() -> Vec<String> {
    CONFIG_FILE.get().map(|p| vec![CONFIG_ARG.to_string(), p.display().to_string()]).unwrap_or_default()
}

pub fn is_portable() -> bool {
    portable_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn app_dir() -> PathBuf {
    if let Some(p) = portable_path().filter(|p| p.exists()) {
        if let Some(d) = p.parent() {
            return d.to_path_buf();
        }
    }
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    #[cfg(target_os = "macos")]
    let base = home().join("Library").join("Application Support");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"));
    base.join("DMonitor")
}

fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

fn user_dir(sub: &str) -> PathBuf {
    home().join(sub).join("DMonitor")
}

/// Windows GPU ids carried the adapter's LUID up to 0.1.7 ("gpu/10de:249d/LUID_0X…_0X…"),
/// which changes at every restart, so GPU pins, favorites and hidden GPUs were lost. They are
/// numbered per model now ("gpu/10de:249d/0"); saved ids move to the first of their model.
fn migrate_gpu_ids(text: &str) -> std::borrow::Cow<'_, str> {
    const TAG: &str = "/LUID_0X";
    if !text.contains(TAG) {
        return std::borrow::Cow::Borrowed(text);
    }
    let hex = |b: &[u8]| b.iter().all(u8::is_ascii_hexdigit);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(TAG) {
        out.push_str(&rest[..i]);
        // "LUID_0X" + 8 hex + "_0X" + 8 hex
        let b = rest[i + 1..].as_bytes();
        if b.len() >= 26 && hex(&b[7..15]) && &b[15..18] == b"_0X" && hex(&b[18..26]) {
            out.push_str("/0");
            rest = &rest[i + 27..];
        } else {
            out.push_str(TAG);
            rest = &rest[i + TAG.len()..];
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// A link (symlink, junction or other reparse point) in place of a folder DMonitor writes to.
/// DMonitor often runs elevated, and another program of the same user could point such a link
/// at a system folder to have files written or deleted there as administrator.
pub fn is_link(p: &std::path::Path) -> bool {
    match std::fs::symlink_metadata(p) {
        #[cfg(windows)]
        Ok(m) => {
            use std::os::windows::fs::MetadataExt;
            m.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT
        }
        #[cfg(not(windows))]
        Ok(m) => m.file_type().is_symlink(),
        Err(_) => false,
    }
}

/// Where the unreadable settings file was copied, when this start found one (shown once).
pub static UNREADABLE_KEPT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keep a copy of a settings file that does not read, once per run.
fn keep_unreadable(path: &std::path::Path) {
    if UNREADABLE_KEPT.get().is_some() || path.parent().is_none_or(is_link) {
        return;
    }
    let copy = path.with_extension(format!("unreadable-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    if std::fs::copy(path, &copy).is_ok() {
        let _ = UNREADABLE_KEPT.set(copy);
    }
}

/// Settings from text that does not read as a whole (a hand edit, a value a newer version
/// wrote): every top-level setting that still reads is kept, and of a list (templates,
/// favorites…) every item that does.
fn lenient(text: &str) -> Option<Config> {
    use serde_json::Value;
    let Value::Object(user) = serde_json::from_str::<Value>(text).ok()? else { return None };
    let mut merged = serde_json::to_value(Config::default()).ok()?;
    let reads = |v: &Value| serde_json::from_value::<Config>(v.clone()).is_ok();
    for (k, v) in user {
        let mut trial = merged.clone();
        trial[k.as_str()] = v.clone();
        if reads(&trial) {
            merged = trial;
        } else if let Value::Array(items) = v {
            let mut kept = Vec::new();
            for item in items {
                trial[k.as_str()] = Value::Array(vec![item.clone()]);
                if reads(&trial) {
                    kept.push(item);
                }
            }
            trial[k.as_str()] = Value::Array(kept);
            if reads(&trial) {
                merged = trial;
            }
        }
    }
    serde_json::from_value(merged).ok()
}

impl Config {
    pub fn path() -> PathBuf {
        match portable_path().filter(|p| p.exists()) {
            Some(p) => p,
            None => app_dir().join("config.json"),
        }
    }

    pub fn load() -> Self {
        let path = Self::path();
        let text = std::fs::read_to_string(&path).ok().map(|s| migrate_gpu_ids(&s).into_owned());
        // A language the user picked is kept; without one (the first start) follow the system.
        let picked = text.as_deref().and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()).is_some_and(|v| v.get("language").is_some());
        let mut cfg: Config = match text.as_deref().map(serde_json::from_str::<Config>) {
            None => Config::default(),
            Some(Ok(c)) => c,
            // Never start over with defaults (the next save would erase the user's templates,
            // favorites and tray setup): keep a copy of the file, keep every setting that still
            // reads, and fall back to the last good file if nothing does.
            Some(Err(_)) => {
                keep_unreadable(&path);
                text.as_deref()
                    .and_then(lenient)
                    .or_else(|| std::fs::read_to_string(path.with_extension("json.bak")).ok().and_then(|s| serde_json::from_str(&migrate_gpu_ids(&s)).ok()))
                    .unwrap_or_default()
            }
        };
        if !picked {
            cfg.language = crate::i18n::system_language();
        }
        if cfg.templates.is_empty() {
            cfg.templates = default_templates();
        }
        cfg.refresh_ms = cfg.refresh_ms.clamp(250, 10_000);
        cfg.view.columns.sanitize();
        for t in &mut cfg.templates {
            t.view.columns.sanitize();
        }
        if let Some(name) = cfg.startup_template.clone() {
            if let Some(t) = cfg.templates.iter().find(|t| t.name == name) {
                cfg.view = t.view.clone();
                cfg.active_template = Some(name);
            }
        }
        cfg
    }

    pub fn save(&self) {
        use std::io::Write;
        let path = Self::path();
        let Some(dir) = path.parent() else { return };
        // An elevated DMonitor never writes through a link another program put in place of
        // its folder (it could point at a system folder).
        if is_link(dir) {
            return;
        }
        let _ = std::fs::create_dir_all(dir);
        let Ok(s) = serde_json::to_string_pretty(self) else { return };
        let tmp = path.with_extension("json.tmp");
        // A fresh file (never through one that is already there), on the disk before it
        // replaces the old one: a crash or power loss right after a save must not leave an
        // empty settings file.
        let _ = std::fs::remove_file(&tmp);
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
            f.write_all(s.as_bytes())?;
            f.sync_all()
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        // The last good file stays as a fallback.
        if std::fs::read_to_string(&path).ok().is_some_and(|t| serde_json::from_str::<Config>(&t).is_ok()) {
            let bak = path.with_extension("json.bak");
            let _ = std::fs::remove_file(&bak);
            let _ = std::fs::copy(&path, &bak);
        }
        let _ = std::fs::rename(&tmp, &path);
    }

    /// Switch between portable (next to the exe) and per-user storage.
    pub fn set_portable(&self, on: bool) -> std::io::Result<()> {
        let Some(p) = portable_path() else { return Ok(()) };
        if on {
            std::fs::write(&p, serde_json::to_string_pretty(self).unwrap_or_default())?;
        } else {
            if p.exists() {
                std::fs::remove_file(&p)?;
            }
            self.save();
        }
        Ok(())
    }

    pub fn snapshot_dir(&self) -> PathBuf {
        self.snapshot_dir.clone().unwrap_or_else(|| user_dir("Pictures"))
    }

    pub fn log_dir(&self) -> PathBuf {
        self.log_dir.clone().unwrap_or_else(|| user_dir("Documents").join("Logs"))
    }
}

#[cfg(test)]
mod tests {
    use super::migrate_gpu_ids;

    #[test]
    fn one_bad_value_keeps_the_rest() {
        // "En" is not a language value ("en"), and one template is broken: the rest must stay.
        let text = r#"{"language": "En", "fahrenheit": true, "favorites": ["cpu/Temperature/package"],
            "templates": [{"name": "Mine", "icon": "", "view": {}}, {"name": 5}], "run_as_admin": false}"#;
        assert!(serde_json::from_str::<super::Config>(text).is_err());
        let c = super::lenient(text).expect("lenient read");
        assert!(c.fahrenheit && !c.run_as_admin);
        assert_eq!(c.favorites, vec!["cpu/Temperature/package".to_string()]);
        assert_eq!(c.templates.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
        assert_eq!(c.language, crate::i18n::Lang::En);
        assert!(super::lenient("not json").is_none());
    }

    #[test]
    fn gpu_ids_lose_the_luid() {
        let old = r#"{"tray":["gpu/10de:249d/LUID_0X00000000_0X0001A2B3/Temperature/core"],"hidden_hw":["gpu/8086:9a60/LUID_0X00000000_0X00011747"]}"#;
        assert_eq!(migrate_gpu_ids(old), r#"{"tray":["gpu/10de:249d/0/Temperature/core"],"hidden_hw":["gpu/8086:9a60/0"]}"#);
        // Nothing else is touched.
        assert!(matches!(migrate_gpu_ids(r#"{"tray":["cpu/Temperature/package"]}"#), std::borrow::Cow::Borrowed(_)));
        assert_eq!(migrate_gpu_ids("a/LUID_0Xshort"), "a/LUID_0Xshort");
    }
}
