//! Sensor values in the tray, as small tiles with the value on a colored square: one icon per
//! sensor in the Windows notification area and the Linux system tray (StatusNotifierItem),
//! one item showing every tile side by side in the macOS menu bar.
//!
//! Everything here runs on the UI thread, from `App::logic`, which eframe keeps calling while
//! the window is minimized or hidden (the sampler asks for a repaint after every sample).

use crate::i18n::t;
use std::sync::mpsc::{channel, Receiver};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// One sensor to show, already formatted and colored by the app.
#[derive(Clone, PartialEq)]
pub struct Entry {
    /// Sensor id (also the key in `Config::tray`).
    pub id: String,
    /// Tile text: "58", "100", "8.8".
    pub value: String,
    /// Hover text: "Apple M2 Pro · SoC (Max): 51.9 °C".
    pub tooltip: String,
    /// Sensor name for the menu ("SoC (Max)").
    pub name: String,
    /// Tile and text color.
    pub bg: [u8; 3],
    pub fg: [u8; 3],
}

pub enum Action {
    Show,
    Remove(String),
    Quit,
}

enum Event {
    Click,
    Menu(String),
}

const SHOW: &str = "dm-show";
const QUIT: &str = "dm-quit";
const REMOVE: &str = "dm-remove:";

pub fn show_label() -> &'static str {
    if cfg!(target_os = "macos") {
        t("Show in menu bar")
    } else {
        t("Show in tray")
    }
}

pub fn remove_label() -> &'static str {
    if cfg!(target_os = "macos") {
        t("Remove from menu bar")
    } else {
        t("Remove from tray")
    }
}

/// Tile size in physical pixels for a display scale (`pixels_per_point`): what the tray
/// draws, so the digits stay sharp. Windows: 16 pt icons. Linux: hosts draw 22-24 pt and
/// scale down well. macOS: the tile height in the 24 pt menu bar.
pub fn icon_px(pixels_per_point: f32) -> u32 {
    let pt = if cfg!(windows) {
        16.0
    } else if cfg!(target_os = "macos") {
        18.0
    } else {
        32.0
    };
    ((pt * pixels_per_point).round() as u32).clamp(16, 64)
}

struct Shown {
    /// Everything the icon was last drawn from (on macOS: all entries).
    entries: Vec<Entry>,
    icon: TrayIcon,
    /// Language and icon size the icon was drawn for.
    style: (crate::i18n::Lang, u32),
}

pub struct Tray {
    rx: Receiver<Event>,
    shown: Vec<Shown>,
    /// The DMonitor logo, for "keep running in the tray" while no sensor is pinned.
    app_icon: Option<(TrayIcon, (crate::i18n::Lang, u32))>,
    font: Option<ab_glyph::FontArc>,
    pub error: Option<String>,
    /// After a failed create (no tray host, no D-Bus session), wait before trying again.
    retry_at: Option<std::time::Instant>,
}

impl Tray {
    pub fn new(ctx: &eframe::egui::Context) -> Self {
        let (tx, rx) = channel();
        let (c, tx2) = (ctx.clone(), tx.clone());
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let _ = tx2.send(Event::Click);
                c.request_repaint();
            }
        }));
        let c = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = tx.send(Event::Menu(e.id.0));
            c.request_repaint();
        })));
        Self { rx, shown: Vec::new(), app_icon: None, font: None, error: None, retry_at: None }
    }

    /// Some icon is in the tray (so a hidden window can be brought back from it).
    pub fn active(&self) -> bool {
        !self.shown.is_empty() || self.app_icon.is_some()
    }

    /// Bring the icons in line with `entries` and return what the user clicked.
    /// `icon_px` comes from [`icon_px`]. With `app_icon`, the DMonitor logo stands in the tray
    /// while no sensor is pinned.
    pub fn update(&mut self, entries: Vec<Entry>, icon_px: u32, app_icon: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Click => actions.push(Action::Show),
                Event::Menu(id) if id == SHOW => actions.push(Action::Show),
                Event::Menu(id) if id == QUIT => actions.push(Action::Quit),
                Event::Menu(id) => {
                    if let Some(s) = id.strip_prefix(REMOVE) {
                        actions.push(Action::Remove(s.to_string()));
                    }
                }
            }
        }
        if !entries.is_empty() && self.font.is_none() {
            self.font = load_font();
            if self.font.is_none() {
                self.error = Some("no usable font".into());
            }
        }
        let logo = app_icon && entries.is_empty();
        self.sync(entries, icon_px);
        self.sync_app_icon(logo, icon_px);
        actions
    }

    fn sync_app_icon(&mut self, want: bool, icon_px: u32) {
        if !want {
            self.app_icon = None;
            return;
        }
        let style = (crate::i18n::get(), icon_px);
        if let Some((icon, old)) = self.app_icon.as_mut() {
            if old.1 != icon_px {
                if let Some(i) = logo_icon(icon_px) {
                    let _ = icon.set_icon(Some(i));
                }
            }
            if old.0 != style.0 {
                icon.set_menu(Some(Box::new(menu(&[]))));
                let _ = icon.set_tooltip(Some("DMonitor"));
            }
            *old = style;
            return;
        }
        if !self.may_create() {
            return;
        }
        let Some(logo) = logo_icon(icon_px) else { return };
        let built = TrayIconBuilder::new()
            .with_id("dm:app")
            .with_icon(logo)
            .with_tooltip("DMonitor")
            .with_menu(Box::new(menu(&[])))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build();
        if let Some(icon) = self.created(built) {
            #[cfg(windows)]
            allow_clicks_when_elevated(&icon);
            self.app_icon = Some((icon, style));
        }
    }

    fn may_create(&self) -> bool {
        self.retry_at.is_none_or(|t| std::time::Instant::now() >= t)
    }

    fn created(&mut self, result: Result<TrayIcon, tray_icon::Error>) -> Option<TrayIcon> {
        match result {
            Ok(icon) => {
                self.error = None;
                self.retry_at = None;
                Some(icon)
            }
            Err(err) => {
                self.error = Some(err.to_string());
                self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
                None
            }
        }
    }

    /// Windows, Linux: one icon per sensor.
    #[cfg(not(target_os = "macos"))]
    fn sync(&mut self, entries: Vec<Entry>, icon_px: u32) {
        let lang = crate::i18n::get();
        // Dropping a TrayIcon removes it. Icons that stay keep their place (and their Windows
        // id, which is what "show on the taskbar" is remembered by).
        self.shown.retain(|s| entries.iter().any(|e| e.id == s.entries[0].id));
        for e in entries {
            let style = (lang, icon_px);
            let font = self.font.clone();
            match self.shown.iter_mut().find(|s| s.entries[0].id == e.id) {
                Some(s) => {
                    let old = &s.entries[0];
                    if old.value != e.value || old.bg != e.bg || old.fg != e.fg || s.style != style {
                        if let Some(icon) = font.as_ref().and_then(|f| tile_icon(f, &e, icon_px)) {
                            let _ = s.icon.set_icon(Some(icon));
                        }
                    }
                    if old.tooltip != e.tooltip {
                        let _ = s.icon.set_tooltip(Some(&e.tooltip));
                    }
                    if old.name != e.name || s.style.0 != lang {
                        s.icon.set_menu(Some(Box::new(menu(std::slice::from_ref(&e)))));
                    }
                    s.entries = vec![e];
                    s.style = style;
                }
                None => {
                    if !self.may_create() {
                        continue;
                    }
                    let Some(icon) = font.as_ref().and_then(|f| tile_icon(f, &e, icon_px)) else { continue };
                    let built = TrayIconBuilder::new()
                        .with_id(format!("dm:{}", e.id))
                        .with_icon(icon)
                        .with_tooltip(&e.tooltip)
                        .with_menu(Box::new(menu(std::slice::from_ref(&e))))
                        .with_menu_on_left_click(false)
                        .build();
                    if let Some(icon) = self.created(built) {
                        #[cfg(windows)]
                        allow_clicks_when_elevated(&icon);
                        self.shown.push(Shown { entries: vec![e], icon, style });
                    }
                }
            }
        }
    }

    /// macOS: one menu bar item showing every tile side by side.
    #[cfg(target_os = "macos")]
    fn sync(&mut self, entries: Vec<Entry>, icon_px: u32) {
        let lang = crate::i18n::get();
        let style = (lang, icon_px);
        if entries.is_empty() {
            self.shown.clear();
            return;
        }
        let tooltip = entries.iter().map(|e| e.tooltip.as_str()).collect::<Vec<_>>().join("\n");
        let scale = icon_px as f64 / 18.0;
        let font = self.font.clone();
        let image = || font.as_ref().and_then(|f| strip_icon(f, &entries, icon_px, scale));
        if let Some(s) = self.shown.first_mut() {
            let looks = |a: &Entry, b: &Entry| a.value == b.value && a.bg == b.bg && a.fg == b.fg;
            let same_look = s.entries.len() == entries.len() && s.entries.iter().zip(&entries).all(|(a, b)| looks(a, b));
            if !same_look || s.style != style {
                if let Some(icon) = image() {
                    let _ = s.icon.set_icon(Some(icon));
                }
            }
            // Only when it changed: this runs every frame.
            let same_tip = s.entries.len() == entries.len() && s.entries.iter().zip(&entries).all(|(a, b)| a.tooltip == b.tooltip);
            if !same_tip {
                let _ = s.icon.set_tooltip(Some(&tooltip));
            }
            let same_menu = s.entries.len() == entries.len() && s.entries.iter().zip(&entries).all(|(a, b)| a.id == b.id && a.name == b.name);
            if !same_menu || s.style.0 != lang {
                s.icon.set_menu(Some(Box::new(menu(&entries))));
            }
            s.entries = entries;
            s.style = style;
            return;
        }
        if !self.may_create() {
            return;
        }
        let Some(icon) = image() else { return };
        let built = TrayIconBuilder::new().with_id("dm:menubar").with_icon(icon).with_tooltip(&tooltip).with_menu(Box::new(menu(&entries))).build();
        if let Some(icon) = self.created(built) {
            self.shown.push(Shown { entries, icon, style });
        }
    }
}

/// DMonitor runs elevated by default (for PawnIO), and UIPI drops messages that Explorer
/// (not elevated) posts to an elevated window, which would leave the icon deaf to clicks.
#[cfg(windows)]
fn allow_clicks_when_elevated(icon: &TrayIcon) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, MSGFLT_ALLOW};
    const TRAY_CALLBACK: u32 = 6002; // tray-icon's WM_USER_TRAYICON
    unsafe {
        let _ = ChangeWindowMessageFilterEx(HWND(icon.window_handle()), TRAY_CALLBACK, MSGFLT_ALLOW, None);
    }
}

/// Right-click menu (Windows, Linux) or click menu (macOS).
fn menu(entries: &[Entry]) -> Menu {
    let m = Menu::new();
    let _ = m.append(&MenuItem::with_id(SHOW, t("Open DMonitor"), true, None));
    let _ = m.append(&PredefinedMenuItem::separator());
    for e in entries {
        let _ = m.append(&MenuItem::with_id(format!("{}{}", REMOVE, e.id), format!("{}: {}", remove_label(), e.name), true, None));
    }
    if !entries.is_empty() {
        let _ = m.append(&PredefinedMenuItem::separator());
    }
    let _ = m.append(&MenuItem::with_id(QUIT, t("Quit DMonitor"), true, None));
    m
}

/// Bold faces read best at 16 px; the UI's semibold and regular faces are the fallback.
#[cfg(windows)]
const BOLD: &[&str] = &[r"C:\Windows\Fonts\segoeuib.ttf", r"C:\Windows\Fonts\arialbd.ttf"];
#[cfg(target_os = "macos")]
const BOLD: &[&str] = &["/System/Library/Fonts/Supplemental/Arial Bold.ttf", "/Library/Fonts/Arial Bold.ttf"];
#[cfg(all(unix, not(target_os = "macos")))]
const BOLD: &[&str] = &[
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
];

fn load_font() -> Option<ab_glyph::FontArc> {
    let sys = crate::fonts::paths();
    let read = |p: &Option<std::path::PathBuf>| crate::fonts::read(p).and_then(|b| ab_glyph::FontArc::try_from_vec(b).ok());
    let bold = BOLD.iter().find_map(|p| std::fs::read(p).ok().and_then(|b| ab_glyph::FontArc::try_from_vec(b).ok()));
    bold.or_else(|| read(&sys.semibold)).or_else(|| read(&sys.regular)).or_else(|| {
        let defs = eframe::egui::FontDefinitions::default();
        let fd = defs.font_data.get("Ubuntu-Light")?;
        let bytes: &[u8] = (*fd.font).as_ref();
        ab_glyph::FontArc::try_from_vec(bytes.to_vec()).ok()
    })
}

/// The app's own logo at tray size.
fn logo_icon(size: u32) -> Option<tray_icon::Icon> {
    let size = size.clamp(16, 64);
    let rgba = crate::logo::rgba(&crate::logo::render(size, true));
    #[cfg(target_os = "macos")]
    return tray_icon::Icon::from_rgba_with_scale(rgba, size, size, (size as f64 / 18.0).clamp(1.0, 4.0)).ok();
    #[cfg(not(target_os = "macos"))]
    tray_icon::Icon::from_rgba(rgba, size, size).ok()
}

#[cfg(not(target_os = "macos"))]
fn tile_icon(font: &ab_glyph::FontArc, e: &Entry, size: u32) -> Option<tray_icon::Icon> {
    tray_icon::Icon::from_rgba(tile_rgba(font, &e.value, e.bg, e.fg, size)?, size, size).ok()
}

/// The tiles side by side, a sixth of a tile apart, as one image `size` pixels tall.
#[cfg(any(target_os = "macos", test))]
fn strip_rgba(font: &ab_glyph::FontArc, entries: &[Entry], size: u32) -> Option<(Vec<u8>, u32)> {
    let size = size.clamp(16, 64);
    let gap = (size / 6).max(2);
    let n = entries.len() as u32;
    let w = n * size + n.saturating_sub(1) * gap;
    let mut out = vec![0u8; (w * size * 4) as usize];
    for (i, e) in entries.iter().enumerate() {
        let tile = tile_rgba(font, &e.value, e.bg, e.fg, size)?;
        let x0 = i as u32 * (size + gap);
        for y in 0..size {
            let src = (y * size * 4) as usize;
            let dst = ((y * w + x0) * 4) as usize;
            out[dst..dst + (size * 4) as usize].copy_from_slice(&tile[src..src + (size * 4) as usize]);
        }
    }
    Some((out, w))
}

#[cfg(target_os = "macos")]
fn strip_icon(font: &ab_glyph::FontArc, entries: &[Entry], size: u32, scale: f64) -> Option<tray_icon::Icon> {
    let (rgba, w) = strip_rgba(font, entries, size)?;
    tray_icon::Icon::from_rgba_with_scale(rgba, w, size.clamp(16, 64), scale.clamp(1.0, 4.0)).ok()
}

/// The value as large as it fits, in `fg`, on a rounded `bg` square.
fn tile_rgba(font: &ab_glyph::FontArc, text: &str, bg: [u8; 3], fg: [u8; 3], size: u32) -> Option<Vec<u8>> {
    use ab_glyph::{point, Font, PxScale, ScaleFont};
    let size = size.clamp(16, 64);
    let s = size as f32;
    let mut pm = tiny_skia::Pixmap::new(size, size)?;
    crate::snapshot::fill_round(&mut pm, 0.0, 0.0, s, s, (s * 0.22).round(), [bg[0], bg[1], bg[2], 0xFF], None);

    // Glyph boxes at 100 px, then scaled so the ink fills the tile without touching its edge.
    // Long values ("100", "8.8") may be squeezed sideways (down to 72 %) to stay tall.
    let layout = |scale: PxScale| {
        let sf = font.as_scaled(scale);
        let mut caret = 0.0;
        let mut prev = None;
        let mut glyphs = Vec::new();
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                caret += sf.kern(p, id);
            }
            glyphs.push(id.with_scale_and_position(scale, point(caret, 0.0)));
            caret += sf.h_advance(id);
            prev = Some(id);
        }
        let mut b: Option<ab_glyph::Rect> = None;
        let outlined: Vec<_> = glyphs.into_iter().filter_map(|g| font.outline_glyph(g)).collect();
        for o in &outlined {
            let r = o.px_bounds();
            b = Some(match b {
                Some(a) => ab_glyph::Rect { min: point(a.min.x.min(r.min.x), a.min.y.min(r.min.y)), max: point(a.max.x.max(r.max.x), a.max.y.max(r.max.y)) },
                None => r,
            });
        }
        (outlined, b)
    };
    let (_, b100) = layout(PxScale::from(100.0));
    let b100 = b100?;
    // Height comes from a digit, so "–" or "." stay digit-sized instead of being blown up.
    let digit = font.outline_glyph(font.glyph_id('0').with_scale(100.0)).map(|o| o.px_bounds().height()).unwrap_or(b100.height());
    let pad = (s * 0.08).max(1.5);
    let (room_w, room_h) = (s - 2.0 * pad, s * 0.62);
    let ky = (room_h / digit.max(b100.height())).min(room_w / (b100.width() * 0.72)) * 100.0;
    let kx = ky.min(room_w / b100.width() * 100.0);
    let (outlined, b) = layout(PxScale { x: kx, y: ky });
    let b = b?;
    let dx = ((s - b.width()) / 2.0 - b.min.x).round();
    let dy = ((s - b.height()) / 2.0 - b.min.y).round();
    let w = size as i32;
    let data = pm.data_mut();
    for o in &outlined {
        let r = o.px_bounds();
        o.draw(|gx, gy, cov| {
            let (x, y) = (r.min.x as i32 + gx as i32 + dx as i32, r.min.y as i32 + gy as i32 + dy as i32);
            if x < 0 || y < 0 || x >= w || y >= w || cov <= 0.0 {
                return;
            }
            let i = ((y * w + x) * 4) as usize;
            let a = cov.min(1.0);
            for k in 0..3 {
                data[i + k] = (fg[k] as f32 * a + data[i + k] as f32 * (1.0 - a)).round() as u8;
            }
        });
    }
    // tiny-skia stores premultiplied color; tray icons take straight RGBA.
    Some(
        pm.pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digits are drawn, stay inside the tile and sit in its middle.
    #[test]
    fn tile_text_is_centred() {
        let Some(font) = load_font() else { return };
        for (text, size) in [("58", 16u32), ("100", 24), ("8.8", 32), ("7", 20)] {
            let px = tile_rgba(&font, text, [0, 0, 0], [255, 255, 255], size).expect("tile");
            assert_eq!(px.len(), (size * size * 4) as usize);
            let (mut n, mut x0, mut x1, mut y0, mut y1) = (0, size, 0, size, 0);
            for y in 0..size {
                for x in 0..size {
                    let i = ((y * size + x) * 4) as usize;
                    if px[i] > 128 {
                        n += 1;
                        (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
                    }
                }
            }
            assert!(n > 0, "{} at {}: no ink", text, size);
            let c = (size as f32 - 1.0) / 2.0;
            let (bx, by) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
            assert!((bx - c).abs() <= 1.0 && (by - c).abs() <= 1.0, "{} at {}: ink box centre {:.1},{:.1}", text, size, bx, by);
            assert!(x0 >= 1 && x1 <= size - 2, "{} at {}: touches the edge", text, size);
            assert!((y1 - y0 + 1) as f32 >= size as f32 * 0.45, "{} at {}: too small", text, size);
        }
    }

    /// The macOS strip puts each tile in its own slot with transparent gaps between them.
    #[test]
    fn strip_lays_tiles_side_by_side() {
        let Some(font) = load_font() else { return };
        let e = |v: &str, bg: [u8; 3]| Entry { id: v.into(), value: v.into(), tooltip: String::new(), name: String::new(), bg, fg: [0, 0, 0] };
        let size = 36;
        let (px, w) = strip_rgba(&font, &[e("58", [255, 0, 0]), e("41", [0, 0, 255])], size).expect("strip");
        let gap = size / 6;
        assert_eq!(w, 2 * size + gap);
        let at = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(at(size / 2, 2)[..3], [255, 0, 0]); // first tile, above the digits
        assert_eq!(at(size + gap / 2, size / 2)[3], 0); // the gap is transparent
        assert_eq!(at(size + gap + size / 2, 2)[..3], [0, 0, 255]); // second tile
    }
}
