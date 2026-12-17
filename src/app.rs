//! The DMonitor user interface.

use crate::i18n::{t, td};
use crate::config::{default_templates, ColumnId, Columns, Config, Template, ViewState, NAME_MIN_W};
use crate::model::*;
use crate::monitor::{Command, Monitor, Snapshot};
use crate::platform;
use crate::snapshot::{self, SnapKind, SnapMeta, SnapRow};
use crate::theme::{self, *};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Frame, Id, Layout, Margin, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextureHandle, Ui,
};
use egui_phosphor::regular as ph;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "crash_view.rs"]
mod crash_view;
#[path = "update_view.rs"]
mod update_view;

const FAV_KEY: &str = "__favorites";

/// Developer self-test (DMONITOR_SELFTEST_PANIC): panic the UI after this delay.
pub static SELFTEST_PANIC_AFTER: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
/// Set by `--updated-from <version>` after a self-update.
pub static UPDATED_FROM: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// "beta" in builds made with DMONITOR_CHANNEL=beta (shown in the title and About); None in releases.
pub const CHANNEL: Option<&str> = option_env!("DMONITOR_CHANNEL");
/// Started at sign-in with "Start minimized".
pub static START_HIDDEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

enum Row<'a> {
    FavHeader { open: bool, count: usize },
    Fav { hw: &'a Hardware, s: &'a Sensor },
    Hw { hw: &'a Hardware, open: bool },
    Group { hw: &'a Hardware, g: &'a SensorGroup, open: bool, count: usize },
    Sensor { s: &'a Sensor, depth: u8, open: bool },
}

#[derive(Clone, PartialEq, Debug)]
enum DragItem {
    Hw(String),
    Group(String, SensorKind),
    Fav(String),
}

struct RowDrag {
    item: DragItem,
    label: String,
    icon: &'static str,
    color: Color32,
}

#[derive(Clone, Debug)]
enum DropAt {
    Hw(Option<String>),
    Group(Option<SensorKind>),
    Fav(Option<String>),
}

/// Row rectangles collected while painting, used to resolve drag & drop.
#[derive(Default)]
struct DropTargets {
    hw: Vec<(String, Rect)>,
    groups: Vec<(String, SensorKind, Rect)>,
    favs: Vec<(String, Rect)>,
    block_end: HashMap<String, f32>,
}

impl DropTargets {
    /// Where a dragged row would land for pointer height `y`: (slot, marker y, marker x).
    fn slot(&self, item: &DragItem, y: f32) -> Option<(DropAt, f32, f32)> {
        match item {
            DragItem::Hw(id) => {
                let x = self.hw.first()?.1.left() + 4.0;
                for (h, r) in self.hw.iter().filter(|(h, _)| h != id) {
                    if y < r.center().y {
                        return Some((DropAt::Hw(Some(h.clone())), r.top() - 2.0, x));
                    }
                }
                let last = self.hw.last()?;
                let end = self.block_end.get(&last.0).copied().unwrap_or(last.1.bottom());
                Some((DropAt::Hw(None), end + 2.0, x))
            }
            DragItem::Group(hw, kind) => {
                let mine: Vec<&(String, SensorKind, Rect)> = self.groups.iter().filter(|(h, _, _)| h == hw).collect();
                let x = mine.first()?.2.left() + 22.0;
                for (_, k, r) in mine.iter().filter(|(_, k, _)| k != kind) {
                    if y < r.center().y {
                        return Some((DropAt::Group(Some(*k)), r.top() - 1.0, x));
                    }
                }
                let end = self.block_end.get(hw).copied()?;
                Some((DropAt::Group(None), end, x))
            }
            DragItem::Fav(id) => {
                let x = self.favs.first()?.1.left() + 22.0;
                for (f, r) in self.favs.iter().filter(|(f, _)| f != id) {
                    if y < r.center().y {
                        return Some((DropAt::Fav(Some(f.clone())), r.top() - 1.0, x));
                    }
                }
                let end = self.block_end.get(FAV_KEY).copied().or(self.favs.last().map(|f| f.1.bottom()))?;
                Some((DropAt::Fav(None), end, x))
            }
        }
    }
}

/// Column geometry for one frame, relative to a row's left edge.
struct TableLayout {
    name_w: f32,
    cols: Vec<(ColumnId, f32, f32)>, // (column, x offset, width)
    total: f32,
    /// Stretch factor: a column with weight `w` is shown `1 + k·w` times its configured width.
    k: f32,
}

/// Share of the spare width a column gets when the table is stretched (per pixel of its width).
fn stretch_weight(id: Option<ColumnId>) -> f32 {
    if id == Some(ColumnId::Graph) {
        2.5 // a wider history is the most useful use of a wide window
    } else {
        1.0
    }
}

impl TableLayout {
    fn new(c: &Columns, avail: f32) -> Self {
        let base: Vec<(ColumnId, f32)> = c.visible().map(|c| (c.id, c.width)).collect();
        let natural = c.name_width + base.iter().map(|b| b.1).sum::<f32>();
        let spare = if c.stretch { (avail - natural).max(0.0) } else { 0.0 };
        let wsum = c.name_width * stretch_weight(None) + base.iter().map(|(id, w)| w * stretch_weight(Some(*id))).sum::<f32>();
        let k = if wsum > 0.0 { spare / wsum } else { 0.0 };
        let name_w = (c.name_width * (1.0 + k * stretch_weight(None))).floor();
        let mut x = name_w;
        let mut cols = Vec::new();
        for (id, w) in base {
            let dw = (w * (1.0 + k * stretch_weight(Some(id)))).floor();
            cols.push((id, x, dw));
            x += dw;
        }
        // Rounding leftovers go to the last column so the table ends exactly at the window edge.
        if spare > 0.0 {
            let rest = (avail - x).max(0.0).floor();
            match cols.last_mut() {
                Some(last) => last.2 += rest,
                None => {}
            }
            x += if cols.is_empty() { 0.0 } else { rest };
        }
        Self { name_w, cols, total: x, k }
    }

    /// Displayed width per configured pixel, to turn a drag on screen into a configured width.
    fn scale(&self, id: Option<ColumnId>) -> f32 {
        1.0 + self.k * stretch_weight(id)
    }
}

/// Widest content per column, measured while painting (for auto-fit).
#[derive(Default)]
struct Fit {
    name: f32,
    cols: HashMap<ColumnId, f32>,
}

fn sorted_hw_ids(view: &ViewState, snap: &Snapshot) -> Vec<String> {
    let mut v: Vec<(usize, &Hardware)> = snap.hardware.iter().enumerate().collect();
    v.sort_by_key(|(i, h)| view.hw_rank(&h.id, *i));
    let mut ids: Vec<String> = v.into_iter().map(|(_, h)| h.id.clone()).collect();
    // Remember the place of devices that are currently absent (e.g. unplugged).
    for id in &view.hw_order {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids
}

#[derive(Clone)]
enum Action {
    ToggleOpen(String, bool),
    ToggleKindEverywhere(SensorKind, bool),
    SoloKind(SensorKind),
    HideKind(SensorKind),
    HideHw(String),
    SoloHw(String),
    SetHwGroupsOpen(String, bool),
    HideSensor(String),
    ToggleFavorite(String),
    Select(String),
    CopyText(String),
    MoveHw(String, isize),
    ResetOrder,
    ToggleTray(String),
}

struct Toast {
    text: String,
    path: Option<PathBuf>,
    until: Instant,
    error: bool,
    incident: Option<String>,
    update: bool,
}

struct SaveDialog {
    name: String,
    icon: &'static str,
    focus: bool,
}

pub struct DMonitorApp {
    cfg: Config,
    monitor: Monitor,
    snap: Arc<Snapshot>,
    search: String,
    selected: Option<String>,
    logo: Option<TextureHandle>,
    toast: Option<Toast>,
    show_settings: bool,
    save_dialog: Option<SaveDialog>,
    /// Template being renamed: its current name and the name typed so far.
    rename: Option<(String, String)>,
    dirty: Option<Instant>,
    elevated: bool,
    computer: String,
    focus_search: bool,
    snap_tx: Sender<Result<PathBuf, String>>,
    snap_rx: Receiver<Result<PathBuf, String>>,
    snapping: bool,
    log_started: Option<Instant>,
    last_on_top: Option<bool>,
    row_drag: Option<RowDrag>,
    col_drag: Option<ColumnId>,
    fit_cur: RefCell<Fit>,
    fit_last: Fit,
    crash_open: bool,
    crash_sel: Option<String>,
    crash_list: Vec<crate::crash::analysis::Incident>,
    crash_rev: u64,
    crash_loaded: bool,
    crash_status: crate::crash::CrashShared,
    started: Instant,
    updater: crate::update::Updater,
    update_checked: Option<Instant>,
    update_seen: String,
    update_manual: bool,
    update_open: bool,
    tray: crate::tray::Tray,
    /// "Quit" from the tray menu: let the window close even with "keep running in the tray".
    quitting: bool,
    /// "Reset all settings" was clicked once (a second click within 5 s resets).
    reset_armed: Option<Instant>,
    /// The window is hidden in the tray.
    in_tray: bool,
    tray_shown_at: Option<Instant>,
    /// Minimized start not settled yet (minimize, or hide until the tray icon is up).
    start_pending: bool,
    /// Frames drawn so far (eframe shows the window after the first one).
    frames: u64,
    /// Starts at sign-in (asked from the OS when the settings first open).
    autostart_on: Option<bool>,
}

const TEMPLATE_ICONS: &[&str] = &[
    ph::BOOKMARK_SIMPLE,
    ph::THERMOMETER,
    ph::FAN,
    ph::LIGHTNING,
    ph::GAUGE,
    ph::CPU,
    ph::GRAPHICS_CARD,
    ph::HARD_DRIVES,
    ph::BATTERY_HIGH,
    ph::GAME_CONTROLLER,
    ph::CAMERA,
    ph::STAR,
    ph::ROCKET,
    ph::SNOWFLAKE,
];

impl DMonitorApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install(&cc.egui_ctx);
        let cfg = Config::load();
        let crash_opts = crate::crash::CrashOptions { enabled: cfg.crash_watch, watch_apps: cfg.crash_watch_apps, keep: cfg.crash_keep };
        let monitor = Monitor::start(cc.egui_ctx.clone(), Duration::from_millis(cfg.refresh_ms), cfg.nvml, crash_opts);
        let pm = crate::logo::render(96, true);
        let img = egui::ColorImage::from_rgba_unmultiplied([96, 96], &crate::logo::rgba(&pm));
        let logo = Some(cc.egui_ctx.load_texture("logo", img, egui::TextureOptions::LINEAR));
        let (snap_tx, snap_rx) = channel();
        let mut app = Self {
            snap: monitor.snapshot(),
            cfg,
            monitor,
            search: String::new(),
            selected: None,
            logo,
            toast: None,
            show_settings: false,
            save_dialog: None,
            rename: None,
            dirty: None,
            elevated: platform::is_elevated(),
            computer: platform::computer_name(),
            focus_search: false,
            snap_tx,
            snap_rx,
            snapping: false,
            log_started: None,
            last_on_top: None,
            row_drag: None,
            col_drag: None,
            fit_cur: RefCell::new(Fit::default()),
            fit_last: Fit::default(),
            crash_open: false,
            crash_sel: None,
            crash_list: Vec::new(),
            crash_rev: 0,
            crash_loaded: false,
            crash_status: Default::default(),
            started: Instant::now(),
            updater: crate::update::Updater::new(Some(cc.egui_ctx.clone())),
            update_checked: None,
            update_seen: String::new(),
            update_manual: false,
            update_open: false,
            tray: crate::tray::Tray::new(&cc.egui_ctx),
            quitting: false,
            reset_armed: None,
            in_tray: false,
            tray_shown_at: None,
            start_pending: START_HIDDEN.get().copied().unwrap_or(false),
            frames: 0,
            autostart_on: None,
        };
        // A second start asks this one to show its window; it needs the context to wake the UI.
        crate::instance::set_context(cc.egui_ctx.clone());
        // A sign-in task from 0.1.5 may run the exe from a folder anyone can write to.
        std::thread::spawn(crate::autostart::secure_existing);
        if let Some(from) = UPDATED_FROM.get() {
            app.toast(tr!("Updated to DMonitor {} (from {})", crate::update::CURRENT, from), None, false);
        } else if !app.cfg.privacy_seen {
            // Once: say up front that nothing leaves the PC (details in Settings → Privacy).
            app.toast(t("Your data stays on this computer: DMonitor collects and sends nothing. Details: Settings → Privacy."), None, false);
            if let Some(toast) = app.toast.as_mut() {
                toast.until = Instant::now() + Duration::from_secs(12);
            }
            app.cfg.privacy_seen = true;
            app.mark_dirty();
        }
        if let Some(kept) = crate::config::UNREADABLE_KEPT.get() {
            let name = kept.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            app.toast(tr!("Some settings could not be read and are back to their defaults; the rest are kept. The old file is saved as {}.", name), Some(kept.clone()), true);
            if let Some(toast) = app.toast.as_mut() {
                toast.until = Instant::now() + Duration::from_secs(15);
            }
        }
        app
    }

    fn mark_dirty(&mut self) {
        self.dirty = Some(Instant::now());
    }

    fn toast(&mut self, text: impl Into<String>, path: Option<PathBuf>, error: bool) {
        self.toast = Some(Toast { text: text.into(), path, until: Instant::now() + Duration::from_secs(5), error, incident: None, update: false });
    }

    fn active_template(&self) -> Option<&Template> {
        let name = self.cfg.active_template.as_ref()?;
        self.cfg.templates.iter().find(|t| &t.name == name)
    }

    fn is_modified(&self) -> bool {
        self.active_template().map(|t| t.view != self.cfg.view).unwrap_or(false)
    }

    fn apply_template(&mut self, idx: usize) {
        if let Some(t) = self.cfg.templates.get(idx) {
            self.cfg.view = t.view.clone();
            self.cfg.active_template = Some(t.name.clone());
            self.mark_dirty();
        }
    }

    // ------------------------------------------------------------ rows ----

    fn build_rows<'a>(&self, snap: &'a Snapshot) -> Vec<Row<'a>> {
        let view = &self.cfg.view;
        let q = self.search.trim().to_lowercase();
        let searching = !q.is_empty();
        let mut rows = Vec::new();

        if !self.cfg.favorites.is_empty() && !searching {
            let favs: Vec<(&Hardware, &Sensor)> = self.cfg.favorites.iter().filter_map(|id| snap.find(id)).collect();
            if !favs.is_empty() {
                let open = view.open.get(FAV_KEY).copied().unwrap_or(true);
                rows.push(Row::FavHeader { open, count: favs.len() });
                if open {
                    for (hw, s) in favs {
                        rows.push(Row::Fav { hw, s });
                    }
                }
            }
        }

        let mut hws: Vec<(usize, &Hardware)> = snap.hardware.iter().enumerate().collect();
        hws.sort_by_key(|(i, h)| view.hw_rank(&h.id, *i));
        for (_, hw) in hws {
            if !view.hw_kinds.contains(&hw.kind) || view.hidden_hw.contains(&hw.id) {
                continue;
            }
            let hw_match = searching && hw.name.to_lowercase().contains(&q);
            let mut hw_rows = Vec::new();
            let mut groups: Vec<&SensorGroup> = hw.groups.iter().collect();
            groups.sort_by_key(|g| view.kind_rank(g.kind));
            for g in groups {
                if !view.kinds.contains(&g.kind) {
                    continue;
                }
                let g_match = hw_match || (searching && g.kind.label().to_lowercase().contains(&q));
                let mut srows = Vec::new();
                let mut count = 0;
                for s in &g.sensors {
                    if view.hidden_sensors.contains(&s.id) {
                        continue;
                    }
                    let s_match = !searching || g_match || s.name.to_lowercase().contains(&q);
                    let kids: Vec<&Sensor> = s
                        .children
                        .iter()
                        .filter(|c| !view.hidden_sensors.contains(&c.id))
                        .filter(|c| !searching || s_match || c.name.to_lowercase().contains(&q))
                        .collect();
                    if !s_match && kids.is_empty() {
                        continue;
                    }
                    count += 1;
                    let open = if searching && !s_match { true } else { view.is_sensor_open(&s.id) };
                    srows.push(Row::Sensor { s, depth: 2, open: open && !s.children.is_empty() });
                    if open {
                        for c in kids {
                            srows.push(Row::Sensor { s: c, depth: 3, open: false });
                        }
                    }
                }
                if srows.is_empty() {
                    continue;
                }
                let open = searching || view.is_group_open(&hw.id, g.kind);
                hw_rows.push(Row::Group { hw, g, open, count });
                if open {
                    hw_rows.extend(srows);
                }
            }
            if hw_rows.is_empty() {
                continue;
            }
            let open = searching || view.is_hw_open(&hw.id);
            rows.push(Row::Hw { hw, open });
            if open {
                rows.extend(hw_rows);
            }
        }
        rows
    }

    /// The devices worth a glance, one card each: hottest temperature on a colored tile (or
    /// the load where a device has no temperature), the device summary beside it, a graph
    /// below. Click a card for the big graph of its main value.
    fn overview(&mut self, ui: &mut Ui) {
        let snap = self.snap.clone();
        let v = &self.cfg.view;
        let shown = |h: &&Hardware| !v.hidden_hw.contains(&h.id);
        let mut picks: Vec<&Hardware> = Vec::new();
        for kind in [HardwareKind::Cpu, HardwareKind::Gpu, HardwareKind::Memory, HardwareKind::Storage, HardwareKind::Battery] {
            let of_kind: Vec<&Hardware> = snap.hardware.iter().filter(|h| h.kind == kind).filter(shown).collect();
            match kind {
                // The system drive is enough at a glance; the rest are in the table.
                HardwareKind::Storage => picks.extend(of_kind.into_iter().take(1)),
                _ => picks.extend(of_kind),
            }
        }
        if picks.is_empty() {
            return;
        }
        let gap = 8.0;
        let n = picks.len() as f32;
        // Floor (and a pixel of slack) so rounding never pushes the last card to a new row.
        let w = (((ui.available_width() - gap * (n - 1.0)) / n).floor() - 1.0).clamp(150.0, 260.0);
        let h = 88.0;
        let mut select = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for hw in &picks {
                if let Some(id) = self.overview_card(ui, hw, vec2(w, h)) {
                    select = Some(id);
                }
            }
        });
        if let Some(id) = select {
            self.selected = if self.selected.as_deref() == Some(id.as_str()) { None } else { Some(id) };
        }
    }

    fn overview_card(&self, ui: &mut Ui, hw: &Hardware, size: egui::Vec2) -> Option<String> {
        let f = self.cfg.fahrenheit;
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        let p = ui.painter_at(rect);
        let accent = hw_color(hw.kind);
        p.rect_filled(rect, 10.0, if resp.hovered() { HOVER } else { SURFACE });
        p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(3.0, rect.height() - 24.0)), 2.0, accent);

        // The hottest temperature goes on a tile; the load (or the battery's charge) on a ring.
        let temps = hw.groups.iter().filter(|g| g.kind == SensorKind::Temperature).flat_map(|g| &g.sensors);
        let hottest = temps.filter(|s| s.value.is_some()).max_by(|a, b| a.value.partial_cmp(&b.value).unwrap_or(std::cmp::Ordering::Equal));
        let load = hw.groups.iter().filter(|g| g.kind == SensorKind::Utilization).flat_map(|g| &g.sensors).find(|s| s.unit == Unit::Percent && s.value.is_some());
        let charge = hw.groups.iter().flat_map(|g| &g.sensors).find(|s| s.id.ends_with("/charge") && s.value.is_some());
        let level = charge.or(if hw.kind == HardwareKind::Storage { None } else { load });
        let tile = hottest.map(|s| {
            let v = s.value.unwrap_or(0.0);
            let bg = if self.cfg.color_values { theme::temp_scale(v, self.cfg.warn_temp, self.cfg.hot_temp) } else { TILE_NEUTRAL };
            (bg, format!("{:.0}°", s.unit.display_value(v, f)))
        });
        let ring_of = level.map(|s| {
            let v = s.value.unwrap_or(0.0);
            let color = if !self.cfg.color_values {
                TILE_NEUTRAL
            } else if charge.is_some() {
                charge_color(v)
            } else {
                theme::load_scale(v)
            };
            (v, color, format!("{:.0}%", v))
        });

        // Title: what it is, then which one.
        let short = match hw.kind {
            HardwareKind::Cpu => "CPU",
            HardwareKind::Gpu => "GPU",
            HardwareKind::Memory => "RAM",
            HardwareKind::Storage => t("Drive"),
            HardwareKind::Battery => t("Battery"),
            _ => "",
        };
        let x0 = rect.left() + 14.0;
        p.text(pos2(x0, rect.top() + 10.0), Align2::LEFT_TOP, hw_icon(hw.kind), font(14.0), accent);
        let title = p.text(pos2(x0 + 20.0, rect.top() + 10.0), Align2::LEFT_TOP, short, font_sb(13.0), TEXT);
        let truncated = |ui: &Ui, text: String, size: f32, color: Color32, width: f32| {
            ui.fonts_mut(|fo| {
                let mut job = egui::text::LayoutJob::simple_singleline(text, font(size), color);
                job.wrap = egui::text::TextWrapping::truncate_at_width(width);
                fo.layout_job(job)
            })
        };
        let name_left = title.right() + 8.0;
        if rect.right() - 10.0 - name_left > 30.0 {
            p.galley(pos2(name_left, rect.top() + 12.0), truncated(ui, hw.name.clone(), 10.5, TEXT_DIM, rect.right() - 10.0 - name_left), TEXT_DIM);
        }

        // Left: the temperature tile, or the ring where the device has no temperature.
        // Right: the ring, when the tile took the left.
        // Ring and tile sit below the name row with room to spare (they nearly touched it).
        let mid_y = rect.top() + 53.0;
        let (r, w) = (17.0, 4.5);
        let mut left_end = x0;
        let mut ring_right = None;
        match (&tile, &ring_of) {
            (Some((bg, text)), ring) => {
                let t = Rect::from_min_size(pos2(x0, mid_y - 17.0), vec2(46.0, 34.0));
                p.rect_filled(t, 7.0, *bg);
                p.text(t.center(), Align2::CENTER_CENTER, text, font_sb(17.0), theme::ink_on(*bg));
                left_end = t.right();
                if let Some((v, color, label)) = ring {
                    let c = pos2(rect.right() - 14.0 - r - w / 2.0, mid_y);
                    load_ring(&p, c, r, w, *v as f32 / 100.0, *color, label);
                    ring_right = Some(c.x - r - w / 2.0);
                }
            }
            (None, Some((v, color, label))) => {
                let c = pos2(x0 + r + w / 2.0, mid_y);
                load_ring(&p, c, r, w, *v as f32 / 100.0, *color, label);
                left_end = c.x + r + w / 2.0;
            }
            (None, None) => {}
        }

        // The sensor picked under the big graph (else the temperature, or the load): graphed
        // along the bottom, and its value written beside the tile when the tile and ring don't
        // already show it.
        let chosen = self.cfg.card_graph.get(&hw.id).and_then(|id| {
            hw.groups.iter().flat_map(|g| &g.sensors).flat_map(|x| std::iter::once(x).chain(x.children.iter())).find(|x| &x.id == id)
        });
        let graphed = chosen.or(hottest).or(level);
        let same = |a: Option<&Sensor>, b: &Sensor| a.is_some_and(|a| a.id == b.id);
        let graph_color = graphed.map(|s| {
            let v = s.value.unwrap_or(0.0);
            if same(hottest, s) {
                tile.as_ref().map(|t| t.0).unwrap_or(TEXT_DIM)
            } else if same(level, s) {
                ring_of.as_ref().map(|r| r.1).unwrap_or(TEXT_DIM)
            } else if s.kind == SensorKind::Temperature {
                if self.cfg.color_values { theme::temp_scale(v, self.cfg.warn_temp, self.cfg.hot_temp) } else { TILE_NEUTRAL }
            } else if s.kind == SensorKind::Utilization && s.unit == Unit::Percent {
                if self.cfg.color_values { theme::load_scale(v) } else { TILE_NEUTRAL }
            } else {
                kind_color(s.kind)
            }
        });
        let picked = chosen.filter(|s| !same(hottest, s) && !same(level, s)).and_then(|s| {
            let v = s.value?;
            let color = graph_color.filter(|c| *c != TILE_NEUTRAL).unwrap_or(TEXT);
            Some((s.unit.format_short(v, f), format!("{}  {}", kind_icon(s.kind), s.unit.format_short(v, f)), color))
        });

        // The rest of the device summary beside them (what the tile and ring show left out).
        let shown: Vec<String> = [tile.as_ref().map(|t| t.1.clone()), ring_of.as_ref().map(|r| r.2.clone())].into_iter().flatten().collect();
        let digits = |s: &str| s.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
        let mut parts: Vec<String> = self
            .summary(hw)
            .split("  ·  ")
            .map(str::to_string)
            .filter(|s| !s.is_empty() && !shown.iter().any(|x| digits(x) == digits(s)) && picked.as_ref().is_none_or(|p| p.0 != *s))
            .collect();
        let find = |key: &str| hw.groups.iter().flat_map(|g| &g.sensors).find(|s| s.id.ends_with(key)).and_then(|s| s.value);
        let hm = |min: f64| format!("{}:{:02}", (min / 60.0) as u64, (min % 60.0) as u64);
        match hw.kind {
            HardwareKind::Memory => parts.extend(find("/Data/used").map(|v| tr!("{} GB used", format!("{:.1}", v)))),
            HardwareKind::Battery => {
                parts.extend(find("/remaining").map(|m| tr!("{} left", hm(m))));
                parts.extend(find("/tofull").map(|m| tr!("Full in {}", hm(m))));
            }
            _ => {}
        }
        let text_x = left_end + 10.0;
        let text_w = ring_right.map(|x| x - 8.0).unwrap_or(rect.right() - 12.0) - text_x;
        // Narrow between a tile and a ring: one item per line. The picked value comes first, on
        // its own line, in its graph's color.
        let per_line = if ring_right.is_some() { 1 } else { 2 };
        let mut lines: Vec<(String, Color32)> = picked.iter().map(|p| (p.1.clone(), p.2)).collect();
        for c in parts.chunks(per_line) {
            if lines.len() == 2 {
                break;
            }
            lines.push((c.join("  ·  "), if lines.is_empty() { TEXT } else { TEXT_DIM }));
        }
        for (i, (line, color)) in lines.into_iter().enumerate() {
            if text_w > 20.0 {
                p.galley(pos2(text_x, mid_y - 15.0 + i as f32 * 16.0), truncated(ui, line, 12.0, color, text_w), color);
            }
        }

        if let (Some(s), Some(color)) = (graphed, graph_color) {
            if s.stats.history.len() > 1 {
                let g = Rect::from_min_max(pos2(x0, rect.bottom() - 14.0), pos2(rect.right() - 12.0, rect.bottom() - 5.0));
                sparkline(&p, g, &s.stats.history, color, s.unit, f);
            }
        }
        let graph_line = graphed.map(|s| format!("\n{}", tr!("Graph: {}", s.name))).unwrap_or_default();
        let resp = resp.on_hover_text(format!("{}{}\n{}", hw.name, graph_line, t("Click for the graph")));
        if resp.clicked() {
            return graphed.map(|s| s.id.clone());
        }
        None
    }

    fn summary(&self, hw: &Hardware) -> String {
        let f = self.cfg.fahrenheit;
        let mut parts = Vec::new();
        let first = |k: SensorKind| hw.groups.iter().find(|g| g.kind == k).and_then(|g| g.sensors.iter().find(|s| s.value.is_some()));
        if let Some(g) = hw.groups.iter().find(|g| g.kind == SensorKind::Temperature) {
            if let Some(max) = g.sensors.iter().filter_map(|s| s.value).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b)))) {
                parts.push(Unit::Celsius.format_short(max, f));
            }
        }
        match hw.kind {
            HardwareKind::Battery => {
                if let Some(s) = hw.groups.iter().flat_map(|g| &g.sensors).find(|s| s.id.ends_with("/charge")) {
                    parts.push(s.unit.format_short(s.value.unwrap_or(0.0), f));
                }
            }
            HardwareKind::Network => {
                for s in hw.groups.iter().filter(|g| g.kind == SensorKind::Throughput).flat_map(|g| &g.sensors) {
                    let arrow = if s.id.ends_with("/down") { "↓" } else { "↑" };
                    parts.push(format!("{} {:.1}", arrow, s.value.unwrap_or(0.0)));
                }
                if !parts.is_empty() {
                    let last = parts.len() - 1;
                    parts[last].push_str(" Mbps");
                }
            }
            HardwareKind::Storage => {
                if let Some(s) = hw.groups.iter().flat_map(|g| &g.sensors).find(|s| s.id.ends_with("/health")) {
                    parts.push(tr!("Health {}%", format!("{:.0}", s.value.unwrap_or(0.0))));
                }
            }
            _ => {
                if let Some(s) = first(SensorKind::Utilization) {
                    parts.push(s.unit.format_short(s.value.unwrap_or(0.0), f));
                }
                if let Some(s) = first(SensorKind::Clock) {
                    if hw.kind == HardwareKind::Cpu {
                        parts.push(s.unit.format_short(s.value.unwrap_or(0.0), f));
                    }
                }
                if let Some(s) = first(SensorKind::Power) {
                    parts.push(s.unit.format_short(s.value.unwrap_or(0.0), f));
                }
                if let Some(s) = first(SensorKind::Fan) {
                    parts.push(s.unit.format_short(s.value.unwrap_or(0.0), f));
                }
            }
        }
        parts.join("  ·  ")
    }

    fn fmt(&self, s: &Sensor, v: Option<f64>) -> String {
        match v {
            Some(v) => s.unit.format(v, self.cfg.fahrenheit),
            None => "—".to_string(),
        }
    }

    fn color_for(&self, s: &Sensor, v: f64) -> Color32 {
        if !self.cfg.color_values {
            return TEXT;
        }
        if s.kind == SensorKind::Performance && s.id.ends_with("/idle") {
            return TEXT_DIM;
        }
        // Only percentages get load colouring (memory amounts live in Utilization too).
        if s.kind == SensorKind::Utilization && s.unit != Unit::Percent {
            return TEXT;
        }
        value_color(s.kind, v, self.cfg.warn_temp, self.cfg.hot_temp)
    }

    // ------------------------------------------------------- actions ----

    fn apply(&mut self, a: Action, ctx: &egui::Context) {
        let v = &mut self.cfg.view;
        match a {
            Action::ToggleOpen(key, open) => {
                v.open.insert(key, open);
            }
            Action::ToggleKindEverywhere(k, open) => {
                v.set_kind_open(k, open);
                v.kinds.insert(k);
            }
            Action::SoloKind(k) => {
                v.kinds = [k].into_iter().collect();
                v.set_kind_open(k, true);
            }
            Action::HideKind(k) => {
                v.kinds.remove(&k);
            }
            Action::HideHw(id) => {
                v.hidden_hw.insert(id);
            }
            Action::SoloHw(id) => {
                for hw in &self.snap.hardware {
                    if hw.id != id {
                        v.hidden_hw.insert(hw.id.clone());
                    }
                }
                v.hidden_hw.remove(&id);
                v.open.insert(id, true);
            }
            Action::SetHwGroupsOpen(id, open) => {
                v.open.insert(id.clone(), true);
                if let Some(hw) = self.snap.hardware.iter().find(|h| h.id == id) {
                    for g in &hw.groups {
                        v.open.insert(hw.group_key(g.kind), open);
                    }
                }
            }
            Action::HideSensor(id) => {
                v.hidden_sensors.insert(id);
            }
            Action::ToggleFavorite(id) => {
                if let Some(i) = self.cfg.favorites.iter().position(|f| *f == id) {
                    self.cfg.favorites.remove(i);
                } else {
                    self.cfg.favorites.push(id);
                }
            }
            Action::Select(id) => {
                self.selected = if self.selected.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                return;
            }
            Action::CopyText(text) => {
                ctx.copy_text(text);
                self.toast(t("Copied to clipboard"), None, false);
                return;
            }
            Action::MoveHw(id, d) => {
                let snap = self.snap.clone();
                let mut order = sorted_hw_ids(v, &snap);
                let visible: Vec<String> = order
                    .iter()
                    .filter(|x| snap.hardware.iter().any(|h| &h.id == *x && v.hw_kinds.contains(&h.kind) && !v.hidden_hw.contains(&h.id)))
                    .cloned()
                    .collect();
                if let Some(i) = visible.iter().position(|x| *x == id) {
                    let j = i as isize + d;
                    if j >= 0 && (j as usize) < visible.len() {
                        let other = &visible[j as usize];
                        let a = order.iter().position(|x| *x == id);
                        let b = order.iter().position(|x| x == other);
                        if let (Some(a), Some(b)) = (a, b) {
                            order.swap(a, b);
                            v.hw_order = order;
                        }
                    }
                }
            }
            Action::ResetOrder => {
                v.hw_order.clear();
                v.kind_order.clear();
            }
            Action::ToggleTray(id) => {
                if let Some(i) = self.cfg.tray.iter().position(|x| *x == id) {
                    self.cfg.tray.remove(i);
                } else {
                    self.cfg.tray.push(id);
                    if cfg!(windows) {
                        self.toast(t("Added to the tray. If you can't see it, open the ^ arrow next to the clock and drag it onto the taskbar."), None, false);
                    }
                }
            }
        }
        self.mark_dirty();
    }

    // ---------------------------------------------------------- tray ----

    /// Values for the tray / menu bar, in the order they were added.
    fn tray_entries(&self, snap: &Snapshot) -> Vec<crate::tray::Entry> {
        let f = self.cfg.fahrenheit;
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        self.cfg
            .tray
            .iter()
            .map(|id| match snap.find(id) {
                Some((hw, s)) if s.value.is_some() => {
                    let v = s.value.unwrap_or(0.0);
                    let d = s.unit.display_value(v, f);
                    let value = if s.unit == Unit::Watt && d < 9.95 { format!("{:.1}", d) } else { format!("{:.0}", d) };
                    let (bg, fg) = self.tray_colors(s, v);
                    crate::tray::Entry {
                        id: id.clone(),
                        value,
                        tooltip: format!("{}  ·  {}: {}", hw.name, s.name, self.fmt(s, Some(v))),
                        name: s.name.clone(),
                        bg: rgb(bg),
                        fg: rgb(fg),
                    }
                }
                found => {
                    let name = found.map(|(_, s)| s.name.clone()).unwrap_or_else(|| id.rsplit('/').next().unwrap_or(id).to_string());
                    let (bg, fg) = if self.cfg.tray_fill { (TILE_MISSING, theme::ink_on(TILE_MISSING)) } else { (TILE_DARK, TEXT_DIM) };
                    crate::tray::Entry { id: id.clone(), value: "–".into(), tooltip: name.clone(), name, bg: rgb(bg), fg: rgb(fg) }
                }
            })
            .collect()
    }

    /// Tile and digit color. Filled: the tile takes the temperature (or load) color, as on
    /// the scale set by "Warm from" / "Hot from". Not filled: the value's color on a dark tile.
    fn tray_colors(&self, s: &Sensor, v: f64) -> (Color32, Color32) {
        if !self.cfg.tray_fill {
            return (TILE_DARK, self.color_for(s, v));
        }
        let bg = if !self.cfg.color_values {
            TILE_NEUTRAL
        } else {
            match s.unit {
                Unit::Celsius => theme::temp_scale(v, self.cfg.warn_temp, self.cfg.hot_temp),
                // A battery at 100 % is good news, not a hot tile: charge has its own scale, and
                // only loads take the load colors (a drive's health or a fan level stays plain).
                Unit::Percent if s.id.ends_with("/charge") => charge_color(v),
                Unit::Percent if s.kind == SensorKind::Utilization => theme::load_scale(v),
                _ => TILE_NEUTRAL,
            }
        };
        (bg, theme::ink_on(bg))
    }

    /// Bring the window up: out of the tray, restored and in front.
    fn show_window(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        self.in_tray = false;
        self.start_pending = false;
        self.tray_shown_at = Some(Instant::now());
    }

    fn tray_poll(&mut self, ctx: &egui::Context) {
        // "Keep running in the tray": closing or minimizing the window hides it while an icon
        // is there to bring it back (Quit in the tray menu still quits).
        // Minimized start. eframe shows the window after its first frame, so this acts from the
        // second one: hide it in the tray, or minimize it when the tray is off (or its icon has
        // not come up in 15 s, so the window is never out of reach).
        if self.start_pending && self.frames >= 1 {
            if self.cfg.tray_keep && (self.tray.active() || self.started.elapsed() < Duration::from_secs(15)) {
                if !self.in_tray {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    self.in_tray = true;
                }
                if self.tray.active() {
                    self.start_pending = false;
                }
            } else {
                if self.in_tray {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    self.in_tray = false;
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                self.start_pending = false;
            }
        }
        // DMonitor was started again: bring this window up instead (also from the tray).
        if crate::instance::take_show_request() {
            self.show_window(ctx);
        }
        let keep = self.cfg.tray_keep && self.tray.active() && !self.quitting;
        let (close, minimized) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized == Some(true)));
        if keep && close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.in_tray = true;
        }
        // A second's grace after "Open" so the restore is not read as a new minimize.
        let settled = self.tray_shown_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
        if keep && minimized && !self.in_tray && settled {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.in_tray = true;
        }
        let snap = self.monitor.snapshot();
        if snap.tick == 0 && !self.cfg.tray.is_empty() {
            return; // nothing sampled yet: wait instead of flashing "–"
        }
        let entries = self.tray_entries(&snap);
        let px = crate::tray::icon_px(ctx.native_pixels_per_point().unwrap_or(1.0));
        for a in self.tray.update(entries, px, self.cfg.tray_keep) {
            match a {
                crate::tray::Action::Show => self.show_window(ctx),
                crate::tray::Action::Remove(id) => {
                    self.cfg.tray.retain(|x| *x != id);
                    self.mark_dirty();
                }
                crate::tray::Action::Quit => self.quit(ctx),
            }
        }
    }

    /// Really exit: with "Keep running in the tray" a plain close only hides the window, which
    /// left an updated or elevated copy waiting for this one to exit.
    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn toggle_logging(&mut self) {
        if self.snap.logging.is_some() || self.log_started.is_some() {
            self.monitor.send(Command::StopLog);
            self.log_started = None;
            self.toast(t("Logging stopped"), None, false);
        } else {
            let name = format!("DMonitor_{}.csv", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
            let path = self.cfg.log_dir().join(name);
            self.monitor.send(Command::StartLog(path.clone()));
            self.log_started = Some(Instant::now());
            self.toast(tr!("Logging to {}", path.display()), Some(path), false);
        }
    }

    fn snapshot_rows(&self, snap: &Snapshot) -> Vec<SnapRow> {
        let rows = self.build_rows(snap);
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        let mut out = Vec::new();
        for r in rows {
            match r {
                Row::FavHeader { .. } => out.push(SnapRow {
                    kind: SnapKind::Hardware { icon: first_char(ph::STAR), color: rgb(WARN) },
                    depth: 0,
                    name: t("Favorites").into(),
                    value: String::new(),
                    min: String::new(),
                    max: String::new(),
                    avg: String::new(),
                    value_color: rgb(TEXT),
                    history: Vec::new(),
                    graph_color: rgb(TEXT),
                    summary: String::new(),
                }),
                Row::Hw { hw, .. } => out.push(SnapRow {
                    kind: SnapKind::Hardware { icon: first_char(hw_icon(hw.kind)), color: rgb(hw_color(hw.kind)) },
                    depth: 0,
                    name: hw.name.clone(),
                    value: String::new(),
                    min: String::new(),
                    max: String::new(),
                    avg: String::new(),
                    value_color: rgb(TEXT),
                    history: Vec::new(),
                    graph_color: rgb(TEXT),
                    summary: if self.cfg.show_summaries { self.summary(hw) } else { String::new() },
                }),
                Row::Group { g, .. } => out.push(SnapRow {
                    kind: SnapKind::Group { icon: first_char(kind_icon(g.kind)), color: rgb(kind_color(g.kind)) },
                    depth: 1,
                    name: g.kind.label().into(),
                    value: String::new(),
                    min: String::new(),
                    max: String::new(),
                    avg: String::new(),
                    value_color: rgb(TEXT),
                    history: Vec::new(),
                    graph_color: rgb(TEXT),
                    summary: String::new(),
                }),
                Row::Sensor { s, depth, .. } => out.push(self.snap_sensor(s, s.name.clone(), depth)),
                Row::Fav { hw, s } => out.push(self.snap_sensor(s, format!("{}  ›  {}", short_hw(&hw.name), s.name), 1)),
            }
        }
        out
    }

    fn snap_sensor(&self, s: &Sensor, name: String, depth: u8) -> SnapRow {
        let rgb = |c: Color32| [c.r(), c.g(), c.b()];
        let disp: Vec<f32> = s.stats.history.iter().map(|v| s.unit.display_value(*v as f64, self.cfg.fahrenheit) as f32).collect();
        SnapRow {
            kind: SnapKind::Sensor,
            depth,
            name,
            value: self.fmt(s, s.value),
            min: self.fmt(s, s.stats.min),
            max: self.fmt(s, s.stats.max),
            avg: self.fmt(s, s.stats.avg),
            value_color: rgb(s.value.map(|v| self.color_for(s, v)).unwrap_or(TEXT_DIM)),
            history: disp,
            graph_color: rgb(kind_color(s.kind)),
            summary: String::new(),
        }
    }

    fn take_snapshot(&mut self) {
        if self.snapping {
            return;
        }
        let snap = self.snap.clone();
        let rows = self.snapshot_rows(&snap);
        if rows.is_empty() {
            self.toast(t("Nothing visible to capture"), None, true);
            return;
        }
        let tname = self.cfg.active_template.as_deref().map(|n| td(n).to_string()).unwrap_or_else(|| t("Custom").into());
        let shown = if self.is_modified() { tr!("{} (modified)", tname) } else { tname.clone() };
        let meta = SnapMeta {
            title: "DMonitor".into(),
            subtitle: [self.computer_label().map(str::to_string), Some(snap.time.format("%Y-%m-%d  %H:%M:%S").to_string()), Some(shown)].into_iter().flatten().collect::<Vec<_>>().join("   ·   "),
            columns: self.cfg.view.columns.clone(),
        };
        let dir = self.cfg.snapshot_dir();
        let clip = self.cfg.snapshot_clipboard;
        let scale = self.cfg.snapshot_scale;
        let tx = self.snap_tx.clone();
        let safe: String = tname.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        let file = dir.join(format!("DMonitor_{}_{}.png", safe, snap.time.format("%Y-%m-%d_%H-%M-%S")));
        self.snapping = true;
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(move || -> Result<PathBuf, String> {
                let img = snapshot::render(&rows, &meta, scale).ok_or(t("render failed"))?;
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                img.save(&file).map_err(|e| e.to_string())?;
                if clip {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_image(arboard::ImageData {
                            width: img.width() as usize,
                            height: img.height() as usize,
                            bytes: std::borrow::Cow::Owned(img.into_raw()),
                        });
                    }
                }
                Ok(file)
            })
            .unwrap_or_else(|_| Err(t("renderer crashed").into()));
            let _ = tx.send(res);
        });
    }

    fn copy_as_text(&mut self, ctx: &egui::Context) {
        let snap = self.snap.clone();
        let rows = self.build_rows(&snap);
        let name = self.computer_label().map(|n| format!("{}  —  ", n)).unwrap_or_default();
        let mut out = format!("DMonitor  —  {}{}\n", name, snap.time.format("%Y-%m-%d %H:%M:%S"));
        let cols: Vec<ColumnId> = self.cfg.view.columns.visible().map(|c| c.id).filter(|c| *c != ColumnId::Graph).collect();
        out.push_str(t("Sensor"));
        for c in &cols {
            out.push('\t');
            out.push_str(c.title());
        }
        out.push('\n');
        let vals = |s: &Sensor| -> String {
            cols.iter()
                .map(|c| match c {
                    ColumnId::Value => self.fmt(s, s.value),
                    ColumnId::Min => self.fmt(s, s.stats.min),
                    ColumnId::Max => self.fmt(s, s.stats.max),
                    _ => self.fmt(s, s.stats.avg),
                })
                .collect::<Vec<_>>()
                .join("\t")
        };
        for r in rows {
            match r {
                Row::FavHeader { .. } => out.push_str(&format!("★ {}\n", t("Favorites"))),
                Row::Fav { hw, s } => out.push_str(&format!("  {} › {}\t{}\n", short_hw(&hw.name), s.name, vals(s))),
                Row::Hw { hw, .. } => out.push_str(&format!("\n{}\n", hw.name)),
                Row::Group { g, .. } => out.push_str(&format!("  {}\n", g.kind.label())),
                Row::Sensor { s, depth, .. } => out.push_str(&format!("{}{}\t{}\n", "  ".repeat(depth as usize), s.name, vals(s))),
            }
        }
        ctx.copy_text(out);
        self.toast(t("Visible sensors copied as text"), None, false);
    }

    // ----------------------------------------------------- shortcuts ----

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        let (f5, snap, copy, find, esc, reset, expand, collapse, tpl) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let mut tpl = None;
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            for (n, k) in keys.iter().enumerate() {
                if cmd && i.key_pressed(*k) {
                    tpl = Some(n);
                }
            }
            (
                i.key_pressed(Key::F5),
                i.key_pressed(Key::F12) || (cmd && i.key_pressed(Key::S)),
                cmd && i.modifiers.shift && i.key_pressed(Key::C),
                cmd && i.key_pressed(Key::F),
                i.key_pressed(Key::Escape),
                cmd && i.key_pressed(Key::R),
                cmd && !i.modifiers.shift && i.key_pressed(Key::E),
                cmd && i.modifiers.shift && i.key_pressed(Key::E),
                tpl,
            )
        });
        if f5 {
            self.toggle_logging();
        }
        if snap {
            self.take_snapshot();
        }
        if copy {
            self.copy_as_text(ctx);
        }
        if find {
            self.focus_search = true;
        }
        if esc {
            if !self.search.is_empty() {
                self.search.clear();
            } else {
                self.selected = None;
            }
        }
        if reset {
            self.monitor.send(Command::ResetStats);
            self.toast(t("Min / Max / Avg reset"), None, false);
        }
        if expand {
            self.cfg.view.set_all_open(true);
            self.mark_dirty();
        }
        if collapse {
            self.cfg.view.set_all_open(false);
            self.mark_dirty();
        }
        if let Some(n) = tpl {
            self.apply_template(n);
        }
    }

    // --------------------------------------------------------- header ----

    fn header(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(t) = &self.logo {
                ui.add(egui::Image::new(t).fit_to_exact_size(vec2(30.0, 30.0)));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new("DMonitor").font(font_sb(17.0)).color(TEXT));
                    if let Some(c) = CHANNEL {
                        egui::Frame::NONE.fill(WARN).corner_radius(CornerRadius::same(5)).inner_margin(Margin::symmetric(6, 1)).show(ui, |ui| {
                            ui.label(RichText::new(c.to_uppercase()).font(font_sb(10.5)).color(BG));
                        });
                    }
                });
                if let Some(name) = self.computer_label() {
                    ui.label(RichText::new(name).size(11.5).color(TEXT_FAINT));
                }
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if icon_button(ui, ph::GEAR_SIX, t("Settings"), false).clicked() {
                    self.show_settings = !self.show_settings;
                }
                self.update_button(ui);
                self.crash_button(ui);
                let on_top = self.cfg.always_on_top;
                if icon_button(ui, ph::PUSH_PIN, if on_top { t("Always on top: ON") } else { t("Always on top: OFF") }, on_top).clicked() {
                    self.cfg.always_on_top = !on_top;
                    self.mark_dirty();
                }
                let cols = ui.menu_button(RichText::new(ph::TABLE).size(17.0), |ui| self.columns_menu(ui)).response;
                cols.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Columns")));
                cols.on_hover_text(t("Columns: order, width and visibility"));
                if icon_button(ui, ph::ARROW_COUNTER_CLOCKWISE, t("Reset Min / Max / Avg  (Ctrl+R)"), false).clicked() {
                    self.monitor.send(Command::ResetStats);
                    self.toast(t("Min / Max / Avg reset"), None, false);
                }
                let logging = self.snap.logging.is_some() || self.log_started.is_some();
                let rec = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{}  {}", ph::RECORD, if logging { "REC" } else { t("Log") }))
                                .color(if logging { Color32::WHITE } else { TEXT })
                                .size(13.0),
                        )
                        .fill(if logging { RECORD.linear_multiply(0.85) } else { ui.visuals().widgets.inactive.weak_bg_fill })
                        .min_size(vec2(0.0, 30.0)),
                    )
                    .on_hover_text(t("Log all sensors to CSV  (F5)"));
                if rec.clicked() {
                    self.toggle_logging();
                }
                if icon_button(ui, ph::CLIPBOARD_TEXT, t("Copy visible sensors as text  (Ctrl+Shift+C)"), false).clicked() {
                    self.copy_as_text(&ctx);
                }
                let snap_btn = ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{}  {}", ph::CAMERA, t("Snapshot"))).color(Color32::from_rgb(0x04, 0x1B, 0x22)).font(font_sb(13.0)),
                        )
                        .fill(if self.snapping { ACCENT.linear_multiply(0.6) } else { ACCENT })
                        .stroke(Stroke::NONE)
                        .min_size(vec2(0.0, 30.0)),
                    )
                    .on_hover_text(t("Save the visible sensors as a PNG and copy it to the clipboard  (Ctrl+S / F12)"));
                if snap_btn.clicked() {
                    self.take_snapshot();
                }
                ui.add_space(6.0);
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(format!("{}  {}", ph::MAGNIFYING_GLASS, t("Search sensors…  (Ctrl+F)")))
                        .desired_width(240.0)
                        .margin(Margin::symmetric(10, 6)),
                );
                if self.focus_search {
                    search.request_focus();
                    self.focus_search = false;
                }
            });
        });
    }

    fn templates_bar(&mut self, ui: &mut Ui) {
        let modified = self.is_modified();
        let mut apply: Option<usize> = None;
        let mut delete: Option<usize> = None;
        let mut update: Option<usize> = None;
        let mut startup: Option<Option<String>> = None;
        let mut move_by: Option<(usize, isize)> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.label(RichText::new(t("TEMPLATES")).size(10.5).color(TEXT_FAINT).font(font_sb(10.5)));
            ui.add_space(2.0);
            for (i, tp) in self.cfg.templates.iter().enumerate() {
                let active = self.cfg.active_template.as_deref() == Some(tp.name.as_str());
                let shown = td(&tp.name);
                let label = if active && modified { format!("{}  {}  •", tp.icon, shown) } else { format!("{}  {}", tp.icon, shown) };
                let is_startup = self.cfg.startup_template.as_deref() == Some(tp.name.as_str());
                let resp = pill(ui, &label, active, ACCENT);
                let resp = resp.on_hover_text(format!(
                    "{}{}\n{}{}  ·  {}",
                    shown,
                    if is_startup { t("  (startup)") } else { "" },
                    t("Click to apply"),
                    if i < 9 { format!("  ·  Ctrl+{}", i + 1) } else { String::new() },
                    t("Right-click for options")
                ));
                if resp.clicked() {
                    apply = Some(i);
                }
                resp.context_menu(|ui| {
                    if ui.button(format!("{}  {}", ph::FLOPPY_DISK, t("Update with current view"))).clicked() {
                        update = Some(i);
                        ui.close();
                    }
                    if ui.button(format!("{}  {}", ph::PENCIL_SIMPLE, t("Rename…"))).clicked() {
                        // Start from the name as shown (a built-in one in the current language).
                        self.rename = Some((tp.name.clone(), td(&tp.name).to_string()));
                        ui.close();
                    }
                    let label = if is_startup { format!("{}  {}", ph::CHECK, t("Unset startup template")) } else { format!("{}  {}", ph::ROCKET, t("Open on startup")) };
                    if ui.button(label).clicked() {
                        startup = Some(if is_startup { None } else { Some(tp.name.clone()) });
                        ui.close();
                    }
                    ui.separator();
                    if i > 0 && ui.button(format!("{}  {}", ph::CARET_LEFT, t("Move left"))).clicked() {
                        move_by = Some((i, -1));
                        ui.close();
                    }
                    if i + 1 < self.cfg.templates.len() && ui.button(format!("{}  {}", ph::CARET_RIGHT, t("Move right"))).clicked() {
                        move_by = Some((i, 1));
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(RichText::new(format!("{}  {}", ph::TRASH, t("Delete"))).color(HOT)).clicked() {
                        delete = Some(i);
                        ui.close();
                    }
                });
            }
            if modified {
                if let Some(i) = self.cfg.active_template.as_ref().and_then(|n| self.cfg.templates.iter().position(|t| &t.name == n)) {
                    if small_button(ui, ph::FLOPPY_DISK, t("Save: overwrite the active template with the current view")).clicked() {
                        update = Some(i);
                    }
                    if small_button(ui, ph::ARROW_U_UP_LEFT, t("Revert: discard view changes")).clicked() {
                        apply = Some(i);
                    }
                }
            }
            if small_button(ui, &format!("{} {}", ph::PLUS, t("New")), t("Save the current view as a new template")).clicked() {
                self.save_dialog = Some(SaveDialog { name: String::new(), icon: ph::BOOKMARK_SIMPLE, focus: true });
            }
        });
        if let Some(i) = update {
            self.cfg.templates[i].view = self.cfg.view.clone();
            let name = self.cfg.templates[i].name.clone();
            self.cfg.active_template = Some(name.clone());
            self.toast(tr!("Template \"{}\" updated", td(&name)), None, false);
            self.mark_dirty();
        }
        if let Some(i) = apply {
            self.apply_template(i);
        }
        if let Some(s) = startup {
            self.cfg.startup_template = s;
            self.mark_dirty();
        }
        if let Some((i, d)) = move_by {
            let j = (i as isize + d) as usize;
            self.cfg.templates.swap(i, j);
            self.mark_dirty();
        }
        if let Some(i) = delete {
            let t = self.cfg.templates.remove(i);
            if self.cfg.active_template.as_deref() == Some(t.name.as_str()) {
                self.cfg.active_template = None;
            }
            if self.cfg.startup_template.as_deref() == Some(t.name.as_str()) {
                self.cfg.startup_template = None;
            }
            self.toast(tr!("Template \"{}\" deleted", td(&t.name)), None, false);
            self.mark_dirty();
        }
    }

    fn filter_bar(&mut self, ui: &mut Ui) {
        let snap = self.snap.clone();
        let mut counts: Vec<(SensorKind, usize)> = Vec::new();
        for k in SensorKind::ALL {
            let n: usize = snap
                .hardware
                .iter()
                .filter(|h| self.cfg.view.hw_kinds.contains(&h.kind) && !self.cfg.view.hidden_hw.contains(&h.id))
                .flat_map(|h| h.groups.iter())
                .filter(|g| g.kind == k)
                .map(|g| g.sensors.len())
                .sum();
            if n > 0 {
                counts.push((k, n));
            }
        }
        let mut actions = Vec::new();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 6.0);
            ui.label(RichText::new(t("TYPES")).font(font_sb(10.5)).color(TEXT_FAINT));
            ui.add_space(2.0);
            let all_on = counts.iter().all(|(k, _)| self.cfg.view.kinds.contains(k));
            if pill(ui, t("All"), all_on, ACCENT).on_hover_text(t("Show every sensor type")).clicked() {
                self.cfg.view.kinds = SensorKind::ALL.into_iter().collect();
                self.mark_dirty();
            }
            for (k, n) in &counts {
                let on = self.cfg.view.kinds.contains(k);
                let label = format!("{}  {}  {}", kind_icon(*k), k.short(), n);
                let resp = pill(ui, &label, on, kind_color(*k)).on_hover_text(tr!(
                    "{}\nClick: show / hide\nShift or Ctrl + click: show ONLY {} (expanded in every device)\nRight-click: more",
                    k.label(),
                    k.label().to_lowercase()
                ));
                let mods = ui.input(|i| i.modifiers);
                if resp.clicked() {
                    if mods.shift || mods.command {
                        actions.push(Action::SoloKind(*k));
                    } else if on {
                        actions.push(Action::HideKind(*k));
                    } else {
                        actions.push(Action::ToggleKindEverywhere(*k, true));
                    }
                }
                if resp.double_clicked() {
                    actions.push(Action::SoloKind(*k));
                }
                resp.context_menu(|ui| {
                    if ui.button(format!("{}  {}", ph::FUNNEL, tr!("Show only {}", k.label()))).clicked() {
                        actions.push(Action::SoloKind(*k));
                        ui.close();
                    }
                    if ui.button(format!("{}  {}", ph::ARROWS_OUT_SIMPLE, tr!("Expand {} in every device", k.label()))).clicked() {
                        actions.push(Action::ToggleKindEverywhere(*k, true));
                        ui.close();
                    }
                    if ui.button(format!("{}  {}", ph::ARROWS_IN_SIMPLE, tr!("Collapse {} in every device", k.label()))).clicked() {
                        actions.push(Action::ToggleKindEverywhere(*k, false));
                        ui.close();
                    }
                    if on && ui.button(format!("{}  {}", ph::EYE_SLASH, tr!("Hide {}", k.label()))).clicked() {
                        actions.push(Action::HideKind(*k));
                        ui.close();
                    }
                });
            }
            ui.add_space(8.0);
            ui.separator();
            // Devices menu
            let view = &mut self.cfg.view;
            let before = (view.hw_kinds.clone(), view.hidden_hw.clone());
            ui.menu_button(format!("{}  {}", ph::DESKTOP_TOWER, t("Devices")), |ui| {
                ui.label(RichText::new(t("Categories")).size(11.0).color(TEXT_FAINT));
                for hk in HardwareKind::ALL {
                    if !snap.hardware.iter().any(|h| h.kind == hk) {
                        continue;
                    }
                    let mut on = view.hw_kinds.contains(&hk);
                    if ui.checkbox(&mut on, format!("{}  {}", hw_icon(hk), hk.label())).changed() {
                        if on {
                            view.hw_kinds.insert(hk);
                        } else {
                            view.hw_kinds.remove(&hk);
                        }
                    }
                }
                ui.separator();
                ui.label(RichText::new(t("Devices")).size(11.0).color(TEXT_FAINT));
                for hw in &snap.hardware {
                    let mut on = !view.hidden_hw.contains(&hw.id);
                    if ui.checkbox(&mut on, format!("{}  {}", hw_icon(hw.kind), hw.name)).changed() {
                        if on {
                            view.hidden_hw.remove(&hw.id);
                        } else {
                            view.hidden_hw.insert(hw.id.clone());
                        }
                    }
                }
            });
            if before != (view.hw_kinds.clone(), view.hidden_hw.clone()) {
                self.mark_dirty();
            }
            if icon_button(ui, ph::ARROWS_OUT_SIMPLE, t("Expand everything  (Ctrl+E)"), false).clicked() {
                self.cfg.view.set_all_open(true);
                self.mark_dirty();
            }
            if icon_button(ui, ph::ARROWS_IN_SIMPLE, t("Collapse all groups  (Ctrl+Shift+E)"), false).clicked() {
                self.cfg.view.set_all_open(false);
                self.mark_dirty();
            }
            // Overview cards above the table: on by default, one click to hide or show them.
            let cards = self.cfg.show_overview;
            if icon_button(ui, ph::SQUARES_FOUR, if cards { t("Overview cards: ON") } else { t("Overview cards: OFF") }, cards).clicked() {
                self.cfg.show_overview = !cards;
                self.mark_dirty();
            }
            let hidden = self.cfg.view.hidden_sensors.len() + self.cfg.view.hidden_hw.len();
            if hidden > 0 && small_button(ui, &format!("{}  {}", ph::EYE, tr!("{} hidden · show", hidden)), t("Unhide all hidden devices and sensors")).clicked() {
                self.cfg.view.hidden_sensors.clear();
                self.cfg.view.hidden_hw.clear();
                self.mark_dirty();
            }
        });
        let ctx = ui.ctx().clone();
        for a in actions {
            self.apply(a, &ctx);
        }
    }

    // ----------------------------------------------------------- tree ----

    fn tree(&mut self, ui: &mut Ui) {
        let snap = self.snap.clone();
        let ctx = ui.ctx().clone();
        let compact = self.cfg.compact;
        let (h_hw, h_group, h_sensor) = if compact { (28.0, 22.0, 20.0) } else { (32.0, 25.0, 23.0) };
        // While searching every device and group is shown open: a click would only collapse
        // it silently for later (and mark the template modified), so it does nothing.
        let searching = !self.search.trim().is_empty();

        if snap.tick == 0 {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(format!("{}  {}", ph::SPINNER, t("Reading sensors…"))).size(16.0).color(TEXT_DIM));
            });
            return;
        }

        // Content widths measured while painting the previous frame (used by auto-fit).
        {
            let cur = std::mem::take(&mut *self.fit_cur.borrow_mut());
            if cur.name > 0.0 {
                self.fit_last = cur;
            }
        }

        let rows = self.build_rows(&snap);
        let avail = ui.available_width();
        let lay = TableLayout::new(&self.cfg.view.columns, avail - 2.0);
        let (hrect, _) = ui.allocate_exact_size(vec2(avail, 26.0), Sense::hover());

        if rows.is_empty() {
            self.table_header(ui, hrect, &lay, 0.0);
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("{}  {}", ph::FUNNEL, t("No sensors match the current view"))).size(15.0).color(TEXT_DIM));
                ui.add_space(6.0);
                if ui.button(t("Reset view")).clicked() {
                    self.cfg.view = ViewState::default();
                    self.search.clear();
                    self.mark_dirty();
                }
            });
            return;
        }

        let mut actions: Vec<Action> = Vec::new();
        let shift = ui.input(|i| i.modifiers.shift);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut new_drag: Option<RowDrag> = None;
        let mut targets = DropTargets::default();
        let mut drop: Option<DropAt> = None;
        let dragging = self.row_drag.as_ref().map(|d| d.item.clone());

        let out = egui::ScrollArea::both().id_salt("sensor-table").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let w = lay.total;
            let mut zebra = false;
            let mut block: Option<String> = None;
            for row in &rows {
                match row {
                    Row::FavHeader { open, count } => {
                        ui.add_space(4.0);
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, h_hw), Sense::click());
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            let fill = if resp.hovered() { HOVER } else { HW_ROW };
                            p.rect_filled(rect, CornerRadius::same(7), fill);
                            p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), CornerRadius::same(2), WARN);
                            caret(p, rect.left() + 12.0, rect.center().y, *open);
                            p.text(pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, ph::STAR, font(16.0), WARN);
                            p.text(pos2(rect.left() + 52.0, rect.center().y), Align2::LEFT_CENTER, t("Favorites"), font_sb(14.0), TEXT);
                            p.text(
                                pos2(rect.right() - 12.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                tr!("{} pinned  ·  drag to reorder", count),
                                font(12.0),
                                TEXT_FAINT,
                            );
                        }
                        if resp.clicked() {
                            actions.push(Action::ToggleOpen(FAV_KEY.into(), !open));
                        }
                        zebra = false;
                        block = Some(FAV_KEY.to_string());
                    }
                    Row::Hw { hw, open } => {
                        ui.add_space(4.0);
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, h_hw), Sense::click_and_drag());
                        targets.hw.push((hw.id.clone(), rect));
                        let is_dragged = dragging == Some(DragItem::Hw(hw.id.clone()));
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            let c = hw_color(hw.kind);
                            p.rect_filled(rect, CornerRadius::same(7), if resp.hovered() || is_dragged { HOVER } else { HW_ROW });
                            p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), CornerRadius::same(2), c);
                            caret(p, rect.left() + 12.0, rect.center().y, *open);
                            p.text(pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, hw_icon(hw.kind), font(17.0), c);
                            let mut name_right = rect.right() - 12.0;
                            if self.cfg.show_summaries {
                                let s = self.summary(hw);
                                let g = p.layout_no_wrap(s, font(12.5), TEXT_DIM);
                                let gx = rect.right() - 12.0 - g.size().x;
                                name_right = gx - 16.0;
                                p.galley(pos2(gx, rect.center().y - g.size().y / 2.0), g, TEXT_DIM);
                            }
                            let name_rect =
                                Rect::from_min_max(pos2(rect.left() + 54.0, rect.top()), pos2(name_right.max(rect.left() + 120.0), rect.bottom()));
                            let galley = p.layout_no_wrap(hw.name.clone(), font_sb(14.0), TEXT);
                            p.with_clip_rect(name_rect).galley(pos2(name_rect.left(), rect.center().y - galley.size().y / 2.0), galley, TEXT);
                            if is_dragged {
                                p.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.0, ACCENT.linear_multiply(0.6)), StrokeKind::Inside);
                            }
                        }
                        if resp.drag_started() {
                            new_drag = Some(RowDrag {
                                item: DragItem::Hw(hw.id.clone()),
                                label: hw.name.clone(),
                                icon: hw_icon(hw.kind),
                                color: hw_color(hw.kind),
                            });
                        }
                        let resp = if self.row_drag.is_none() {
                            match &hw.tooltip {
                                Some(tip) => resp.on_hover_text(format!("{}\n{}\n{}", hw.name, tip, t("Drag to move the device"))),
                                None => resp.on_hover_text(t("Drag to move the device")),
                            }
                        } else {
                            resp
                        };
                        if resp.clicked() && !searching {
                            actions.push(Action::ToggleOpen(hw.id.clone(), !open));
                        }
                        resp.context_menu(|ui| {
                            if ui.button(format!("{}  {}", ph::ARROWS_OUT_SIMPLE, t("Expand all groups"))).clicked() {
                                actions.push(Action::SetHwGroupsOpen(hw.id.clone(), true));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::ARROWS_IN_SIMPLE, t("Collapse all groups"))).clicked() {
                                actions.push(Action::SetHwGroupsOpen(hw.id.clone(), false));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{}  {}", ph::ARROW_UP, t("Move up"))).clicked() {
                                actions.push(Action::MoveHw(hw.id.clone(), -1));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::ARROW_DOWN, t("Move down"))).clicked() {
                                actions.push(Action::MoveHw(hw.id.clone(), 1));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t("Reset device & type order"))).clicked() {
                                actions.push(Action::ResetOrder);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{}  {}", ph::FUNNEL, t("Show only this device"))).clicked() {
                                actions.push(Action::SoloHw(hw.id.clone()));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::EYE_SLASH, t("Hide device"))).clicked() {
                                actions.push(Action::HideHw(hw.id.clone()));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::COPY, t("Copy name"))).clicked() {
                                actions.push(Action::CopyText(hw.name.clone()));
                                ui.close();
                            }
                        });
                        ui.add_space(2.0);
                        zebra = false;
                        block = Some(hw.id.clone());
                    }
                    Row::Group { hw, g, open, count } => {
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, h_group), Sense::click_and_drag());
                        targets.groups.push((hw.id.clone(), g.kind, rect));
                        let is_dragged = dragging == Some(DragItem::Group(hw.id.clone(), g.kind));
                        if ui.is_rect_visible(rect) {
                            let p = ui.painter();
                            if resp.hovered() || is_dragged {
                                p.rect_filled(rect, CornerRadius::same(5), HOVER);
                            }
                            let x = rect.left() + 26.0;
                            caret(p, x, rect.center().y, *open);
                            let c = kind_color(g.kind);
                            p.text(pos2(x + 16.0, rect.center().y), Align2::LEFT_CENTER, kind_icon(g.kind), font(14.5), c);
                            let r = p.text(pos2(x + 36.0, rect.center().y), Align2::LEFT_CENTER, g.kind.label(), font_sb(12.5), TEXT_DIM);
                            p.text(pos2(r.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, format!("{}", count), font(11.0), TEXT_FAINT);
                        }
                        if resp.drag_started() {
                            new_drag = Some(RowDrag {
                                item: DragItem::Group(hw.id.clone(), g.kind),
                                label: tr!("{}  (all devices)", g.kind.label()),
                                icon: kind_icon(g.kind),
                                color: kind_color(g.kind),
                            });
                        }
                        let resp = if self.row_drag.is_none() {
                            resp.on_hover_text(if *open {
                                tr!("Click: expand / collapse\nShift + click: collapse {} in every device\nDrag: change the order of sensor types", g.kind.label())
                            } else {
                                tr!("Click: expand / collapse\nShift + click: expand {} in every device\nDrag: change the order of sensor types", g.kind.label())
                            })
                        } else {
                            resp
                        };
                        if resp.clicked() && !searching {
                            if shift {
                                actions.push(Action::ToggleKindEverywhere(g.kind, !open));
                            } else {
                                actions.push(Action::ToggleOpen(hw.group_key(g.kind), !open));
                            }
                        }
                        resp.context_menu(|ui| {
                            if ui.button(format!("{}  {}", ph::ARROWS_OUT_SIMPLE, tr!("Expand {} everywhere", g.kind.label()))).clicked() {
                                actions.push(Action::ToggleKindEverywhere(g.kind, true));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::ARROWS_IN_SIMPLE, tr!("Collapse {} everywhere", g.kind.label()))).clicked() {
                                actions.push(Action::ToggleKindEverywhere(g.kind, false));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{}  {}", ph::FUNNEL, tr!("Show only {}", g.kind.label()))).clicked() {
                                actions.push(Action::SoloKind(g.kind));
                                ui.close();
                            }
                            if ui.button(format!("{}  {}", ph::EYE_SLASH, tr!("Hide {}", g.kind.label()))).clicked() {
                                actions.push(Action::HideKind(g.kind));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t("Reset device & type order"))).clicked() {
                                actions.push(Action::ResetOrder);
                                ui.close();
                            }
                        });
                        zebra = false;
                    }
                    Row::Sensor { s, depth, open } => {
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, h_sensor), Sense::click());
                        let selected = self.selected.as_deref() == Some(s.id.as_str());
                        if ui.is_rect_visible(rect) {
                            self.paint_sensor_row(ui, rect, s, &s.name, *depth, *open, zebra, selected, resp.hovered(), &lay);
                        }
                        zebra = !zebra;
                        self.sensor_interactions(resp, s, *open, &mut actions);
                    }
                    Row::Fav { hw, s } => {
                        let (rect, resp) = ui.allocate_exact_size(vec2(w, h_sensor), Sense::click_and_drag());
                        targets.favs.push((s.id.clone(), rect));
                        let selected =
                            self.selected.as_deref() == Some(s.id.as_str()) || dragging == Some(DragItem::Fav(s.id.clone()));
                        if ui.is_rect_visible(rect) {
                            let name = format!("{}  ›  {}", short_hw(&hw.name), s.name);
                            self.paint_sensor_row(ui, rect, s, &name, 1, false, zebra, selected, resp.hovered(), &lay);
                        }
                        if resp.drag_started() {
                            new_drag = Some(RowDrag { item: DragItem::Fav(s.id.clone()), label: s.name.clone(), icon: ph::STAR, color: WARN });
                        }
                        zebra = !zebra;
                        let resp = if self.row_drag.is_none() { resp.on_hover_text(format!("{}\n{}", hw.name, t("Drag to reorder favorites"))) } else { resp };
                        self.sensor_interactions(resp, s, false, &mut actions);
                    }
                }
                if let Some(b) = &block {
                    targets.block_end.insert(b.clone(), ui.min_rect().bottom());
                }
            }
            ui.add_space(16.0);

            // Drop indicator + auto-scroll while dragging a row.
            if let (Some(item), Some(p)) = (dragging.as_ref(), pointer) {
                if let Some((slot, y, x0)) = targets.slot(item, p.y) {
                    let x1 = ui.min_rect().left() + lay.total - 8.0;
                    let painter = ui.painter();
                    painter.hline(x0..=x1, y, Stroke::new(2.0, ACCENT));
                    painter.circle_filled(pos2(x0, y), 3.5, ACCENT);
                    drop = Some(slot);
                }
                let clip = ui.clip_rect();
                if p.y < clip.top() + 30.0 {
                    ui.scroll_with_delta(vec2(0.0, 12.0));
                } else if p.y > clip.bottom() - 30.0 {
                    ui.scroll_with_delta(vec2(0.0, -12.0));
                }
            }
        });

        self.table_header(ui, hrect, &lay, out.state.clamped_offset().x);

        if let Some(d) = new_drag {
            self.row_drag = Some(d);
        }
        if let Some(d) = &self.row_drag {
            ctx.request_repaint();
            if let Some(p) = pointer {
                egui::Area::new(Id::unique("row-drag-ghost"))
                    .fixed_pos(p + vec2(16.0, 8.0))
                    .order(egui::Order::Tooltip)
                    .interactable(false)
                    .show(&ctx, |ui| {
                        Frame::NONE
                            .fill(Color32::from_rgb(0x1E, 0x27, 0x38))
                            .stroke(Stroke::new(1.0, ACCENT.linear_multiply(0.7)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(d.icon).size(15.0).color(d.color));
                                    ui.label(RichText::new(&d.label).font(font_sb(13.0)).color(TEXT));
                                });
                            });
                    });
            }
            let released = ui.input(|i| i.pointer.any_released() || !i.pointer.any_down());
            if released {
                let item = self.row_drag.take().map(|d| d.item);
                if let (Some(item), Some(slot)) = (item, drop) {
                    self.apply_drop(item, slot, &snap);
                }
            }
        }

        for a in actions {
            self.apply(a, &ctx);
        }
    }

    /// Sticky, interactive table header: drag a title to reorder, drag an edge to resize,
    /// double-click an edge to auto-fit, right-click for the column menu.
    fn table_header(&mut self, ui: &mut Ui, hrect: Rect, lay: &TableLayout, scroll_x: f32) {
        let left = hrect.left() - scroll_x;
        let cy = hrect.center().y;
        let hf = font_sb(10.5);
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let base = ui.scope_id().with("table-header");

        // Background catch-all for the context menu.
        let bg = ui.interact(hrect, base.with("bg"), Sense::click());
        bg.context_menu(|ui| self.columns_menu(ui));

        let painter = ui.painter_at(hrect);
        painter.text(pos2(left + 14.0, cy), Align2::LEFT_CENTER, t("SENSOR"), hf.clone(), TEXT_FAINT);

        // Column titles (draggable)
        for (id, x, w) in &lay.cols {
            let cell = Rect::from_min_max(pos2(left + x, hrect.top()), pos2(left + x + w, hrect.bottom()));
            // Keep clear of the resize handles at both edges so a drag is never ambiguous.
            let vis = cell.shrink2(vec2(6.0, 0.0)).intersect(hrect);
            if vis.width() <= 1.0 {
                continue;
            }
            let resp = ui.interact(vis, base.with(("col", *id)), Sense::click_and_drag());
            let active = self.col_drag == Some(*id);
            if (resp.hovered() && self.col_drag.is_none()) || active {
                painter.rect_filled(cell.shrink2(vec2(2.0, 3.0)), CornerRadius::same(5), HOVER);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            let color = if active { ACCENT } else { TEXT_FAINT };
            if *id == ColumnId::Graph {
                painter.text(pos2(cell.left() + 8.0, cy), Align2::LEFT_CENTER, id.header(), hf.clone(), color);
            } else {
                painter.text(pos2(cell.right() - 10.0, cy), Align2::RIGHT_CENTER, id.header(), hf.clone(), color);
            }
            if resp.drag_started() {
                self.col_drag = Some(*id);
            }
            let resp = if self.col_drag.is_none() {
                resp.on_hover_text(t("Drag to move the column  ·  drag its edge to resize  ·  double-click the edge to auto-fit  ·  right-click for options"))
            } else {
                resp
            };
            resp.context_menu(|ui| self.columns_menu(ui));
        }

        // Resize handles: name column edge + every value column edge.
        let mut edges: Vec<(Option<ColumnId>, f32)> = vec![(None, lay.name_w)];
        for (id, x, w) in &lay.cols {
            edges.push((Some(*id), x + w));
        }
        for (id, ex) in edges {
            let x = left + ex;
            let handle = Rect::from_center_size(pos2(x, cy), vec2(11.0, hrect.height()));
            let vis = handle.intersect(hrect);
            if vis.width() <= 1.0 {
                continue;
            }
            let resp = ui.interact(vis, base.with(("edge", id)), Sense::click_and_drag());
            let hot = resp.hovered() || resp.dragged();
            if hot {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
            }
            let yr = if hot { hrect.y_range() } else { egui::Rangef::new(hrect.top() + 7.0, hrect.bottom() - 7.0) };
            painter.vline(x, yr, Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { ACCENT } else { BORDER }));
            if resp.dragged() {
                let dx = resp.drag_delta().x;
                let cols = &mut self.cfg.view.columns;
                match id {
                    None => {
                        cols.name_width = (cols.name_width + dx / lay.scale(None)).clamp(NAME_MIN_W, 1600.0);
                    }
                    Some(cid) => {
                        let cur = cols.list.iter().find(|c| c.id == cid).map(|c| c.width).unwrap_or(100.0);
                        cols.set_width(cid, cur + dx / lay.scale(Some(cid)));
                    }
                }
            }
            if resp.double_clicked() {
                self.auto_fit(id);
            }
            if resp.drag_stopped() || resp.double_clicked() {
                self.cfg.view.columns.round_widths();
                self.mark_dirty();
            }
            if !resp.dragged() {
                let _ = resp.on_hover_text(t("Drag to resize  ·  double-click to fit the content"));
            }
        }

        // Column being moved: insertion marker + ghost title.
        if let Some(dragged) = self.col_drag {
            ui.ctx().request_repaint();
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let mut before: Option<ColumnId> = None;
            if let Some(p) = pointer {
                let mut marker = left + lay.total;
                for (id, x, w) in &lay.cols {
                    if *id == dragged {
                        continue;
                    }
                    if p.x < left + x + w / 2.0 {
                        before = Some(*id);
                        marker = left + x;
                        break;
                    }
                }
                let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, base.with("ghost")));
                top.vline(marker, egui::Rangef::new(hrect.top(), hrect.bottom() + 6.0), Stroke::new(2.5, ACCENT));
                let g = top.layout_no_wrap(dragged.header().to_string(), hf.clone(), TEXT);
                let r = Rect::from_center_size(pos2(p.x, cy), g.size() + vec2(18.0, 10.0));
                top.rect_filled(r, CornerRadius::same(6), Color32::from_rgb(0x1E, 0x27, 0x38));
                top.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0, ACCENT), StrokeKind::Inside);
                top.galley(r.center() - g.size() / 2.0, g, TEXT);
            }
            if ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
                if pointer.is_some() {
                    self.cfg.view.columns.move_before(dragged, before);
                }
                self.col_drag = None;
                self.mark_dirty();
            }
        }

        painter.hline(hrect.left()..=(left + lay.total).min(hrect.right()), hrect.bottom() - 0.5, Stroke::new(1.0, BORDER));
    }

    fn columns_menu(&mut self, ui: &mut Ui) {
        let before = self.cfg.view.columns.clone();
        ui.label(RichText::new(t("Columns  ·  order & visibility")).size(11.5).color(TEXT_DIM));
        let ids: Vec<ColumnId> = self.cfg.view.columns.list.iter().map(|c| c.id).collect();
        let n = ids.len();
        egui::Grid::new("columns-menu-grid").num_columns(3).spacing(vec2(6.0, 4.0)).show(ui, |ui| {
            for (i, id) in ids.into_iter().enumerate() {
                let cols = &mut self.cfg.view.columns;
                if let Some(c) = cols.get_mut(id) {
                    ui.checkbox(&mut c.visible, id.title());
                }
                if ui.add_enabled(i > 0, egui::Button::new(ph::ARROW_LEFT).small()).on_hover_text(t("Move left")).clicked() {
                    cols.shift(id, -1);
                }
                if ui.add_enabled(i + 1 < n, egui::Button::new(ph::ARROW_RIGHT).small()).on_hover_text(t("Move right")).clicked() {
                    cols.shift(id, 1);
                }
                ui.end_row();
            }
        });
        ui.separator();
        ui.checkbox(&mut self.cfg.view.columns.stretch, t("Stretch columns to the window width"))
            .on_hover_text(t("Wide windows: every column grows proportionally, the history graph the most.\nThe widths you set act as minimums."));
        if ui.button(format!("{}  {}", ph::ARROWS_HORIZONTAL, t("Auto-fit all columns"))).clicked() {
            self.auto_fit(None);
            for id in ColumnId::ALL {
                self.auto_fit(Some(id));
            }
            ui.close();
        }
        if ui.button(format!("{}  {}", ph::ARROW_COUNTER_CLOCKWISE, t("Reset column layout"))).clicked() {
            self.cfg.view.columns = crate::config::Columns::default();
            ui.close();
        }
        ui.label(RichText::new(t("Tip: drag column titles to reorder, drag their edges to resize.")).size(11.0).color(TEXT_FAINT));
        if before != self.cfg.view.columns {
            self.mark_dirty();
        }
    }

    /// Fit a column (or the sensor-name column for `None`) to the widest content seen last frame.
    fn auto_fit(&mut self, id: Option<ColumnId>) {
        let cols = &mut self.cfg.view.columns;
        match id {
            None => {
                if self.fit_last.name > 0.0 {
                    cols.name_width = (self.fit_last.name + 18.0).clamp(NAME_MIN_W, 1600.0).round();
                }
            }
            Some(ColumnId::Graph) => cols.set_width(ColumnId::Graph, ColumnId::Graph.default_width()),
            Some(cid) => {
                if let Some(w) = self.fit_last.cols.get(&cid) {
                    cols.set_width(cid, w + 24.0);
                }
            }
        }
        self.mark_dirty();
    }

    fn apply_drop(&mut self, item: DragItem, slot: DropAt, snap: &Snapshot) {
        let view = &mut self.cfg.view;
        match (item, slot) {
            (DragItem::Hw(id), DropAt::Hw(before)) => {
                let mut order = sorted_hw_ids(view, snap);
                order.retain(|x| *x != id);
                let at = before.and_then(|b| order.iter().position(|x| *x == b)).unwrap_or(order.len());
                order.insert(at, id);
                view.hw_order = order;
            }
            (DragItem::Group(hw_id, kind), DropAt::Group(before)) => {
                let mut order: Vec<SensorKind> = SensorKind::ALL.to_vec();
                order.sort_by_key(|k| view.kind_rank(*k));
                order.retain(|k| *k != kind);
                let at = match before {
                    Some(b) => order.iter().position(|k| *k == b).unwrap_or(order.len()),
                    None => {
                        // After the last type this device shows.
                        let kinds: Vec<SensorKind> = snap
                            .hardware
                            .iter()
                            .find(|h| h.id == hw_id)
                            .map(|h| h.groups.iter().map(|g| g.kind).filter(|k| *k != kind && view.kinds.contains(k)).collect())
                            .unwrap_or_default();
                        order.iter().rposition(|k| kinds.contains(k)).map(|i| i + 1).unwrap_or(order.len())
                    }
                };
                order.insert(at, kind);
                view.kind_order = order;
            }
            (DragItem::Fav(id), DropAt::Fav(before)) => {
                let favs = &mut self.cfg.favorites;
                favs.retain(|x| *x != id);
                let at = before.and_then(|b| favs.iter().position(|x| *x == b)).unwrap_or(favs.len());
                favs.insert(at, id);
            }
            _ => return,
        }
        self.mark_dirty();
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_sensor_row(
        &self,
        ui: &Ui,
        rect: Rect,
        s: &Sensor,
        name: &str,
        depth: u8,
        open: bool,
        zebra: bool,
        selected: bool,
        hovered: bool,
        lay: &TableLayout,
    ) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, CornerRadius::same(5), ACCENT.linear_multiply(0.16));
            p.rect_stroke(rect.shrink(0.5), CornerRadius::same(5), Stroke::new(1.0, ACCENT.linear_multiply(0.5)), StrokeKind::Inside);
        } else if hovered {
            p.rect_filled(rect, CornerRadius::same(5), HOVER);
        } else if zebra {
            p.rect_filled(rect, CornerRadius::ZERO, ROW_ALT);
        }
        let indent = rect.left() + 26.0 + (depth as f32 - 1.0) * 18.0;
        let fav = self.cfg.favorites.iter().any(|f| *f == s.id);
        let mut x = indent + 16.0;
        if !s.children.is_empty() {
            caret(p, indent + 16.0, rect.center().y, open);
            x += 16.0;
        }
        if fav && depth > 1 {
            p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, ph::STAR, font(11.0), WARN);
            x += 16.0;
        }
        let name_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(rect.left() + lay.name_w - 8.0, rect.bottom()));
        let galley = p.layout_no_wrap(name.to_string(), font(13.0), TEXT);
        let mut fit = self.fit_cur.borrow_mut();
        fit.name = fit.name.max(x - rect.left() + galley.size().x);
        p.with_clip_rect(name_rect).galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, TEXT);

        let f = self.cfg.fahrenheit;
        for (id, cx, cw) in &lay.cols {
            let cell = Rect::from_min_size(pos2(rect.left() + cx, rect.top()), vec2(*cw, rect.height()));
            let (text, color, strong) = match id {
                ColumnId::Value => (self.fmt(s, s.value), s.value.map(|v| self.color_for(s, v)).unwrap_or(TEXT_FAINT), true),
                ColumnId::Min => (self.fmt(s, s.stats.min), TEXT_DIM, false),
                ColumnId::Max => (self.fmt(s, s.stats.max), TEXT_DIM, false),
                ColumnId::Avg => (self.fmt(s, s.stats.avg), TEXT_DIM, false),
                ColumnId::Graph => {
                    if s.stats.history.len() > 1 {
                        let g = Rect::from_min_max(pos2(cell.left() + 8.0, cell.top() + 4.0), pos2(cell.right() - 10.0, cell.bottom() - 4.0));
                        if g.width() > 8.0 {
                            sparkline(p, g, &s.stats.history, kind_color(s.kind), s.unit, f);
                        }
                    }
                    continue;
                }
            };
            let g = p.layout_no_wrap(text, if strong { font_sb(13.0) } else { font(12.5) }, color);
            let e = fit.cols.entry(*id).or_insert(0.0);
            *e = e.max(g.size().x);
            let pos = pos2(cell.right() - 10.0 - g.size().x, rect.center().y - g.size().y / 2.0);
            p.with_clip_rect(cell.shrink2(vec2(4.0, 0.0))).galley(pos, g, color);
        }
    }

    fn sensor_interactions(&self, resp: egui::Response, s: &Sensor, open: bool, actions: &mut Vec<Action>) {
        if resp.clicked() {
            actions.push(Action::Select(s.id.clone()));
            if !s.children.is_empty() {
                actions.push(Action::ToggleOpen(s.id.clone(), !open));
            }
        }
        if resp.double_clicked() {
            actions.push(Action::ToggleFavorite(s.id.clone()));
        }
        let fav = self.cfg.favorites.iter().any(|f| *f == s.id);
        let in_tray = self.cfg.tray.iter().any(|f| *f == s.id);
        let value = self.fmt(s, s.value);
        resp.context_menu(|ui| {
            let label = format!("{}  {}", ph::STAR, if fav { t("Unpin from Favorites") } else { t("Pin to Favorites") });
            if ui.button(label).clicked() {
                actions.push(Action::ToggleFavorite(s.id.clone()));
                ui.close();
            }
            if ui.button(format!("{}  {}", ph::CHART_LINE, t("Show graph"))).clicked() {
                actions.push(Action::Select(s.id.clone()));
                ui.close();
            }
            if ui.button(format!("{}  {}", ph::COPY, t("Copy value"))).clicked() {
                actions.push(Action::CopyText(format!("{}: {}", s.name, value)));
                ui.close();
            }
            if tray_capable(s) {
                let label = if in_tray { crate::tray::remove_label() } else { crate::tray::show_label() };
                if ui.button(format!("{}  {}", ph::TRAY_ARROW_UP, label)).clicked() {
                    actions.push(Action::ToggleTray(s.id.clone()));
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(format!("{}  {}", ph::EYE_SLASH, t("Hide sensor"))).clicked() {
                actions.push(Action::HideSensor(s.id.clone()));
                ui.close();
            }
        });
    }

    // --------------------------------------------------------- detail ----

    fn detail(&mut self, ui: &mut Ui) {
        let snap = self.snap.clone();
        let Some(id) = self.selected.clone() else { return };
        let Some((hw, s)) = snap.find(&id) else { return };
        let f = self.cfg.fahrenheit;
        let c = kind_color(s.kind);
        // Right to left: close, favorite and the four values take their own width first; the
        // names get what is left and are cut short rather than run under the values. One row
        // high (a bare with_layout took the whole panel and pushed the graph out).
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, ph::X, t("Close  (Esc)"), false).clicked() {
                self.selected = None;
            }
            let fav = self.cfg.favorites.iter().any(|x| *x == s.id);
            if icon_button(ui, ph::STAR, if fav { t("Unpin from Favorites") } else { t("Pin to Favorites") }, fav).clicked() {
                let ctx = ui.ctx().clone();
                self.apply(Action::ToggleFavorite(s.id.clone()), &ctx);
            }
            ui.add_space(10.0);
            for (label, v) in [("AVG", s.stats.avg), ("MAX", s.stats.max), ("MIN", s.stats.min), ("NOW", s.value)].iter() {
                stat_chip(ui, t(label), &self.fmt(s, *v), if *label == "NOW" { c } else { TEXT });
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(RichText::new(kind_icon(s.kind)).size(18.0).color(c));
                ui.add(egui::Label::new(RichText::new(&s.name).font(font_sb(15.0)).color(TEXT)).truncate());
                ui.add(egui::Label::new(RichText::new(format!("·  {}", hw.name)).size(12.5).color(TEXT_DIM)).truncate());
            });
        });
        ui.add_space(4.0);
        // What else this device measures: one chip per kind (its main sensor), and every sensor
        // in a list, so the graph can be switched without going back to the table.
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            // The values worth switching to, most telling first; counters and limit flags stay
            // in the list below.
            let rank = |k: SensorKind| match k {
                SensorKind::Temperature => 0,
                SensorKind::Utilization => 1,
                SensorKind::Power => 2,
                SensorKind::Clock => 3,
                SensorKind::Fan => 4,
                SensorKind::Voltage => 5,
                SensorKind::Data => 6,
                SensorKind::Throughput => 7,
                _ => 99,
            };
            let mut groups: Vec<&SensorGroup> = hw.groups.iter().filter(|g| rank(g.kind) < 99).collect();
            groups.sort_by_key(|g| rank(g.kind));
            for g in groups {
                let main = if g.kind == SensorKind::Temperature {
                    g.sensors.iter().filter(|x| x.value.is_some()).max_by(|a, b| a.value.partial_cmp(&b.value).unwrap_or(std::cmp::Ordering::Equal))
                } else {
                    g.sensors.iter().find(|x| x.value.is_some() && (g.kind != SensorKind::Utilization || x.unit == Unit::Percent))
                };
                let Some(m) = main else { continue };
                let on = m.id == s.id;
                let kc = kind_color(g.kind);
                let text = RichText::new(format!("{}  {}  {}", kind_icon(g.kind), m.name, self.fmt(m, m.value))).size(12.0).color(if on { TEXT } else { TEXT_DIM });
                let b = egui::Button::new(text).fill(if on { kc.linear_multiply(0.22) } else { SURFACE }).stroke(Stroke::new(1.0, if on { kc } else { BORDER })).corner_radius(CornerRadius::same(12));
                if ui.add(b).on_hover_text(g.kind.label()).clicked() {
                    pick = Some(m.id.clone());
                }
            }
            egui::ComboBox::from_id_salt("detail-pick")
                .selected_text(RichText::new(format!("{}  {}", ph::LIST, t("All sensors"))).size(12.0))
                .height(360.0)
                .show_ui(ui, |ui| {
                    for g in &hw.groups {
                        ui.label(RichText::new(g.kind.label()).size(11.0).color(kind_color(g.kind)));
                        for x in g.sensors.iter().flat_map(|x| std::iter::once(x).chain(x.children.iter())) {
                            if ui.selectable_label(x.id == s.id, format!("{}   {}", x.name, self.fmt(x, x.value))).clicked() {
                                pick = Some(x.id.clone());
                            }
                        }
                    }
                });
        });
        if let Some(id) = pick {
            self.pick_graph(hw, id);
        }
        ui.add_space(4.0);
        let rect = ui.available_rect_before_wrap();
        let (rect, resp) = ui.allocate_exact_size(vec2(rect.width(), rect.height().max(60.0)), Sense::hover());
        big_chart(ui, rect, &s.stats.history, c, s.unit, f, resp.hover_pos(), self.cfg.refresh_ms);
    }

    /// A sensor picked under the big graph: shown there, and on this device's overview card
    /// from now on. Picking the card's own default (the hottest temperature) clears the choice,
    /// so the card follows the hottest sensor again.
    fn pick_graph(&mut self, hw: &Hardware, id: String) {
        if matches!(hw.kind, HardwareKind::Cpu | HardwareKind::Gpu | HardwareKind::Memory | HardwareKind::Storage | HardwareKind::Battery) {
            let temps = hw.groups.iter().filter(|g| g.kind == SensorKind::Temperature).flat_map(|g| &g.sensors);
            let hottest = temps.filter(|x| x.value.is_some()).max_by(|a, b| a.value.partial_cmp(&b.value).unwrap_or(std::cmp::Ordering::Equal));
            if hottest.is_some_and(|x| x.id == id) {
                self.cfg.card_graph.remove(&hw.id);
            } else {
                self.cfg.card_graph.insert(hw.id.clone(), id.clone());
            }
            self.mark_dirty();
        }
        self.selected = Some(id);
    }

    // ------------------------------------------------------- dialogs ----

    fn dialogs(&mut self, ctx: &egui::Context) {
        // Save-as-template
        if let Some(mut d) = self.save_dialog.take() {
            let mut keep = true;
            let mut save = false;
            egui::Window::new(t("Save view as template"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, -60.0))
                .show(ctx, |ui| {
                    ui.label(RichText::new(t("Saves visible types, devices, order, expanded groups, hidden sensors and the column layout.")).color(TEXT_DIM).size(12.0));
                    ui.add_space(6.0);
                    let r = ui.add(egui::TextEdit::singleline(&mut d.name).hint_text(t("Template name, e.g. \"Gaming temps\"")).desired_width(320.0));
                    if d.focus {
                        r.request_focus();
                        d.focus = false;
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        save = true;
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new(t("Icon")).size(11.5).color(TEXT_FAINT));
                    ui.horizontal_wrapped(|ui| {
                        for ic in TEMPLATE_ICONS {
                            if pill(ui, ic, d.icon == *ic, ACCENT).clicked() {
                                d.icon = ic;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new(t("Save")).color(Color32::BLACK)).fill(ACCENT)).clicked() {
                            save = true;
                        }
                        if ui.button(t("Cancel")).clicked() {
                            keep = false;
                        }
                    });
                });
            if save {
                let name = d.name.trim().to_string();
                if !name.is_empty() {
                    let t = Template { name: name.clone(), icon: d.icon.to_string(), view: self.cfg.view.clone() };
                    if let Some(existing) = self.cfg.templates.iter_mut().find(|t| t.name == name) {
                        *existing = t;
                    } else {
                        self.cfg.templates.push(t);
                    }
                    self.cfg.active_template = Some(name.clone());
                    self.toast(tr!("Template \"{}\" saved", name), None, false);
                    self.mark_dirty();
                    keep = false;
                }
            }
            if keep {
                self.save_dialog = Some(d);
            }
        }

        // Rename
        // By the template's name, not its place in the list: the dialog is not modal, and a
        // template deleted or moved meanwhile must not get the new name instead.
        if let Some((old_name, mut name)) = self.rename.take() {
            let mut keep = true;
            let mut ok = false;
            let index = self.cfg.templates.iter().position(|tp| tp.name == old_name);
            let taken = self.cfg.templates.iter().any(|tp| tp.name != old_name && tp.name.eq_ignore_ascii_case(name.trim()));
            egui::Window::new(t("Rename template"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, -60.0))
                .show(ctx, |ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(280.0));
                    r.request_focus();
                    if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        ok = true;
                    }
                    if taken {
                        ui.label(RichText::new(t("A template with this name already exists")).size(11.5).color(WARN));
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!taken, egui::Button::new(t("Rename"))).clicked() {
                            ok = true;
                        }
                        if ui.button(t("Cancel")).clicked() {
                            keep = false;
                        }
                    });
                });
            if index.is_none() {
                keep = false; // the template is gone
            }
            if let Some(i) = index.filter(|_| ok && !taken && !name.trim().is_empty()) {
                let old = std::mem::replace(&mut self.cfg.templates[i].name, name.trim().to_string());
                let new = self.cfg.templates[i].name.clone();
                if self.cfg.active_template.as_deref() == Some(old.as_str()) {
                    self.cfg.active_template = Some(new.clone());
                }
                if self.cfg.startup_template.as_deref() == Some(old.as_str()) {
                    self.cfg.startup_template = Some(new);
                }
                self.mark_dirty();
                keep = false;
            }
            if keep {
                self.rename = Some((old_name, name));
            }
        }

        if self.show_settings {
            let mut open = true;
            // Taller than a small window (or a laptop screen): scroll inside instead of overflowing.
            let max_h = (ctx.content_rect().height() - 140.0).max(160.0);
            egui::Window::new(format!("{}  {}", ph::GEAR_SIX, t("Settings")))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .anchor(Align2::RIGHT_TOP, vec2(-16.0, 70.0))
                .show(ctx, |ui| {
                    // min_scrolled_height: use the room there is (it shrank to about half the window).
                    egui::ScrollArea::vertical()
                        .id_salt("settings-scroll")
                        .max_height(max_h)
                        .min_scrolled_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| self.settings_ui(ui));
                });
            self.show_settings = open;
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui) {
        let before = (
            self.cfg.refresh_ms,
            self.cfg.nvml,
            self.cfg.fahrenheit,
            self.cfg.color_values,
            self.cfg.show_summaries,
            self.cfg.compact,
            self.cfg.snapshot_clipboard,
            self.cfg.snapshot_scale,
            self.cfg.warn_temp,
            self.cfg.hot_temp,
            self.cfg.always_on_top,
        );
        self.language_ui(ui);
        self.hardware_access_ui(ui);

        section(ui, t("Sampling"));
        ui.horizontal(|ui| {
            ui.label(t("Refresh every"));
            for ms in [250u64, 500, 1000, 2000, 5000] {
                let label = if ms < 1000 { format!("{} ms", ms) } else { format!("{} s", ms / 1000) };
                if ui.selectable_label(self.cfg.refresh_ms == ms, label).clicked() {
                    self.cfg.refresh_ms = ms;
                }
            }
        });
        // macOS has no NVIDIA driver, so the option would do nothing there.
        if cfg!(not(target_os = "macos")) {
            ui.checkbox(&mut self.cfg.nvml, t("Read NVIDIA GPUs through NVML (temperature, power, clocks…)"));
            ui.label(RichText::new(t("On Optimus laptops polling NVML can keep the dGPU awake.")).size(11.0).color(TEXT_FAINT));
        }

        section(ui, t("Display"));
        ui.horizontal(|ui| {
            ui.label(t("Temperature unit"));
            ui.selectable_value(&mut self.cfg.fahrenheit, false, "°C");
            ui.selectable_value(&mut self.cfg.fahrenheit, true, "°F");
        });
        ui.checkbox(&mut self.cfg.color_values, t("Color values by threshold"));
        ui.horizontal(|ui| {
            ui.label(t("Warm from"));
            ui.add(egui::DragValue::new(&mut self.cfg.warn_temp).range(30.0..=120.0).suffix(" °C"));
            ui.label(t("Hot from"));
            ui.add(egui::DragValue::new(&mut self.cfg.hot_temp).range(30.0..=130.0).suffix(" °C"));
        });
        if ui.checkbox(&mut self.cfg.show_overview, t("Show overview cards above the table")).changed() {
            self.mark_dirty();
        }
        ui.checkbox(&mut self.cfg.show_summaries, t("Show device summary in device rows"));
        ui.checkbox(&mut self.cfg.compact, t("Compact rows"));
        ui.checkbox(&mut self.cfg.always_on_top, t("Always on top"));

        self.tray_settings_ui(ui);
        self.startup_ui(ui);

        section(ui, t("Snapshots"));
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.cfg.snapshot_dir().display().to_string()).size(12.0).color(TEXT_DIM));
        });
        ui.horizontal(|ui| {
            if ui.button(format!("{}  {}", ph::FOLDER_OPEN, t("Change…"))).clicked() {
                if let Some(p) = rfd::FileDialog::new().set_directory(self.cfg.snapshot_dir()).pick_folder() {
                    self.cfg.snapshot_dir = Some(p);
                    self.mark_dirty();
                }
            }
            if ui.button(t("Open folder")).clicked() {
                let d = self.cfg.snapshot_dir();
                let _ = std::fs::create_dir_all(&d);
                platform::reveal_in_explorer(&d);
            }
        });
        ui.checkbox(&mut self.cfg.snapshot_clipboard, t("Also copy the image to the clipboard"));
        ui.horizontal(|ui| {
            ui.label(t("Resolution"));
            for (s, l) in [(1.0f32, "1×"), (2.0, "2×"), (3.0, "3×")] {
                if ui.selectable_label((self.cfg.snapshot_scale - s).abs() < 0.01, l).clicked() {
                    self.cfg.snapshot_scale = s;
                }
            }
        });

        section(ui, t("Logging"));
        ui.label(RichText::new(self.cfg.log_dir().display().to_string()).size(12.0).color(TEXT_DIM));
        ui.horizontal(|ui| {
            if ui.button(format!("{}  {}", ph::FOLDER_OPEN, t("Change…"))).clicked() {
                if let Some(p) = rfd::FileDialog::new().pick_folder() {
                    self.cfg.log_dir = Some(p);
                    self.mark_dirty();
                }
            }
            if ui.button(t("Open folder")).clicked() {
                let d = self.cfg.log_dir();
                let _ = std::fs::create_dir_all(&d);
                platform::reveal_in_explorer(&d);
            }
        });

        self.crash_settings(ui);

        section(ui, t("Templates & data"));
        ui.horizontal(|ui| {
            if ui.button(t("Restore default templates")).clicked() {
                for t in default_templates() {
                    if !self.cfg.templates.iter().any(|x| x.name == t.name) {
                        self.cfg.templates.push(t);
                    }
                }
                self.mark_dirty();
            }
            // Two clicks: it erases templates, favorites and the tray setup. The language, the
            // privacy note and "Always start as administrator" (the sign-in entry follows it)
            // stay as they are.
            let armed = self.reset_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
            let label = if armed { t("Click again to reset everything") } else { t("Reset all settings") };
            if ui.button(RichText::new(label).color(HOT)).clicked() {
                if armed {
                    let keep = (self.cfg.language, self.cfg.privacy_seen, self.cfg.run_as_admin);
                    self.cfg = Config::default();
                    (self.cfg.language, self.cfg.privacy_seen, self.cfg.run_as_admin) = keep;
                    self.monitor.send(Command::SetInterval(Duration::from_millis(self.cfg.refresh_ms)));
                    self.monitor.send(Command::SetNvml(self.cfg.nvml));
                    self.mark_dirty();
                    self.reset_armed = None;
                } else {
                    self.reset_armed = Some(Instant::now());
                }
            }
        });
        let mut portable = crate::config::is_portable();
        if ui
            .checkbox(
                &mut portable,
                if cfg!(windows) { t("Portable mode (keep settings in dmonitor.json next to the exe)") } else { t("Portable mode (keep settings in dmonitor.json next to the program)") },
            )
            .on_hover_text(if cfg!(windows) { t("Handy on a USB stick: the app then leaves nothing in %APPDATA%.") } else { t("Handy on a USB stick: the app then leaves nothing in your user folder.") })
            .changed()
        {
            match self.cfg.set_portable(portable) {
                Ok(()) => self.toast(
                    if portable {
                        t("Portable mode on")
                    } else if cfg!(windows) {
                        t("Settings moved back to %APPDATA%")
                    } else {
                        t("Settings moved back to your user folder")
                    },
                    None,
                    false,
                ),
                Err(e) => self.toast(tr!("Could not switch: {}", e), None, true),
            }
        }
        if ui.button(format!("{}  {}", ph::FOLDER_OPEN, t("Open config folder"))).clicked() {
            let d = crate::config::app_dir();
            let _ = std::fs::create_dir_all(&d);
            platform::reveal_in_explorer(&d);
        }

        self.update_settings(ui);

        self.privacy_ui(ui);

        section(ui, t("About"));
        ui.horizontal(|ui| {
            if let Some(t) = &self.logo {
                ui.add(egui::Image::new(t).fit_to_exact_size(vec2(40.0, 40.0)));
            }
            ui.vertical(|ui| {
                ui.label(RichText::new(format!("DMonitor {}{}", env!("CARGO_PKG_VERSION"), CHANNEL.map(|c| format!(" ({})", c)).unwrap_or_default())).font(font_sb(14.0)));
                ui.label(RichText::new(t("Hardware sensors for Windows, macOS and Linux, written in Rust.")).size(12.0).color(TEXT_DIM));
            });
        });
        ui.add(egui::Label::new(RichText::new(t("Free software under the MIT license, provided as is, without warranty: readings can be inaccurate. Product names are trademarks of their owners; DMonitor is not affiliated with them.")).size(11.0).color(TEXT_FAINT)).wrap());
        if ui.button(format!("{}  {}", ph::SCROLL, t("Open-source licenses"))).clicked() {
            if let Err(e) = crate::licenses::open() {
                self.toast(e.to_string(), None, true);
            }
        }

        let after = (
            self.cfg.refresh_ms,
            self.cfg.nvml,
            self.cfg.fahrenheit,
            self.cfg.color_values,
            self.cfg.show_summaries,
            self.cfg.compact,
            self.cfg.snapshot_clipboard,
            self.cfg.snapshot_scale,
            self.cfg.warn_temp,
            self.cfg.hot_temp,
            self.cfg.always_on_top,
        );
        if before != after {
            if before.0 != after.0 {
                self.monitor.send(Command::SetInterval(Duration::from_millis(self.cfg.refresh_ms)));
            }
            if before.1 != after.1 {
                self.monitor.send(Command::SetNvml(self.cfg.nvml));
            }
            self.mark_dirty();
        }
    }

    /// This PC's name where DMonitor may show it (header, snapshots, copied text), or nothing
    /// while "Show the computer name" is off.
    fn computer_label(&self) -> Option<&str> {
        self.cfg.show_computer_name.then_some(self.computer.as_str())
    }

    /// What DMonitor does with data, in plain words (the full text is the privacy policy).
    fn privacy_ui(&mut self, ui: &mut Ui) {
        section(ui, t("Privacy"));
        for line in [
            t("Everything stays on this computer: sensor readings, Crash Watch reports, snapshots, logs and settings."),
            t("Nothing is collected or sent: no telemetry, no account, no ads."),
            t("The only automatic connection is the update check: one request to GitHub at start and once a day, with no information about your PC. You can turn it off under Updates."),
            t("Only when you ask: installing an update, installing the PawnIO driver, opening links."),
        ] {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(ph::CHECK_CIRCLE).color(OK));
                ui.add(egui::Label::new(RichText::new(line).size(12.5)).wrap());
            });
        }
        ui.add_space(4.0);
        if ui.checkbox(&mut self.cfg.show_computer_name, t("Show the computer name")).changed() {
            self.mark_dirty();
        }
        ui.label(RichText::new(t("In the header, on snapshots and in copied text. Off by default: a computer's name often includes its owner's name, and snapshots are made to be shared.")).size(11.0).color(TEXT_FAINT));
        ui.add_space(4.0);
        if ui.button(format!("{}  {}", ph::ARROW_SQUARE_OUT, t("Privacy policy"))).clicked() {
            platform::open_path(std::path::Path::new("https://github.com/tothdavid201/DMonitor/blob/main/CODE_SIGNING_POLICY.md#privacy-policy"));
        }
    }

    fn startup_ui(&mut self, ui: &mut Ui) {
        section(ui, t("Startup"));
        let faint = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).size(11.0).color(TEXT_FAINT));
        };
        let mut on = *self.autostart_on.get_or_insert_with(crate::autostart::is_enabled);
        if ui.checkbox(&mut on, t("Start DMonitor when I sign in")).changed() {
            if let Err(e) = crate::autostart::set(on, self.autostart_elevated()) {
                self.toast(e, None, true);
            }
            self.autostart_on = Some(crate::autostart::is_enabled());
        }
        if cfg!(windows) {
            faint(
                ui,
                if self.cfg.run_as_admin {
                    t("Starts as administrator without a UAC prompt: a task named DMonitor in Task Scheduler runs a copy in Program Files, which only administrators can change.")
                } else {
                    t("Listed under Startup apps in Windows Settings.")
                },
            );
        }
        if ui.checkbox(&mut self.cfg.start_minimized, t("Start minimized")).changed() {
            self.mark_dirty();
        }
        faint(ui, t("Only when started at sign-in. With “Keep running in the tray” on, DMonitor starts hidden in the tray."));
    }

    /// Windows: the sign-in entry is a Task Scheduler task when DMonitor runs as administrator.
    fn autostart_elevated(&self) -> bool {
        cfg!(windows) && self.cfg.run_as_admin
    }

    fn tray_settings_ui(&mut self, ui: &mut Ui) {
        section(ui, if cfg!(target_os = "macos") { t("Menu bar") } else { t("Tray") });
        let faint = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).size(11.0).color(TEXT_FAINT));
        };
        if self.cfg.tray.is_empty() {
            ui.label(tr!("Pick sensors below, or right-click one in the list and choose “{}”. You can add several.", crate::tray::show_label()));
        } else {
            // The same tiles as in the tray, live, so the colors can be judged here.
            let entries = self.tray_entries(&self.snap);
            let mut remove = None;
            for e in &entries {
                let name = self.snap.find(&e.id).map(|(hw, s)| format!("{}  ·  {}", hw.name, s.name)).unwrap_or_else(|| e.name.clone());
                ui.horizontal(|ui| {
                    if small_button(ui, ph::X, crate::tray::remove_label()).clicked() {
                        remove = Some(e.id.clone());
                    }
                    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 20.0), egui::Sense::hover());
                    let c = |a: [u8; 3]| Color32::from_rgb(a[0], a[1], a[2]);
                    ui.painter().rect_filled(rect, 5.0, c(e.bg));
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, &e.value, font_sb(12.0), c(e.fg));
                    ui.label(name);
                });
            }
            if let Some(id) = remove {
                self.cfg.tray.retain(|x| *x != id);
                self.mark_dirty();
            }
        }
        // Picker: every sensor that fits a tile, temperatures first, with its value now.
        let mut add = None;
        egui::ComboBox::from_id_salt("tray-add")
            .selected_text(format!("{}  {}", ph::PLUS, t("Add a sensor…")))
            .width(320.0)
            .height(360.0)
            .show_ui(ui, |ui| {
                for temps in [true, false] {
                    for hw in &self.snap.hardware {
                        for g in &hw.groups {
                            for s in g.sensors.iter().flat_map(|s| std::iter::once(s).chain(s.children.iter())) {
                                if !tray_capable(s) || (s.unit == Unit::Celsius) != temps || self.cfg.tray.contains(&s.id) {
                                    continue;
                                }
                                let label = format!("{}  ·  {}   {}", short_hw(&hw.name), s.name, self.fmt(s, s.value));
                                if ui.selectable_label(false, label).clicked() {
                                    add = Some(s.id.clone());
                                }
                            }
                        }
                    }
                }
            });
        if let Some(id) = add {
            self.cfg.tray.push(id);
            self.mark_dirty();
        }
        if ui.checkbox(&mut self.cfg.tray_fill, t("Color the whole tile by temperature (or load)")).changed() {
            self.mark_dirty();
        }
        faint(ui, t("Cyan when cool, then green, yellow from “Warm from”, red from “Hot from”. Off: the number is colored on a dark tile."));
        if ui.checkbox(&mut self.cfg.tray_keep, t("Keep running in the tray (closing or minimizing hides the window there)")).changed() {
            self.mark_dirty();
        }
        faint(ui, t("With no sensor picked, the DMonitor icon stands in the tray. Click an icon to bring the window back; “Quit DMonitor” in its menu quits."));
        if cfg!(windows) {
            faint(ui, t("Windows puts new icons under the ^ arrow next to the clock. To keep them on the taskbar, drag them there or switch them on under Taskbar settings → Other system tray icons."));
            if ui.button(format!("{}  {}", ph::GEAR_SIX, t("Taskbar settings…"))).clicked() {
                platform::open_path(std::path::Path::new("ms-settings:taskbar"));
            }
        } else if cfg!(target_os = "linux") {
            faint(ui, t("Needs a desktop with tray icons (StatusNotifierItem). On GNOME, install the AppIndicator extension."));
        }
        if let Some(e) = &self.tray.error {
            ui.label(RichText::new(tr!("The tray isn't available: {}", e)).size(12.0).color(HOT));
        }
    }

    fn language_ui(&mut self, ui: &mut Ui) {
        section(ui, t("Language"));
        ui.horizontal(|ui| {
            ui.label(RichText::new(ph::TRANSLATE).size(16.0).color(TEXT_DIM));
            for l in crate::i18n::Lang::ALL {
                if ui.selectable_label(self.cfg.language == l, l.native_name()).clicked() && self.cfg.language != l {
                    self.cfg.language = l;
                    crate::i18n::set(l);
                    self.mark_dirty();
                }
            }
        });
    }

    fn hardware_access_ui(&mut self, ui: &mut Ui) {
        section(ui, t("Hardware access"));
        #[cfg(windows)]
        self.hardware_access_windows(ui);
        #[cfg(not(windows))]
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(if self.elevated { ph::SHIELD_CHECK } else { ph::INFO }).color(TEXT_DIM));
                ui.label(if self.elevated { t("Running as root") } else { t("Running as a normal user (recommended)") });
            });
            ui.add(egui::Label::new(RichText::new(crate::providers::access_status()).size(12.5)).wrap());
            let hint = if cfg!(target_os = "macos") {
                t("Sensors come from the SMC and IOKit; nothing needs to be installed.")
            } else {
                t("DMonitor never asks for root. Root-only readings appear when it runs as root, e.g. `sudo dmonitor --dump` for a one-off list.")
            };
            ui.label(RichText::new(hint).size(11.5).color(TEXT_FAINT));
        }
    }

    #[cfg(windows)]
    fn hardware_access_windows(&mut self, ui: &mut Ui) {
        use crate::providers::pawnio;
        let ok = |b: bool| if b { (ph::CHECK_CIRCLE, OK) } else { (ph::WARNING, WARN) };
        let (i, c) = ok(self.elevated);
        ui.horizontal(|ui| {
            ui.label(RichText::new(i).color(c));
            ui.label(if self.elevated { t("Running as administrator") } else { t("Not running as administrator") });
            if !self.elevated && ui.button(format!("{}  {}", ph::SHIELD, t("Restart as administrator"))).clicked() && platform::restart_elevated() {
                self.cfg.save();
                self.quit(ui.ctx());
            }
        });
        let before = self.cfg.run_as_admin;
        ui.checkbox(&mut self.cfg.run_as_admin, t("Always start as administrator (recommended)"));
        if before != self.cfg.run_as_admin {
            self.mark_dirty();
            // The sign-in entry follows: a Task Scheduler task as administrator, else the Run key.
            if self.autostart_on == Some(true) || (self.autostart_on.is_none() && crate::autostart::is_enabled()) {
                if let Err(e) = crate::autostart::set(true, self.cfg.run_as_admin) {
                    self.toast(e, None, true);
                }
                self.autostart_on = Some(crate::autostart::is_enabled());
            }
        }
        let installed = pawnio::installed();
        let active = pawnio::msr_active();
        let (i, c) = ok(active);
        ui.horizontal(|ui| {
            ui.label(RichText::new(i).color(c));
            ui.add(egui::Label::new(RichText::new(pawnio::status()).size(12.5)).wrap());
        });
        if !installed {
            ui.label(
                RichText::new(t("PawnIO is a signed, open-source driver (pawnio.eu). DMonitor uses it read-only for per-core CPU temperatures, VID and power limits."))
                    .size(11.5)
                    .color(TEXT_FAINT),
            );
            if ui.button(format!("{}  {}", ph::DOWNLOAD_SIMPLE, t("Install PawnIO driver (winget)…"))).clicked() {
                if pawnio::launch_installer() {
                    self.toast(t("PawnIO setup opened in a console window. Restart DMonitor when it has finished."), None, false);
                } else {
                    self.toast(t("Could not start winget"), None, true);
                }
            }
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let snap = self.snap.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let live = snap.tick > 0;
            ui.label(RichText::new(format!("{} {}", ph::CIRCLE, if live { t("Live") } else { t("Starting") })).size(12.0).color(if live { OK } else { WARN }));
            ui.label(
                RichText::new(tr!("every {} s  ·  sample {} ms", format!("{:.2}", self.cfg.refresh_ms as f64 / 1000.0), format!("{:.0}", snap.sample_ms)))
                    .size(12.0)
                    .color(TEXT_FAINT),
            );
            let count: usize = snap.hardware.iter().flat_map(|h| &h.groups).map(|g| g.sensors.iter().map(|s| 1 + s.children.len()).sum::<usize>()).sum();
            ui.label(RichText::new(tr!("{} devices  ·  {} sensors", snap.hardware.len(), count)).size(12.0).color(TEXT_FAINT));
            if self.elevated {
                ui.label(RichText::new(format!("{} {}", ph::SHIELD_CHECK, if cfg!(windows) { t("Administrator") } else { "root" })).size(12.0).color(TEXT_FAINT));
            } else if platform::CAN_ELEVATE {
                let r = ui
                    .add(egui::Label::new(RichText::new(format!("{} {}", ph::SHIELD, t("Run as administrator"))).size(12.0).color(TEXT_DIM)).sense(Sense::click()))
                    .on_hover_text(t("Restart DMonitor elevated. Not required on most systems, but some vendor interfaces only answer to admin processes."));
                if r.clicked() && platform::restart_elevated() {
                    self.cfg.save();
                    self.quit(ui.ctx());
                }
            }
            #[cfg(windows)]
            if !crate::providers::pawnio::msr_active() && crate::providers::pawnio::is_intel_cpu() {
                let r = ui
                    .add(egui::Label::new(RichText::new(format!("{} {}", ph::THERMOMETER_HOT, t("Per-core temps off"))).size(12.0).color(WARN)).sense(Sense::click()))
                    .on_hover_text(tr!("{}\nClick for details (Settings → Hardware access)", crate::providers::pawnio::status()));
                if r.clicked() {
                    self.show_settings = true;
                }
            }
            match &snap.logging {
                Some(p) => {
                    let secs = self.log_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                    let r = ui
                        .add(
                            egui::Label::new(
                                RichText::new(format!("{} REC {:02}:{:02}  {}", ph::RECORD, secs / 60, secs % 60, p.file_name().unwrap_or_default().to_string_lossy()))
                                    .size(12.0)
                                    .color(RECORD),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text(t("Click to open the log folder"));
                    if r.clicked() {
                        platform::reveal_in_explorer(p);
                    }
                }
                None => {
                    ui.label(RichText::new(t("Logging off (F5)")).size(12.0).color(TEXT_FAINT));
                }
            }
            let armed = self.crash_status.armed;
            let r = ui
                .add(
                    egui::Label::new(
                        RichText::new(format!("{} {}", ph::HEARTBEAT, if armed { t("Crash watch") } else { t("Crash watch off") }))
                            .size(12.0)
                            .color(if armed { OK } else { TEXT_FAINT }),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_text(tr!("{}\nClick to open Crash Watch", self.crash_status.status_text()));
            if r.clicked() {
                self.crash_open = true;
                self.crash_list = crate::crash::list();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(snap.time.format("%H:%M:%S").to_string()).size(12.0).color(TEXT_FAINT));
            });
        });
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some(t) = &self.toast else { return };
        if Instant::now() > t.until {
            self.toast = None;
            return;
        }
        let mut open_path: Option<PathBuf> = None;
        let mut open_incident: Option<String> = None;
        let mut open_update = false;
        egui::Area::new(Id::unique("toast")).anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -42.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            Frame::NONE
                .fill(Color32::from_rgb(0x1A, 0x22, 0x31))
                .stroke(Stroke::new(1.0, if t.error { HOT } else { BORDER }))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 10))
                .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(150) })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if t.error { ph::WARNING } else { ph::CHECK_CIRCLE }).size(16.0).color(if t.error { HOT } else { OK }));
                        ui.label(RichText::new(&t.text).color(TEXT).size(13.0));
                        if let Some(p) = &t.path {
                            if ui.link(crate::i18n::t("Show")).clicked() {
                                open_path = Some(p.clone());
                            }
                        }
                        if t.update && ui.link(crate::i18n::t("Details")).clicked() {
                            open_update = true;
                        }
                        if let Some(id) = &t.incident {
                            if ui.link(crate::i18n::t("View report")).clicked() {
                                open_incident = Some(id.clone());
                            }
                        }
                    });
                });
        });
        if let Some(p) = open_path {
            platform::reveal_in_explorer(&p);
        }
        if open_update {
            self.update_open = true;
            self.toast = None;
        }
        if let Some(id) = open_incident {
            self.crash_open = true;
            self.crash_sel = Some(id);
            self.crash_list = crate::crash::list();
            self.toast = None;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

impl eframe::App for DMonitorApp {
    /// Runs before every frame and, unlike `ui`, also while the window is minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tray_poll(ctx);
        // Here rather than in `ui`, which does not run while the window is hidden in the tray:
        // an update that finishes downloading then still restarts into the new version, and a
        // change made from the tray menu is still saved.
        self.update_poll(ctx);
        if let Some(t) = self.dirty {
            if t.elapsed() > Duration::from_millis(800) {
                self.cfg.save();
                self.dirty = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(900));
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames += 1;
        // Developer test runs: DMONITOR_TEST_SELECT=<part of a sensor id> picks it as if from
        // the chips under the graph (so its card graphs it too).
        if self.selected.is_none() && self.frames < 600 && std::env::var_os("DMONITOR_TEST_WINDOW").is_some() {
            if let Ok(want) = std::env::var("DMONITOR_TEST_SELECT") {
                let snap = self.snap.clone();
                let found = snap.hardware.iter().find_map(|h| {
                    // Parts joined by '&' must all be in the id ("gpu/10de&total").
                    h.groups.iter().flat_map(|g| &g.sensors).find(|x| want.split('&').all(|p| x.id.contains(p)) && x.stats.history.len() > 1).map(|x| (h, x.id.clone()))
                });
                if let Some((h, id)) = found {
                    self.pick_graph(h, id);
                }
            }
        }
        if self.start_pending {
            ctx.request_repaint(); // the minimized start acts on the next frame
        }
        // Opened by the user: always in front, never behind the window that was active. eframe
        // shows the window after the first frame, so this comes on the second.
        if self.frames < 3 && !START_HIDDEN.get().copied().unwrap_or(false) && std::env::var_os("DMONITOR_TEST_WINDOW").is_none() {
            if self.frames == 2 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else {
                ctx.request_repaint();
            }
        }
        self.snap = self.monitor.snapshot();
        // "Logging to …" was said before the file existed: say so when it could not be made.
        if let (Some(e), Some(_)) = (self.snap.log_error.clone(), self.log_started) {
            self.log_started = None;
            self.toast(tr!("Logging could not start: {}", e), None, true);
        }
        self.crash_poll();
        if let Some(d) = SELFTEST_PANIC_AFTER.get() {
            if self.started.elapsed() > *d {
                panic!("DMonitor self-test panic (DMONITOR_SELFTEST_PANIC)");
            }
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.snap.logging.is_none() && self.log_started.map(|t| t.elapsed() > Duration::from_secs(5)).unwrap_or(false) {
            self.log_started = None;
        }
        while let Ok(res) = self.snap_rx.try_recv() {
            self.snapping = false;
            match res {
                Ok(p) => {
                    let msg = if self.cfg.snapshot_clipboard { t("Snapshot saved & copied to clipboard") } else { t("Snapshot saved") };
                    self.toast(msg, Some(p), false);
                }
                Err(e) => self.toast(tr!("Snapshot failed: {}", e), None, true),
            }
        }
        if self.last_on_top != Some(self.cfg.always_on_top) {
            let level = if self.cfg.always_on_top { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            self.last_on_top = Some(self.cfg.always_on_top);
        }
        if self.save_dialog.is_none() && self.rename.is_none() {
            self.shortcuts(&ctx);
        }

        let bar = |m: Margin| Frame::NONE.fill(PANEL).inner_margin(m);
        egui::Panel::top("header").frame(bar(Margin { left: 14, right: 14, top: 10, bottom: 8 })).show_separator_line(false).show(ui, |ui| self.header(ui));
        egui::Panel::top("templates").frame(bar(Margin { left: 14, right: 14, top: 4, bottom: 4 })).show_separator_line(false).show(ui, |ui| self.templates_bar(ui));
        egui::Panel::top("filters")
            .frame(bar(Margin { left: 14, right: 14, top: 2, bottom: 9 }))
            .show_separator_line(true)
            .show(ui, |ui| self.filter_bar(ui));
        egui::Panel::bottom("status").frame(bar(Margin::symmetric(14, 5))).show(ui, |ui| self.status_bar(ui));
        // In a short window the cards give way to the table (they would leave it no room).
        if self.cfg.show_overview && ctx.content_rect().height() >= 600.0 {
            egui::Panel::top("overview")
                .frame(Frame::NONE.fill(BG).inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 4 }))
                .show_separator_line(false)
                .show(ui, |ui| self.overview(ui));
        }
        if self.selected.as_ref().map(|id| self.snap.find(id).is_some()).unwrap_or(false) {
            egui::Panel::bottom("detail")
                .frame(Frame::NONE.fill(SURFACE).inner_margin(Margin::symmetric(16, 10)))
                .resizable(true)
                .default_size(220.0)
                .size_range(140.0..=600.0)
                .show(ui, |ui| self.detail(ui));
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(BG).inner_margin(Margin { left: 12, right: 8, top: 6, bottom: 0 }))
            .show(ui, |ui| self.tree(ui));

        self.dialogs(&ctx);
        self.crash_window(&ctx);
        self.update_window(&ctx);
        self.toast_ui(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::crash::mark_clean();
        self.cfg.save();
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = BG;
        [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
    }
}

// ------------------------------------------------------------ widgets ----

/// Sensors whose value fits a tray tile: temperatures, percentages and power.
fn tray_capable(s: &Sensor) -> bool {
    matches!(s.unit, Unit::Celsius | Unit::Percent | Unit::Watt)
}

/// A load ring: a faint track, the filled part in `color` from the top, clockwise, the value inside.
/// A battery's charge: full is good, empty is the warning (the card's ring and the tray tile).
fn charge_color(v: f64) -> Color32 {
    if v >= 50.0 {
        OK
    } else if v >= 20.0 {
        WARN
    } else {
        HOT
    }
}

fn load_ring(p: &egui::Painter, c: Pos2, r: f32, w: f32, frac: f32, color: Color32, label: &str) {
    p.circle_stroke(c, r, Stroke::new(w, Color32::from_rgb(0x26, 0x2F, 0x40)));
    let frac = frac.clamp(0.0, 1.0);
    if frac > 0.004 {
        let n = ((72.0 * frac).ceil() as usize).max(2);
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = start + std::f32::consts::TAU * frac * i as f32 / n as f32;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(w, color)));
    }
    p.text(c, Align2::CENTER_CENTER, label, font_sb(if label.len() > 3 { 11.0 } else { 12.5 }), TEXT);
}

fn first_char(s: &str) -> char {
    s.chars().next().unwrap_or(' ')
}

fn short_hw(name: &str) -> String {
    let n: String = name.chars().take(28).collect();
    if name.chars().count() > 28 {
        format!("{}…", n.trim_end())
    } else {
        n
    }
}

fn caret(p: &egui::Painter, x: f32, y: f32, open: bool) {
    let icon = if open { ph::CARET_DOWN } else { ph::CARET_RIGHT };
    p.text(pos2(x, y), Align2::CENTER_CENTER, icon, font(12.0), TEXT_FAINT);
}

fn icon_button(ui: &mut Ui, icon: &str, tip: &str, active: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon).size(17.0).color(if active { ACCENT } else { TEXT }))
        .min_size(vec2(32.0, 30.0))
        .fill(if active { ACCENT.linear_multiply(0.15) } else { ui.visuals().widgets.inactive.weak_bg_fill });
    let r = ui.add(b);
    // The icon is a symbol-font glyph: give screen readers (and UI automation) the tooltip's
    // first line as the button's name instead.
    let name = tip.lines().next().unwrap_or(tip).trim().to_string();
    let enabled = ui.is_enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    r.on_hover_text(tip)
}

fn small_button(ui: &mut Ui, label: &str, tip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).color(TEXT_DIM))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(13))
            .min_size(vec2(0.0, 26.0)),
    )
    .on_hover_text(tip)
}

fn pill(ui: &mut Ui, label: &str, active: bool, color: Color32) -> egui::Response {
    let text = RichText::new(label).size(12.5).color(if active { TEXT } else { TEXT_FAINT });
    let b = egui::Button::new(text)
        .fill(if active { color.linear_multiply(0.16) } else { Color32::TRANSPARENT })
        .stroke(Stroke::new(1.0, if active { color.linear_multiply(0.75) } else { BORDER }))
        .corner_radius(CornerRadius::same(13))
        .min_size(vec2(0.0, 26.0));
    ui.add(b)
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title.to_uppercase()).font(font_sb(11.0)).color(ACCENT));
    ui.add_space(2.0);
}

/// "NOW 63.3 °C": exactly as wide as its text (a nested layout here took all the free width and
/// ran over the sensor's name).
fn stat_chip(ui: &mut Ui, label: &str, value: &str, color: Color32) {
    let lg = ui.painter().layout_no_wrap(label.to_string(), font_sb(10.5), TEXT_FAINT);
    let vg = ui.painter().layout_no_wrap(value.to_string(), font_sb(13.5), color);
    let size = vec2(10.0 + lg.size().x + 7.0 + vg.size().x + 10.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x18, 0x1F, 0x2C));
    let lx = rect.left() + 10.0;
    p.galley(pos2(lx, rect.center().y - lg.size().y / 2.0), lg.clone(), TEXT_FAINT);
    p.galley(pos2(lx + lg.size().x + 7.0, rect.center().y - vg.size().y / 2.0), vg, color);
}

fn sparkline(p: &egui::Painter, rect: Rect, data: &[f32], color: Color32, unit: Unit, f: bool) {
    let n = data.len();
    let take = n.min((rect.width() / 1.2) as usize).max(2);
    let d = &data[n.saturating_sub(take)..];
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &v in d {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let _ = (unit, f);
    if (hi - lo).abs() < 1e-6 {
        hi += 1.0;
        lo -= 1.0;
    }
    let step = rect.width() / (take - 1).max(1) as f32;
    let pts: Vec<Pos2> = d
        .iter()
        .enumerate()
        .map(|(i, &v)| pos2(rect.left() + i as f32 * step, rect.bottom() - (v - lo) / (hi - lo) * rect.height()))
        .collect();
    let mut area = pts.clone();
    area.push(pos2(pts.last().unwrap().x, rect.bottom()));
    area.push(pos2(pts[0].x, rect.bottom()));
    // Filled area as triangle strips (convex-safe).
    let mut mesh = egui::Mesh::default();
    let fill = color.linear_multiply(0.14);
    for (i, pt) in pts.iter().enumerate() {
        mesh.colored_vertex(*pt, fill);
        mesh.colored_vertex(pos2(pt.x, rect.bottom()), Color32::TRANSPARENT);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(mesh);
    p.add(egui::Shape::line(pts, Stroke::new(1.3, color)));
}

#[allow(clippy::too_many_arguments)]
fn big_chart(ui: &Ui, rect: Rect, data: &[f32], color: Color32, unit: Unit, f: bool, hover: Option<Pos2>, refresh_ms: u64) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(0x0E, 0x13, 0x1C));
    let plot = Rect::from_min_max(pos2(rect.left() + 64.0, rect.top() + 10.0), pos2(rect.right() - 12.0, rect.bottom() - 22.0));
    if data.len() < 2 {
        p.text(rect.center(), Align2::CENTER_CENTER, t("Collecting history…"), font(13.0), TEXT_FAINT);
        return;
    }
    let disp: Vec<f64> = data.iter().map(|v| unit.display_value(*v as f64, f)).collect();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for &v in &disp {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let pad = ((hi - lo) * 0.12).max(if unit == Unit::Percent { 2.0 } else { 0.5 });
    lo -= pad;
    hi += pad;
    if unit == Unit::Percent || matches!(unit, Unit::Watt | Unit::Rpm | Unit::MHz | Unit::MBps | Unit::Mbps) {
        lo = lo.max(0.0);
    }
    for i in 0..=4 {
        let t = i as f32 / 4.0;
        let y = plot.bottom() - t * plot.height();
        p.hline(plot.x_range(), y, Stroke::new(1.0, Color32::from_rgb(0x1C, 0x24, 0x33)));
        let v = lo + (hi - lo) * t as f64;
        // A range narrower than 4 units would repeat the same whole number: show a decimal then.
        let label = if (hi - lo) / 4.0 < 1.0 { unit.format(unit_back(v, unit, f), f) } else { unit.format_short(unit_back(v, unit, f), f) };
        p.text(pos2(plot.left() - 8.0, y), Align2::RIGHT_CENTER, label, font(11.0), TEXT_FAINT);
    }
    let n = disp.len();
    let step = plot.width() / (n - 1) as f32;
    let to_y = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    let pts: Vec<Pos2> = disp.iter().enumerate().map(|(i, &v)| pos2(plot.left() + i as f32 * step, to_y(v))).collect();
    let mut mesh = egui::Mesh::default();
    let fill = color.linear_multiply(0.18);
    for (i, pt) in pts.iter().enumerate() {
        mesh.colored_vertex(*pt, fill);
        mesh.colored_vertex(pos2(pt.x, plot.bottom()), Color32::TRANSPARENT);
        if i > 0 {
            let b = (i as u32) * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(mesh);
    p.add(egui::Shape::line(pts.clone(), Stroke::new(1.8, color)));
    let secs = (n as f64 - 1.0) * refresh_ms as f64 / 1000.0;
    p.text(pos2(plot.left(), plot.bottom() + 12.0), Align2::LEFT_CENTER, format!("−{}", fmt_dur(secs)), font(11.0), TEXT_FAINT);
    p.text(pos2(plot.right(), plot.bottom() + 12.0), Align2::RIGHT_CENTER, t("now"), font(11.0), TEXT_FAINT);
    if let Some(h) = hover {
        if plot.x_range().contains(h.x) {
            let i = (((h.x - plot.left()) / step).round() as usize).min(n - 1);
            let pt = pts[i];
            p.vline(pt.x, plot.y_range(), Stroke::new(1.0, TEXT_FAINT.linear_multiply(0.6)));
            p.circle_filled(pt, 4.0, color);
            let ago = (n - 1 - i) as f64 * refresh_ms as f64 / 1000.0;
            let label = format!("{}   ·   −{}", unit.format(unit_back(disp[i], unit, f), f), fmt_dur(ago));
            let galley = p.layout_no_wrap(label, font_sb(12.5), TEXT);
            let mut box_pos = pos2(pt.x + 10.0, plot.top() + 4.0);
            if box_pos.x + galley.size().x + 16.0 > plot.right() {
                box_pos.x = pt.x - galley.size().x - 26.0;
            }
            let r = Rect::from_min_size(box_pos, galley.size() + vec2(16.0, 10.0));
            p.rect_filled(r, CornerRadius::same(6), Color32::from_rgb(0x1E, 0x27, 0x38));
            p.galley(box_pos + vec2(8.0, 5.0), galley, TEXT);
        }
    }
}

/// Inverse of `Unit::display_value` so that labels can be formatted with `Unit::format`.
fn unit_back(display: f64, unit: Unit, f: bool) -> f64 {
    match unit {
        Unit::Celsius if f => (display - 32.0) * 5.0 / 9.0,
        _ => display,
    }
}

fn fmt_dur(secs: f64) -> String {
    if secs >= 3600.0 {
        format!("{:.1} h", secs / 3600.0)
    } else if secs >= 60.0 {
        format!("{:.0} min", secs / 60.0)
    } else {
        format!("{:.0} s", secs)
    }
}
