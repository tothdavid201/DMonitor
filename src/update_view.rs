//! Update UI: background polling, header button, update window and the settings section.

use super::*;
use crate::update::{self, State};

fn state_key(s: &State) -> String {
    match s {
        State::Idle => "idle".into(),
        State::Checking => "checking".into(),
        State::UpToDate => "uptodate".into(),
        State::Available(r) => format!("available:{}", r.version),
        State::Downloading(r, _) => format!("downloading:{}", r.version),
        State::Installed(r) => format!("installed:{}", r.version),
        State::Failed(e) => format!("failed:{}", e),
    }
}

/// GitHub release notes are Markdown; show them as tidy plain text.
fn pretty_notes(md: &str) -> String {
    md.lines()
        .map(|l| {
            let t = l.trim_end().replace("**", "").replace('`', "");
            let s = t.trim_start();
            if let Some(rest) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
                format!("{}•  {}", &t[..t.len() - s.len()], rest)
            } else {
                s.trim_start_matches('#').trim_start().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl DMonitorApp {
    fn update_hidden(&self, version: &str) -> bool {
        self.cfg.skip_version.as_deref() == Some(version)
    }

    /// Every frame: periodic check, notifications, restart after a successful install.
    pub(super) fn update_poll(&mut self, ctx: &egui::Context) {
        if self.cfg.check_updates {
            if self.started.elapsed() > Duration::from_secs(4) {
                let due = self.update_checked.map(|t| t.elapsed() > Duration::from_secs(24 * 3600)).unwrap_or(true);
                if due {
                    self.update_checked = Some(Instant::now());
                    self.updater.check();
                }
            } else if self.update_checked.is_none() {
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        let st = self.updater.state();
        let key = state_key(&st);
        if key == self.update_seen {
            return;
        }
        self.update_seen = key;
        match st {
            State::Available(r) => {
                if !self.update_hidden(&r.version) || self.update_manual {
                    self.toast = Some(Toast {
                        text: tr!("DMonitor {} is available", r.version),
                        path: None,
                        until: Instant::now() + Duration::from_secs(12),
                        error: false,
                        incident: None,
                        update: true,
                    });
                }
                self.update_manual = false;
            }
            State::UpToDate if self.update_manual => {
                self.update_manual = false;
                self.toast(tr!("DMonitor {} is the latest version", update::CURRENT), None, false);
            }
            State::Failed(e) => {
                // The update window shows the error itself; either way the manual check is over
                // (left set, the next automatic check would toast as if asked for).
                if self.update_manual && !self.update_open {
                    self.toast(tr!("Update check failed: {}", e), None, true);
                }
                self.update_manual = false;
            }
            State::Installed(r) => {
                self.cfg.save();
                if update::restart_into_new() {
                    self.quit(ctx);
                } else {
                    self.toast(tr!("DMonitor {} installed. Restart the app to use it.", r.version), None, false);
                }
            }
            _ => {}
        }
    }

    /// Green "Update" button in the header while a new version is waiting.
    pub(super) fn update_button(&mut self, ui: &mut Ui) {
        let (label, tip) = match self.updater.state() {
            State::Available(r) if !self.update_hidden(&r.version) => {
                (format!("{}  {}", ph::ARROW_CIRCLE_UP, t("Update")), tr!("DMonitor {} is available (you have {})", r.version, update::CURRENT))
            }
            State::Downloading(r, p) => (format!("{}  {:.0}%", ph::DOWNLOAD_SIMPLE, p * 100.0), tr!("Downloading DMonitor {}", r.version)),
            _ => return,
        };
        let b = egui::Button::new(RichText::new(label).color(Color32::from_rgb(0x04, 0x1B, 0x12)).font(font_sb(13.0)))
            .fill(OK)
            .stroke(Stroke::NONE)
            .min_size(vec2(0.0, 30.0));
        if ui.add(b).on_hover_text(tip).clicked() {
            self.update_open = true;
        }
    }

    pub(super) fn update_window(&mut self, ctx: &egui::Context) {
        if !self.update_open {
            return;
        }
        let mut open = true;
        egui::Window::new(format!("{}  {}", ph::ARROW_CIRCLE_UP, t("DMonitor update")))
            .id(Id::unique("update-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([520.0, 420.0])
            .min_size([420.0, 240.0])
            .show(ctx, |ui| self.update_ui(ui));
        self.update_open &= open;
    }

    fn update_ui(&mut self, ui: &mut Ui) {
        let st = self.updater.state();
        let rel = match &st {
            State::Available(r) | State::Downloading(r, _) | State::Installed(r) => Some(r.clone()),
            _ => None,
        };
        match &rel {
            Some(r) => {
                ui.label(RichText::new(format!("DMonitor {}", r.version)).font(font_sb(18.0)).color(TEXT));
                let released = if r.published.is_empty() { String::new() } else { format!("  ·  {}", tr!("released {}", r.published)) };
                ui.label(RichText::new(format!("{}{}", tr!("You have {}", update::CURRENT), released)).size(12.0).color(TEXT_DIM));
                ui.add_space(8.0);
                let notes = if r.notes.trim().is_empty() { t("No release notes.").to_string() } else { pretty_notes(&r.notes) };
                let h = (ui.available_height() - 64.0).max(60.0);
                Frame::NONE.fill(SURFACE).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(notes).size(12.5).color(TEXT)).wrap());
                    });
                });
            }
            None => {
                let (icon, color, text) = match &st {
                    State::Checking => (ph::ARROWS_CLOCKWISE, TEXT_DIM, t("Checking GitHub for a new version…").to_string()),
                    State::Failed(e) => (ph::WARNING, HOT, e.clone()),
                    State::UpToDate => (ph::SEAL_CHECK, OK, tr!("DMonitor {} is the latest version.", update::CURRENT)),
                    _ => (ph::ARROW_CIRCLE_UP, TEXT_DIM, tr!("You have DMonitor {}.", update::CURRENT)),
                };
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon).size(22.0).color(color));
                    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(TEXT)).wrap());
                });
            }
        }
        ui.add_space(10.0);
        match &st {
            State::Downloading(_, p) => {
                ui.add(egui::ProgressBar::new(*p).show_percentage().animate(true));
            }
            State::Installed(_) => {
                ui.label(RichText::new(format!("{}  {}", ph::CHECK_CIRCLE, t("Installed, restarting…"))).color(OK));
            }
            _ => {}
        }
        ui.horizontal(|ui| {
            if let (Some(r), State::Available(_)) = (&rel, &st) {
                let b = egui::Button::new(
                    RichText::new(format!("{}  {}", ph::DOWNLOAD_SIMPLE, t("Install & restart"))).color(Color32::from_rgb(0x04, 0x1B, 0x22)).font(font_sb(13.0)),
                )
                .fill(ACCENT)
                .stroke(Stroke::NONE)
                .min_size(vec2(0.0, 30.0));
                if ui.add(b).on_hover_text(t("Downloads the new DMonitor.exe from GitHub, verifies it and replaces this one")).clicked() {
                    self.updater.install(r.clone());
                }
                if ui.button(t("Skip this version")).clicked() {
                    self.cfg.skip_version = Some(r.version.clone());
                    self.mark_dirty();
                    self.update_open = false;
                }
            }
            if matches!(st, State::Failed(_) | State::UpToDate | State::Idle) && ui.button(format!("{}  {}", ph::ARROWS_CLOCKWISE, t("Check again"))).clicked() {
                self.update_manual = true;
                self.update_checked = Some(Instant::now());
                self.updater.check();
            }
            let url = rel.as_ref().map(|r| r.url.clone()).filter(|u| !u.is_empty()).unwrap_or_else(update::releases_page);
            if ui.button(format!("{}  {}", ph::ARROW_SQUARE_OUT, t("Release page"))).clicked() {
                platform::open_path(std::path::Path::new(&url));
            }
        });
    }

    pub(super) fn update_settings(&mut self, ui: &mut Ui) {
        section(ui, t("Updates"));
        let before = self.cfg.check_updates;
        ui.checkbox(&mut self.cfg.check_updates, t("Check for updates automatically"))
            .on_hover_text(t("One request to api.github.com at start and once a day. Nothing about your PC is sent."));
        if before != self.cfg.check_updates {
            self.mark_dirty();
        }
        let st = self.updater.state();
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.updater.busy(), egui::Button::new(format!("{}  {}", ph::ARROWS_CLOCKWISE, t("Check now")))).clicked() {
                self.update_manual = true;
                self.update_checked = Some(Instant::now());
                self.updater.check();
            }
            let (txt, col) = match &st {
                State::Idle => (tr!("Version {}", update::CURRENT), TEXT_DIM),
                State::Checking => (t("Checking…").to_string(), TEXT_DIM),
                State::UpToDate => (tr!("Version {} is the latest", update::CURRENT), OK),
                State::Available(r) => (tr!("Version {} is available", r.version), OK),
                State::Downloading(r, p) => (tr!("Downloading {}… {}%", r.version, format!("{:.0}", p * 100.0)), TEXT_DIM),
                State::Installed(r) => (tr!("{} installed", r.version), OK),
                State::Failed(e) => (e.clone(), WARN),
            };
            ui.add(egui::Label::new(RichText::new(txt).size(12.0).color(col)).wrap());
            if matches!(st, State::Available(_)) && ui.link(t("Details")).clicked() {
                self.update_open = true;
            }
        });
        if let Some(v) = self.cfg.skip_version.clone() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Skipping version {}", v)).size(11.5).color(TEXT_FAINT));
                if ui.small_button(t("Undo")).clicked() {
                    self.cfg.skip_version = None;
                    self.mark_dirty();
                }
            });
        }
    }
}
