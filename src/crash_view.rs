//! Crash Watch window: incident list, verdict, events, final readings and charts.
//! Child module of `app`, so it can work with the app state directly.

use super::*;
use crate::crash::analysis::{Incident, IncidentKind, Severity};
use crate::crash::{self, report::local_time};

pub(super) fn sev_color(s: Severity) -> Color32 {
    match s {
        Severity::Critical => HOT,
        Severity::Warning => WARN,
        Severity::Info => Color32::from_rgb(0x60, 0xA5, 0xFA),
    }
}

fn sev_label(s: Severity) -> &'static str {
    t(match s {
        Severity::Critical => "CRITICAL",
        Severity::Warning => "WARNING",
        Severity::Info => "INFO",
    })
}

fn incident_icon(k: IncidentKind) -> &'static str {
    match k {
        IncidentKind::SystemCrash => ph::WARNING_OCTAGON,
        IncidentKind::UnexpectedShutdown => ph::POWER,
        IncidentKind::HardwareError => ph::CPU,
        IncidentKind::AppCrash => ph::BUG,
        IncidentKind::GpuReset => ph::GRAPHICS_CARD,
        IncidentKind::LowMemory => ph::MEMORY,
        IncidentKind::DMonitorCrash => ph::FIRST_AID,
    }
}

fn forward_fill(v: &[f32]) -> Vec<f32> {
    let first = v.iter().copied().find(|x| x.is_finite()).unwrap_or(0.0);
    let mut last = first;
    v.iter()
        .map(|x| {
            if x.is_finite() {
                last = *x;
            }
            last
        })
        .collect()
}

fn summary_text(inc: &Incident, fahrenheit: bool) -> String {
    let mut s = format!("{}\n{} · {}\n\n{}\n\n", inc.title, inc.kind.label(), local_time(inc.time_ms), inc.summary);
    s.push_str(t("Likely causes & observations:\n"));
    for f in &inc.findings {
        s.push_str(&format!("- [{}] {}: {}\n", sev_label(f.severity), f.title, f.detail));
    }
    if !inc.events.is_empty() {
        s.push_str(if cfg!(windows) { t("\nWindows events:\n") } else { t("\nSystem log events:\n") });
        for e in &inc.events {
            s.push_str(&format!("- {}  {}: {}\n", local_time(e.time_ms), e.source, e.text));
        }
    }
    if !inc.stats.is_empty() {
        s.push_str(t("\nFinal readings (last / max 30 s / max 5 min):\n"));
        for k in &inc.stats {
            let f = |v: Option<f32>| v.map(|x| k.unit.format(x as f64, fahrenheit)).unwrap_or("–".into());
            s.push_str(&format!("- {} › {}: {} / {} / {}\n", k.device, k.name, f(k.last), f(k.max_final), f(k.max)));
        }
    }
    s
}

impl DMonitorApp {
    /// Pick up new incidents from the sampler thread.
    pub(super) fn crash_poll(&mut self) {
        let cs = self.monitor.crash_state();
        let changed = cs.rev != self.crash_rev;
        if !self.crash_loaded || changed {
            self.crash_loaded = true;
            self.crash_rev = cs.rev;
            self.crash_list = crash::list();
            if changed && cs.rev > 0 {
                if let Some(l) = cs.latest.clone() {
                    if l.after_restart && self.cfg.crash_auto_open {
                        self.crash_open = true;
                        self.crash_sel = Some(l.id.clone());
                    }
                    let text = if l.after_restart { tr!("Previous session ended with a crash: {}", l.title) } else { tr!("Crash detected: {}", l.title) };
                    self.toast = Some(Toast { text, path: None, until: Instant::now() + Duration::from_secs(12), error: true, incident: Some(l.id), update: false });
                }
            }
        }
        self.crash_status = cs;
    }

    pub(super) fn crash_unseen(&self) -> usize {
        self.crash_list.iter().filter(|i| !i.seen).count()
    }

    /// Header button with an unseen-incident badge.
    pub(super) fn crash_button(&mut self, ui: &mut Ui) {
        let unseen = self.crash_unseen();
        let armed = self.crash_status.armed;
        let tip = tr!(
            "Crash Watch\n{}\n{} report(s){}",
            self.crash_status.status_text(),
            self.crash_list.len(),
            if unseen > 0 { tr!(", {} new", unseen) } else { String::new() }
        );
        let color = if unseen > 0 { HOT } else if armed { OK } else { TEXT_DIM };
        let b = egui::Button::new(RichText::new(ph::HEARTBEAT).size(17.0).color(color))
            .min_size(vec2(32.0, 30.0))
            .fill(if self.crash_open { ACCENT.linear_multiply(0.15) } else { ui.visuals().widgets.inactive.weak_bg_fill });
        let r = ui.add(b);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Crash Watch")));
        let r = r.on_hover_text(tip);
        if unseen > 0 {
            let c = pos2(r.rect.right() - 5.0, r.rect.top() + 5.0);
            ui.painter().circle_filled(c, 7.5, HOT);
            ui.painter().text(c, Align2::CENTER_CENTER, unseen.min(9).to_string(), font_sb(10.0), Color32::WHITE);
        }
        if r.clicked() {
            self.crash_open = !self.crash_open;
            if self.crash_open {
                self.crash_list = crash::list();
            }
        }
    }

    pub(super) fn crash_window(&mut self, ctx: &egui::Context) {
        if !self.crash_open {
            return;
        }
        let mut open = true;
        egui::Window::new(format!("{}  {}", ph::HEARTBEAT, t("Crash Watch")))
            .id(Id::unique("crash-watch-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([960.0, 660.0])
            .min_size([640.0, 360.0])
            .show(ctx, |ui| self.crash_ui(ui));
        self.crash_open = open;
    }

    fn crash_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let armed = self.crash_status.armed;
            ui.label(RichText::new(ph::CIRCLE).size(11.0).color(if armed { OK } else { TEXT_FAINT }));
            ui.label(RichText::new(self.crash_status.status_text()).size(12.5).color(TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(format!("{}  {}", ph::FOLDER_OPEN, t("Reports folder"))).clicked() {
                    let d = crash::dir().join("incidents");
                    let _ = std::fs::create_dir_all(&d);
                    platform::reveal_in_explorer(&d);
                }
                if ui.button(format!("{}  {}", ph::ARROWS_CLOCKWISE, t("Refresh"))).clicked() {
                    self.crash_list = crash::list();
                }
            });
        });
        ui.separator();

        if self.crash_list.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::SHIELD_CHECK).size(42.0).color(OK));
                ui.add_space(6.0);
                ui.label(RichText::new(t("No crashes recorded")).font(font_sb(16.0)));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(if cfg!(windows) {
                        t("DMonitor keeps a rolling 10-minute black box of every sensor and watches Windows for blue screens,\n\
                         unexpected shutdowns, app crashes, GPU driver resets and hardware errors. When something happens,\n\
                         a report with the cause and the final temperatures appears here.")
                    } else {
                        t("DMonitor keeps a rolling 10-minute black box of every sensor and watches the system log for kernel panics,\n\
                         unexpected shutdowns, app crashes, GPU driver resets and hardware errors. When something happens,\n\
                         a report with the cause and the final temperatures appears here.")
                    })
                    .size(12.5)
                    .color(TEXT_DIM),
                );
            });
            return;
        }

        if !self.crash_sel.as_ref().map(|s| self.crash_list.iter().any(|i| &i.id == s)).unwrap_or(false) {
            self.crash_sel = self.crash_list.first().map(|i| i.id.clone());
        }
        // Mark the open report as seen.
        if let Some(i) = self.crash_list.iter_mut().find(|i| Some(&i.id) == self.crash_sel.as_ref()) {
            if !i.seen {
                i.seen = true;
                crash::set_seen(i);
            }
        }

        let avail = ui.available_size();
        ui.horizontal_top(|ui| {
            // ---- list
            ui.vertical(|ui| {
                ui.set_width(280.0);
                egui::ScrollArea::vertical().id_salt("crash-list").max_height(avail.y).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(270.0);
                    let mut clicked = None;
                    for inc in &self.crash_list {
                        let sel = self.crash_sel.as_deref() == Some(inc.id.as_str());
                        let (rect, resp) = ui.allocate_exact_size(vec2(270.0, 54.0), Sense::click());
                        let p = ui.painter();
                        p.rect_filled(rect.shrink2(vec2(0.0, 2.0)), CornerRadius::same(8), if sel { ACCENT.linear_multiply(0.14) } else if resp.hovered() { HOVER } else { SURFACE });
                        let c = sev_color(inc.severity);
                        p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 2.0), vec2(3.0, rect.height() - 4.0)), CornerRadius::same(2), c);
                        p.text(pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, incident_icon(inc.kind), font(18.0), c);
                        let tr = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top()), pos2(rect.right() - 8.0, rect.bottom()));
                        let g = p.layout_no_wrap(inc.title.clone(), font_sb(13.0), TEXT);
                        p.with_clip_rect(tr).galley(pos2(tr.left(), rect.top() + 9.0), g, TEXT);
                        p.text(
                            pos2(tr.left(), rect.top() + 36.0),
                            Align2::LEFT_CENTER,
                            format!("{}  ·  {}", local_time(inc.time_ms), inc.kind.label()),
                            font(11.5),
                            TEXT_FAINT,
                        );
                        if !inc.seen {
                            p.circle_filled(pos2(rect.right() - 10.0, rect.top() + 12.0), 4.0, HOT);
                        }
                        if resp.clicked() {
                            clicked = Some(inc.id.clone());
                        }
                    }
                    if let Some(id) = clicked {
                        self.crash_sel = Some(id);
                    }
                });
            });
            ui.separator();
            // ---- details
            ui.vertical(|ui| {
                let Some(inc) = self.crash_list.iter().find(|i| Some(&i.id) == self.crash_sel.as_ref()).cloned() else { return };
                // A separate scroll state per incident, so every report opens at the top.
                egui::ScrollArea::vertical().id_salt(("crash-detail", inc.id.clone())).max_height(avail.y).auto_shrink([false, false]).show(ui, |ui| {
                    self.incident_details(ui, &inc);
                });
            });
        });
    }

    fn incident_details(&mut self, ui: &mut Ui, inc: &Incident) {
        let c = sev_color(inc.severity);
        ui.horizontal(|ui| {
            ui.label(RichText::new(incident_icon(inc.kind)).size(24.0).color(c));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&inc.title).font(font_sb(17.0)).color(TEXT));
                    Frame::NONE
                        .fill(c.linear_multiply(0.15))
                        .stroke(Stroke::new(1.0, c.linear_multiply(0.6)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(8, 1))
                        .show(ui, |ui| ui.label(RichText::new(sev_label(inc.severity)).font(font_sb(10.5)).color(c)));
                });
                ui.label(
                    RichText::new(format!(
                        "{}  ·  {}  ·  {}",
                        inc.kind.label(),
                        local_time(inc.time_ms),
                        if inc.after_restart { t("found after the restart") } else { t("detected live") }
                    ))
                    .size(12.0)
                    .color(TEXT_DIM),
                );
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new(format!("{}  {}", ph::FILE_HTML, t("Open report"))).color(Color32::from_rgb(0x04, 0x1B, 0x22)).font(font_sb(12.5))).fill(ACCENT)).clicked() {
                platform::open_path(&crash::report_path(&inc.id));
            }
            if ui.button(format!("{}  {}", ph::FOLDER_OPEN, t("Files"))).on_hover_text(t("report.html, incident.json and the recorded sensors.csv")).clicked() {
                platform::reveal_in_explorer(&crash::report_path(&inc.id));
            }
            if ui.button(format!("{}  {}", ph::COPY, t("Copy as text"))).clicked() {
                ui.ctx().copy_text(summary_text(inc, self.cfg.fahrenheit));
                self.toast(t("Report copied to clipboard"), None, false);
            }
            if ui.button(RichText::new(format!("{}  {}", ph::TRASH, t("Delete"))).color(HOT)).clicked() {
                crash::delete(&inc.id);
                self.crash_list = crash::list();
                self.crash_sel = None;
            }
        });
        ui.add_space(8.0);
        Frame::NONE.fill(SURFACE).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&inc.summary).size(13.5).color(TEXT));
        });

        section(ui, t("Likely causes & observations"));
        for f in &inc.findings {
            let fc = sev_color(f.severity);
            let resp = Frame::NONE
                .fill(Color32::from_rgb(0x13, 0x19, 0x24))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin { left: 14, right: 10, top: 6, bottom: 6 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&f.title).font(font_sb(13.0)).color(TEXT));
                    ui.label(RichText::new(&f.detail).size(12.5).color(TEXT_DIM));
                })
                .response;
            let r = resp.rect;
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), CornerRadius::same(2), fc);
            ui.add_space(3.0);
        }

        if !inc.events.is_empty() {
            section(ui, if cfg!(windows) { t("Windows events") } else { t("System log events") });
            egui::Grid::new(("crash-events", &inc.id)).num_columns(3).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                for e in &inc.events {
                    ui.label(RichText::new(local_time(e.time_ms)).size(12.0).color(TEXT_FAINT));
                    ui.label(RichText::new(&e.source).size(12.0).color(TEXT_DIM));
                    ui.add(egui::Label::new(RichText::new(&e.text).size(12.0)).wrap());
                    ui.end_row();
                }
            });
        }

        if !inc.stats.is_empty() {
            section(ui, t("Final sensor readings"));
            let f = |v: Option<f32>, u: Unit| v.map(|x| u.format(x as f64, self.cfg.fahrenheit)).unwrap_or_else(|| "–".into());
            egui::Grid::new(("crash-stats", &inc.id)).num_columns(5).striped(true).spacing(vec2(14.0, 3.0)).show(ui, |ui| {
                for h in ["SENSOR", "LAST", "MAX · 30 S", "MAX · 5 MIN", "AVG · 5 MIN"] {
                    ui.label(RichText::new(t(h)).font(font_sb(10.5)).color(TEXT_FAINT));
                }
                ui.end_row();
                for k in &inc.stats {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(kind_icon(k.kind)).size(12.0).color(kind_color(k.kind)));
                        ui.label(RichText::new(format!("{}  ›  {}", short_hw(&k.device), k.name)).size(12.5));
                    });
                    let hot = k.kind == SensorKind::Temperature && k.max_final.map(|v| v as f64 >= self.cfg.hot_temp).unwrap_or(false);
                    ui.label(RichText::new(f(k.last, k.unit)).font(font_sb(12.5)).color(if hot { HOT } else { TEXT }));
                    ui.label(RichText::new(f(k.max_final, k.unit)).size(12.5).color(TEXT_DIM));
                    ui.label(RichText::new(f(k.max, k.unit)).size(12.5).color(TEXT_DIM));
                    ui.label(RichText::new(f(k.avg, k.unit)).size(12.5).color(TEXT_DIM));
                    ui.end_row();
                }
            });
        }

        if !inc.series.is_empty() {
            section(ui, t("Last minutes before the event (right edge = event)"));
            let w = ui.available_width();
            let cw = ((w - 10.0) / 2.0).max(200.0);
            for pair in inc.series.chunks(2) {
                ui.horizontal(|ui| {
                    for se in pair {
                        ui.vertical(|ui| {
                            ui.set_width(cw);
                            ui.label(RichText::new(&se.label).size(12.0).color(TEXT_DIM));
                            let (rect, resp) = ui.allocate_exact_size(vec2(cw, 120.0), Sense::hover());
                            // The recorder writes a row every sample (once a second or slower), so
                            // the time axis comes from the recording's own span.
                            let step = match (inc.window_start_ms, inc.window_end_ms) {
                                (Some(a), Some(b)) if b > a && se.values.len() > 1 => ((b - a) as u64 / (se.values.len() as u64 - 1)).clamp(250, 60_000),
                                _ => 1000,
                            };
                            big_chart(ui, rect, &forward_fill(&se.values), kind_color(se.kind), se.unit, self.cfg.fahrenheit, resp.hover_pos(), step);
                            let p = ui.painter();
                            p.vline(rect.right() - 12.0, egui::Rangef::new(rect.top() + 8.0, rect.bottom() - 20.0), Stroke::new(1.5, HOT.linear_multiply(0.8)));
                        });
                    }
                });
                ui.add_space(6.0);
            }
        }
        ui.add_space(10.0);
    }

    pub(super) fn crash_settings(&mut self, ui: &mut Ui) {
        section(ui, t("Crash watch"));
        let before = (self.cfg.crash_watch, self.cfg.crash_watch_apps, self.cfg.crash_auto_open, self.cfg.crash_keep);
        ui.checkbox(&mut self.cfg.crash_watch, t("Record a black box of all sensors and detect crashes"));
        ui.add_enabled_ui(self.cfg.crash_watch, |ui| {
            ui.checkbox(&mut self.cfg.crash_watch_apps, t("Also watch app crashes, GPU driver resets and hardware errors live"));
            ui.checkbox(&mut self.cfg.crash_auto_open, t("Open Crash Watch automatically after a system crash"));
            ui.horizontal(|ui| {
                ui.label(t("Keep the last"));
                ui.add(egui::DragValue::new(&mut self.cfg.crash_keep).range(5..=200));
                ui.label(t("reports"));
            });
        });
        ui.label(RichText::new(self.crash_status.status_text()).size(11.0).color(TEXT_FAINT));
        if before != (self.cfg.crash_watch, self.cfg.crash_watch_apps, self.cfg.crash_auto_open, self.cfg.crash_keep) {
            if before.0 != self.cfg.crash_watch || before.1 != self.cfg.crash_watch_apps {
                self.toast(t("Crash watch changes apply after restarting DMonitor"), None, false);
            }
            self.mark_dirty();
        }
    }
}
