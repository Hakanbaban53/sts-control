//! Settings and System pages. Two columns on a wide screen, one on a phone.

use crate::app::{Page, StsApp};
use crate::machine::log_lines;
use crate::shell::Form;
use crate::theme::*;
use crate::widgets::{self as w, Btn, Field, H_MD, H_SM, Tone, ic};
use egui::{Align2, FontId, Frame, Margin, RichText, Sense, Ui, pos2, vec2};
use sts_core::backup::same;
use sts_core::estimate::{human, length};
use sts_core::grbl::{setting_groups, setting_info};
use sts_core::remote::net_rows;
use sts_core::rules::Act;
use sts_core::settings::Theme;
use sts_core::shop::{Counters, CutRow};
use sts_core::{Lang, Update, applog, t};

fn page(ui: &mut Ui, pal: &Palette, form: Form, id: Page, title: &str, sub: &str, body: impl FnOnce(&mut Ui, bool)) {
    let compact = matches!(form, Form::Phone | Form::PhoneWide);
    egui::CentralPanel::no_frame().frame(Frame::new().fill(pal.bg)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
            let side = if compact { 12.0 } else { 18.0 };
            let avail = ui.available_width();
            let wdt = (avail - 2.0 * side).min(1080.0);
            let pad = ((avail - wdt) / 2.0).floor();
            let top = ui.cursor().min;
            let area = egui::Rect::from_min_size(top + vec2(pad, 12.0), vec2(wdt, ui.available_height()));
            // Centred column
            ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                ui.set_width(wdt);
                ui.label(RichText::new(title).font(bold(if compact { 22.0 } else { 26.0 })));
                ui.add_space(-4.0);
                ui.label(RichText::new(sub).color(pal.muted));
                ui.add_space(8.0);
                body(ui, wdt >= 740.0);
                ui.add_space(16.0);
            });
        });
    });
}

impl StsApp {
    pub fn settings_page(&mut self, ui: &mut Ui, form: Form) {
        let pal = self.pal;
        page(ui, &pal, form, Page::Settings, t!("Settings"), t!("Cutting preferences are stored on this device, machine settings on the board."), |ui, wide| {
            if wide {
                w::two_cols(ui, 14.0, |l, r| {
                    self.cut_settings(l);
                    self.chart_card(l);
                    self.machine_settings(r);
                });
            } else {
                self.cut_settings(ui);
                self.chart_card(ui);
                self.machine_settings(ui);
            }
        });
    }

    fn cut_settings(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let before = (self.desk.set.pierce_s, self.desk.set.feed, self.desk.set.mark_cut);
        w::card_with(ui, &pal, ic::FIRE, t!("Cut"), self.store_tag(Act::Prefs), |ui| {
            self.only_if(ui, Act::Prefs);
            const W: f32 = 118.0;
            w::list(ui, |ui| {
                w::row(ui, &pal, t!("Pierce delay"), &t!("After the torch lights, before moving, at most {} s", sts_core::job::MAX_PIERCE_S), |ui| {
                    w::num(ui, &pal, &mut self.desk.set.pierce_s, 0.0..=sts_core::job::MAX_PIERCE_S, 0.05, t!(" s"), W)
                });
                w::row(ui, &pal, t!("Cutting speed"), t!("Used when the file gives no speed"), |ui| {
                    w::num(ui, &pal, &mut self.desk.set.feed, 50.0..=sts_core::estimate::MAX_RATE, 10.0, t!(" mm/min"), W)
                });
                w::row(ui, &pal, t!("Jog speed"), "", |ui| w::num(ui, &pal, &mut self.desk.set.jog_feed, 50.0..=sts_core::estimate::MAX_RATE, 10.0, t!(" mm/min"), W));
                w::row(ui, &pal, t!("Frame margin"), t!("The frame runs this far outside the part"), |ui| w::num(ui, &pal, &mut self.desk.set.frame_margin, 0.0..=50.0, 0.5, " mm", W));
                // The place along the path of the job that runs counts the marking or not
                ui.add_enabled_ui(self.desk.can(Act::Plan), |ui| w::switch_row(ui, &pal, &mut self.desk.set.mark_cut, t!("Cut the marking with the torch"), t!("When off, marking paths are skipped")));
            });
        });
        if before != (self.desk.set.pierce_s, self.desk.set.feed, self.desk.set.mark_cut) {
            self.desk.rebuild();
        }
    }

    fn chart_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mut remove = None;
        let mut apply = None;
        w::card_titled(ui, &pal, ic::TABLE, t!("Cut chart"), |ui| {
            self.only_if(ui, Act::Prefs);
            w::hint(ui, &pal, t!("Enter the values from your plasma source manual. If the material and thickness of a file match a row, speed and pierce are set automatically."));
            w::list(ui, |ui| {
                w::switch_row(ui, &pal, &mut self.desk.set.auto_chart, t!("Apply when a file opens"), "");
            });
            for (i, r) in self.desk.set.chart.iter_mut().enumerate() {
                w::surface(ui, &pal, pal.canvas, R_CTRL, Margin::same(12), false, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.horizontal(|ui| {
                        let fw = ui.available_width() - 2.0 * 42.0;
                        Field { hint: t!("Material (as named in the file)"), width: fw, height: H_SM, mono: false, secret: false, enabled: true }.show(ui, &pal, &mut r.material);
                        if Btn::new("").icon(ic::CHECK).height(H_SM).icon_size(16.0).tip(t!("Apply now")).show(ui, &pal).clicked() {
                            apply = Some(i);
                        }
                        if Btn::new("").icon(ic::TRASH).height(H_SM).icon_size(16.0).tip(t!("Delete row")).show(ui, &pal).clicked() {
                            remove = Some(i);
                        }
                    });
                    let mut cells = [
                        (t!("Thickness mm"), &mut r.thickness, 0.0..=60.0, 0.1),
                        (t!("Current A"), &mut r.amps, 0.0..=400.0, 1.0),
                        (t!("Speed mm/min"), &mut r.feed, 50.0..=sts_core::estimate::MAX_RATE, 10.0),
                        (t!("Pierce s"), &mut r.pierce_s, 0.0..=sts_core::job::MAX_PIERCE_S, 0.05),
                    ];
                    // Two by two on a phone
                    for line in cells.chunks_mut(if ui.available_width() < 380.0 { 2 } else { 4 }) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let cw = ((ui.available_width() + 8.0) / line.len() as f32 - 8.0).floor();
                            for (name, v, range, speed) in line {
                                ui.vertical(|ui| {
                                    ui.set_width(cw);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    let label = ui.label(RichText::new(*name).size(12.0).color(pal.muted));
                                    w::num(ui, &pal, v, range.clone(), *speed, "", cw).labelled_by(label.id);
                                });
                            }
                        });
                    }
                });
            }
            if Btn::new(t!("Add row")).icon(ic::PLUS).width(ui.available_width()).show(ui, &pal).clicked() {
                let (m, t) = self.desk.base.as_ref().and_then(|p| p.sheet.as_ref()).map(|s| (s.material.clone().unwrap_or_default(), s.thickness.unwrap_or(0.0))).unwrap_or_default();
                self.desk.set.chart.push(CutRow { material: m, thickness: t, amps: 0.0, feed: self.desk.set.feed, pierce_s: self.desk.set.pierce_s });
            }
        });
        if let Some(i) = remove {
            self.desk.set.chart.remove(i);
        }
        if let Some(i) = apply {
            let r = self.desk.use_row(i);
            self.desk.rebuild();
            self.desk.ok(t!("{} {} mm applied", r.material, r.thickness));
        }
    }

    fn machine_settings(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let can = self.desk.can(Act::BoardSettings);
        let tag = self.store_tag(Act::BoardSettings);
        let mut read = false;
        w::card_with(
            ui,
            &pal,
            ic::WRENCH,
            t!("Machine settings"),
            |ui| {
                tag(ui);
                read = Btn::new("").icon(ic::ARROW_CLOCKWISE).height(H_SM).enabled(can).tip(t!("Read again")).show(ui, &pal).clicked();
            },
            |ui| {
                let Some(c) = self.desk.ctl.as_ref() else {
                    return self.not_connected(ui, t!("Speed, acceleration, step and motor settings appear here once connected."));
                };
                self.lock_note(ui, Act::BoardSettings);
                if c.settings.is_empty() {
                    if self.desk.lock(Act::BoardSettings).is_some() {
                        return; // nothing arrives now, and the note above says why
                    }
                    w::empty(ui, &pal, ic::ARROW_CLOCKWISE, t!("Reading settings"), t!("Values appear here once the board answers."));
                    return;
                }
                let all: Vec<(u32, String)> = c.settings.iter().map(|(k, v)| (*k, v.clone())).collect();
                let mut write: Option<(u32, String)> = None;
                w::note(ui, &pal, ic::INFO, BLUE, t!("Values are written to the board memory. Save a backup before changing them."));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let bw = (ui.available_width() - 8.0) / 2.0;
                    if Btn::new(t!("Save backup")).icon(ic::FLOPPY_DISK).width(bw).tip(t!("Writes all machine settings to a file")).show(ui, &pal).clicked()
                        && let Some((name, text)) = self.desk.backup()
                    {
                        self.save_text(&name, text);
                    }
                    if Btn::new(t!("Load backup")).icon(ic::FILE_ARROW_UP).width(bw).enabled(can).tip(t!("Shows what differs before writing anything")).show(ui, &pal).clicked() {
                        self.open_dialog(false);
                    }
                });
                for (title, keys) in setting_groups() {
                    let rows: Vec<_> = keys.iter().filter_map(|k| all.iter().find(|(n, _)| n == k).cloned()).collect();
                    if !rows.is_empty() {
                        w::section(ui, &pal, title);
                        self.setting_rows(ui, &rows, can, &mut write);
                        if keys[0] == 100 {
                            self.measure_row(ui, can);
                        }
                    }
                }
                let rest: Vec<_> = all.into_iter().filter(|(k, _)| setting_info(*k).is_some() && !setting_groups().iter().any(|g| g.1.contains(k))).collect();
                if !rest.is_empty() {
                    ui.add_space(2.0);
                    egui::CollapsingHeader::new(RichText::new(t!("Signal and motor settings ({})", rest.len())).font(bold(13.5)))
                        .id_salt("advanced")
                        .show_unindented(ui, |ui| self.setting_rows(ui, &rest, can, &mut write));
                }
                if let Some((k, v)) = write {
                    self.desk.write_setting(k, &v);
                }
            },
        );
        if read && let Some(c) = self.desk.ctl.as_mut() {
            c.read_settings();
            self.desk.edits.clear();
        }
    }

    /// Corrects steps/mm: the axis is jogged a long way, the distance is measured with a ruler and typed here.
    fn measure_row(&mut self, ui: &mut Ui, can: bool) {
        let pal = self.pal;
        w::hint(ui, &pal, t!("Jog the axis a long way, at least 500 mm, measure how far it really went and enter both."));
        let (axis, told, measured) = &mut self.measure;
        let mut correct = false;
        w::list(ui, |ui| {
            w::row(ui, &pal, t!("Asked for"), "", |ui| {
                w::num(ui, &pal, told, 0.0..=5000.0, 1.0, " mm", 104.0);
                w::select(ui, t!("Axis"), axis, &[(0, "X"), (1, "Y")], 48.0);
            });
            w::row(ui, &pal, t!("Measured"), "", |ui| {
                w::num(ui, &pal, measured, 0.0..=5000.0, 0.1, " mm", 104.0);
                correct = Btn::new(t!("Correct")).tone(Tone::Primary).height(H_SM).enabled(can && *told > 0.0 && *measured > 0.0).show(ui, &pal).clicked();
            });
        });
        if correct {
            if self.desk.calibrate(*axis, *told, *measured) {
                *measured = 0.0;
            } else {
                self.desk.warn(t!("The two distances are too far apart, check them"));
            }
        }
    }

    pub fn not_connected(&mut self, ui: &mut Ui, text: &str) {
        w::empty(ui, &self.pal, ic::PLUGS, t!("Machine not connected"), text);
        if Btn::new(t!("Connect")).icon(ic::PLUGS).tone(Tone::Primary).width(ui.available_width()).show(ui, &self.pal).clicked() {
            self.open_connect();
        }
    }

    /// Rows of `$` settings: 0/1 values are switches, the others number fields. "Write" appears on a changed row.
    fn setting_rows(&mut self, ui: &mut Ui, rows: &[(u32, String)], can: bool, write: &mut Option<(u32, String)>) {
        let pal = self.pal;
        w::list(ui, |ui| {
            for (k, v) in rows {
                let Some((name, unit)) = setting_info(*k) else { continue };
                let flag = unit == "0/1";
                let sub = if flag { format!("${k}") } else { format!("${k}, {unit}") };
                let mut edit = self.desk.edits.get(k).cloned().unwrap_or_else(|| v.clone());
                w::row(ui, &pal, name, &sub, |ui| {
                    let mut enter = false;
                    if flag {
                        let mut on = edit.trim() != "0";
                        if w::switch(ui, &pal, &mut on, name) {
                            edit = if on { "1" } else { "0" }.into();
                        }
                    } else {
                        let r = Field { hint: name, width: 104.0, height: 36.0, mono: true, secret: false, enabled: can }.show(ui, &pal, &mut edit);
                        enter = w::entered(ui, &r);
                    }
                    if !same(&edit, v) && (Btn::new(t!("Write")).tone(Tone::Primary).height(H_SM).enabled(can).show(ui, &pal).clicked() || enter) {
                        *write = Some((*k, edit.clone()));
                    }
                });
                if edit != *v {
                    self.desk.edits.insert(*k, edit);
                } else {
                    self.desk.edits.remove(k);
                }
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // System

    pub fn system_page(&mut self, ui: &mut Ui, form: Form) {
        let pal = self.pal;
        page(ui, &pal, form, Page::System, t!("System"), t!("Board, firmware update, counters and app."), |ui, wide| {
            // First what the operator looks at, then what is set up once; an update that is waiting or running comes before all
            let update = self.desk.firmware.is_some() || self.desk.ctl.as_ref().and_then(|c| c.update()).is_some_and(|u| !matches!(u, Update::Idle { .. }));
            if update {
                self.update_card(ui);
            }
            let newer = self.newer_waits();
            if newer {
                self.version_card(ui);
            }
            if wide {
                w::two_cols(ui, 14.0, |l, r| {
                    self.board_card(l);
                    self.counters_card(l);
                    self.app_card(l);
                    if !newer {
                        self.version_card(l);
                    }
                    self.pin_card(l);
                    self.events_card(r);
                    self.net_card(r);
                    self.devices_card(r);
                    if !update {
                        self.update_card(r);
                    }
                    self.log_card(r);
                });
            } else {
                self.board_card(ui);
                self.counters_card(ui);
                self.events_card(ui);
                self.net_card(ui);
                self.devices_card(ui);
                self.app_card(ui);
                if !newer {
                    self.version_card(ui);
                }
                self.pin_card(ui);
                if !update {
                    self.update_card(ui);
                }
                self.log_card(ui);
            }
        });
    }

    /// PIN that keeps settings, updates and typed commands away from the operator.
    fn pin_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let (set, locked) = (!self.desk.set.pin.is_empty(), self.desk.locked());
        w::card_titled(ui, &pal, if locked { ic::LOCK_SIMPLE } else { ic::LOCK_OPEN }, t!("Operator PIN"), |ui| {
            w::hint(ui, &pal, self.desk.pin_note());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let bw = (ui.available_width() - 8.0) / 2.0;
                if set && !locked {
                    if Btn::new(t!("Lock now")).icon(ic::LOCK_SIMPLE).width(bw).show(ui, &pal).clicked() {
                        self.desk.lock_now();
                    }
                    if Btn::new(t!("Remove PIN")).icon(ic::TRASH).width(bw).show(ui, &pal).clicked() {
                        self.desk.set_pin("");
                    }
                    return;
                }
                let r = Field { hint: t!("4 to 8 digits"), width: bw, height: H_MD, mono: true, secret: true, enabled: true }.show(ui, &pal, &mut self.pin_text);
                let label = if locked { t!("Unlock") } else { t!("Set PIN") };
                let enter = w::entered(ui, &r);
                if Btn::new(label).icon(if locked { ic::LOCK_OPEN } else { ic::LOCK_SIMPLE }).tone(Tone::Primary).width(bw).enabled(!self.pin_text.is_empty()).show(ui, &pal).clicked() || enter {
                    let text = std::mem::take(&mut self.pin_text);
                    if locked {
                        self.desk.unlock(&text)
                    } else {
                        self.desk.set_pin(&text)
                    };
                }
            });
        });
    }

    fn events_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mut save = false;
        w::card_with(
            ui,
            &pal,
            ic::CLOCK_COUNTER_CLOCKWISE,
            t!("Event log"),
            |ui| save = Btn::new(t!("Save to file")).icon(ic::FLOPPY_DISK).height(H_SM).enabled(!self.desk.events.is_empty()).show(ui, &pal).clicked(),
            |ui| {
                if self.desk.events.is_empty() {
                    return w::hint(ui, &pal, t!("Connections, jobs, alarms and changed settings are listed here with their time."));
                }
                w::list_area(ui).id_salt("events").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for e in self.desk.events.newest().take(200) {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(e.at.get(5..16).unwrap_or(&e.at)).font(FontId::monospace(12.0)).color(pal.muted));
                            let color = if e.tone == sts_core::controller::Tone::Quiet { pal.text } else { pal.ink(self.color(e.tone)) };
                            ui.add(egui::Label::new(RichText::new(&e.text).size(13.0).color(color)).wrap());
                        });
                    }
                });
            },
        );
        if save {
            let text = self.desk.events.text();
            self.save_text(&format!("sts17-events-{}.txt", sts_core::events::today()), text);
        }
    }

    fn log_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::LIST_BULLETS, t!("Log"), |ui| {
            self.recording_row(ui);
            self.log_file_row(ui);
            log_lines(ui, &pal, self.desk.ctl.as_ref());
        });
    }

    fn log_file_row(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        w::row(ui, &pal, t!("Log file"), &applog::note(), |ui| {
            if Btn::new(t!("Save to file")).icon(ic::FLOPPY_DISK).height(H_SM).show(ui, &pal).clicked() {
                self.save_text(&applog::copy_name(), applog::text());
            }
        });
    }

    /// Records the machine's motion to a file; the virtual bench plays it.
    fn recording_row(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let on = self.desk.ctl.as_ref().is_some_and(|c| c.recording());
        let (label, icon, sub) = match (on, self.desk.recording.is_some()) {
            (true, _) => (t!("Finish"), ic::STOP, t!("Recording position, torch and alarms")),
            (_, true) => (t!("Save to file"), ic::FLOPPY_DISK, t!("A finished recording is waiting to be saved")),
            _ => (t!("Start"), ic::RECORD, t!("Writes position, torch and alarms to a file")),
        };
        w::row(ui, &pal, t!("Motion recording"), sub, |ui| {
            if !Btn::new(label).icon(icon).height(H_SM).enabled(self.desk.ctl.is_some() || self.desk.recording.is_some()).show(ui, &pal).clicked() {
                return;
            }
            if self.desk.recording.is_none()
                && let Some(c) = self.desk.ctl.as_mut()
            {
                self.desk.recording = c.record(!on);
            }
            if let Some(text) = self.desk.recording.clone() {
                self.save_text("machine.rec", text);
            }
        });
    }

    fn board_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let (state, color) = self.badge();
        w::card_with(
            ui,
            &pal,
            ic::CPU,
            t!("Board"),
            |ui| w::pill(ui, &pal, &state, color),
            |ui| {
                let Some(c) = self.desk.ctl.as_ref() else {
                    return self.not_connected(ui, t!("Board information appears here once connected over USB."));
                };
                let unknown = || t!("Reading").to_string();
                w::list(ui, |ui| {
                    w::kv(ui, &pal, t!("Connection"), c.transport_name());
                    w::kv(ui, &pal, t!("Board"), c.board.clone().unwrap_or_else(unknown));
                    w::kv(ui, &pal, t!("Firmware"), c.firmware_label().unwrap_or_else(unknown));
                });
                // A missing part is not an error: what is not fitted, and what that means, is written
                let ready = c.status.is_some();
                let estop = self.desk.estop();
                let part = |on: bool, yes: &str, no: &str| if on { (true, t!("Fitted"), yes.to_string()) } else { (false, t!("Not fitted"), no.to_string()) };
                let mut rows = vec![
                    (
                        t!("Emergency stop circuit"),
                        if !ready {
                            (false, t!("Reading"), String::new())
                        } else if estop {
                            (false, t!("Open"), t!("Button pressed or not fitted, the machine will not move").into())
                        } else {
                            (true, t!("Ready"), String::new())
                        },
                    ),
                    (
                        t!("SD card slot"),
                        if c.sd_capable {
                            (true, t!("Yes"), String::new())
                        } else {
                            (false, t!("No"), t!("The computer sends the file line by line, the cable must stay plugged in during the job").into())
                        },
                    ),
                ];
                if let Some(p) = &c.parts {
                    rows.push((t!("Head board"), part(p.head, "", t!("The main board fires the torch directly, height is set by hand"))));
                    rows.push((t!("Area sensor"), part(p.sensor, "", t!("The machine does not notice people entering, stay with it while cutting"))));
                    rows.push((t!("Network card"), part(p.net, "", t!("Used only with the USB cable"))));
                }
                ui.add_space(6.0);
                w::title_row(ui, &pal, ic::PUZZLE_PIECE, t!("Parts"));
                w::list(ui, |ui| {
                    for (name, (ok, state, sub)) in &rows {
                        w::row(ui, &pal, name, sub, |ui| {
                            ui.label(RichText::new(*state).font(bold(13.5)).color(if *ok { pal.ink(GREEN) } else { pal.muted }));
                        });
                    }
                });
                self.pin_rows(ui);
            },
        );
    }

    /// Pins as the board reports them, with the live state of the inputs: for checking the wiring.
    fn pin_rows(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        egui::CollapsingHeader::new(RichText::new(t!("Pins")).font(bold(13.5))).id_salt("pins").show_unindented(ui, |ui| {
            let pins = self.desk.pins();
            if pins.is_empty() {
                let can = self.desk.can(Act::BoardSettings);
                if Btn::new(t!("Read the pins from the board")).icon(ic::ARROW_CLOCKWISE).width(ui.available_width()).enabled(can).show(ui, &pal).clicked()
                    && let Some(c) = self.desk.ctl.as_mut()
                {
                    c.read_pins();
                }
                return;
            }
            w::list(ui, |ui| {
                for (gp, job, gnd) in pins {
                    w::row(ui, &pal, &job, "", |ui| {
                        ui.label(RichText::new(format!("GP{gp}")).font(FontId::monospace(13.5)));
                        if let Some(gnd) = gnd {
                            ui.label(RichText::new(if gnd { t!("at GND") } else { t!("open") }).color(if gnd { pal.ink(GREEN) } else { pal.muted }));
                        }
                    });
                }
            });
        });
    }

    fn counters_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let mut reset = false;
        w::card_with(ui, &pal, ic::CHART_BAR, t!("Counters"), self.store_tag(Act::Counters), |ui| {
            let (a, b) = (self.desk.set.consumable, self.desk.set.total);
            let line = |ui: &mut Ui, k: &str, v1: String, v2: String, head: bool| {
                let w_ = ui.available_width();
                let (r, _) = ui.allocate_exact_size(vec2(w_, if head { 24.0 } else { 36.0 }), Sense::hover());
                let p = ui.painter();
                if !head {
                    p.hline(r.x_range(), r.top(), egui::Stroke::new(1.0, pal.ring));
                }
                let (f1, c1) = if head { (FontId::proportional(12.5), pal.muted) } else { (bold(14.0), pal.text) };
                p.text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, k, FontId::proportional(14.0), pal.muted);
                p.text(pos2(r.right() - w_ * 0.30, r.center().y), Align2::RIGHT_CENTER, v1, f1, c1);
                p.text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, v2, FontId::proportional(if head { 12.5 } else { 14.0 }), pal.muted);
            };
            w::list(ui, |ui| {
                line(ui, "", t!("This electrode").into(), t!("Total").into(), true);
                line(ui, t!("Pierces"), a.pierces.to_string(), b.pierces.to_string(), false);
                line(ui, t!("Arc time"), human(a.arc_s), human(b.arc_s), false);
                line(ui, t!("Length cut"), length(a.cut_mm), length(b.cut_mm), false);
                line(ui, t!("Finished jobs"), a.jobs.to_string(), b.jobs.to_string(), false);
            });
            let used = a.pierces > 0 || a.jobs > 0;
            reset = Btn::new(t!("Electrode replaced, reset")).icon(ic::ARROW_CLOCKWISE).width(ui.available_width()).enabled(used).show(ui, &pal).clicked();
        });
        if reset {
            self.desk.set.consumable = Counters::default();
            self.desk.ok(t!("Electrode counter reset"));
        }
    }

    /// Where the machine is on the network, and the Wi-Fi it should join; known only when connected over the network.
    fn net_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(n) = self.desk.ctl.as_ref().and_then(|c| c.net()).cloned() else { return };
        let can = self.desk.can(Act::Wifi);
        let mut set = None;
        w::card_with(ui, &pal, ic::WIFI_HIGH, t!("Machine network"), self.store_tag(Act::Wifi), |ui| {
            w::list(ui, |ui| {
                for (k, v) in net_rows(&n) {
                    w::kv(ui, &pal, k, v);
                }
            });
            let width = ui.available_width();
            let (ssid, pass) = &mut self.wifi;
            for (label, hint, v) in [(t!("Wi-Fi name"), t!("Your workshop network"), &mut *ssid), (t!("Wi-Fi password"), t!("Leave empty if there is none"), &mut *pass)] {
                ui.add_space(6.0);
                ui.label(RichText::new(label).size(13.5).color(pal.muted));
                w::Field { hint, width, height: w::H_MD, mono: false, secret: false, enabled: can }.show(ui, &pal, v);
            }
            ui.add_space(8.0);
            let ok = can && !ssid.trim().is_empty() && (pass.is_empty() || pass.len() >= 8);
            if Btn::new(t!("Connect to Wi-Fi")).icon(ic::WIFI_HIGH).width(width).enabled(ok).show(ui, &pal).clicked() {
                set = Some((ssid.trim().to_string(), std::mem::take(pass)));
            }
            if !n.ssid.is_empty() && Btn::new(t!("Forget Wi-Fi")).icon(ic::TRASH).width(width).enabled(can).show(ui, &pal).clicked() {
                set = Some(Default::default());
            }
        });
        if let (Some((ssid, pass)), Some(c)) = (set, self.desk.ctl.as_mut()) {
            c.set_wifi(ssid, pass);
            self.desk.ok(t!("Wi-Fi setting sent to the machine"));
        }
    }

    /// Devices paired with the machine; known only when connected over the network.
    fn devices_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let list = self.desk.ctl.as_ref().map(|c| c.devices().to_vec()).unwrap_or_default();
        if list.is_empty() {
            return;
        }
        let mut gone = None;
        w::card_with(ui, &pal, ic::DEVICES, t!("Paired devices"), self.store_tag(Act::Devices), |ui| {
            w::list(ui, |ui| {
                for (id, name) in &list {
                    let me = *id == self.desk.set.device_id;
                    w::row(ui, &pal, name, if me { t!("This device") } else { "" }, |ui| {
                        if ui.add_enabled_ui(!me && self.desk.can(Act::Devices), |ui| w::icon_btn(ui, &pal, ic::TRASH, t!("Do not let this device connect again"))).inner.clicked() {
                            gone = Some(*id);
                        }
                    });
                }
            });
        });
        if let (Some(id), Some(c)) = (gone, self.desk.ctl.as_mut()) {
            c.forget_device(id);
        }
    }

    fn app_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::INFO, t!("App"), |ui| {
            w::list(ui, |ui| {
                w::kv(ui, &pal, t!("Version"), env!("CARGO_PKG_VERSION"));
                if sts_core::USB && w::switch_row(ui, &pal, &mut self.desk.set.auto_connect, t!("Connect to the board automatically"), t!("Connects when plugged into USB, does not move the machine"))
                {
                    self.desk.auto.on = self.desk.set.auto_connect;
                }
                w::row(ui, &pal, t!("Language"), "", |ui| {
                    let mut lang = self.desk.set.lang;
                    if w::select(ui, t!("Language"), &mut lang, &Lang::ALL.map(|l| (l, l.label())), 130.0) {
                        self.desk.set_lang(lang);
                    }
                });
                w::row(ui, &pal, t!("Theme"), "", |ui| {
                    let mut theme = self.desk.set.theme;
                    if w::segmented_h(ui, &pal, &mut theme, &[(Theme::System, t!("System")), (Theme::Light, t!("Light")), (Theme::Dark, t!("Dark"))], false, 28.0) {
                        self.set_theme(theme);
                    }
                });
                // Down here and asked about, so that nobody ends the app by accident
                if self.quit.is_some() {
                    w::row(
                        ui,
                        &pal,
                        t!("Stays connected in the background"),
                        t!("Shows a notification while connected. From Android 16 it is a live one; on a Samsung phone the developer options allow that"),
                        |ui| {
                            if Btn::new(t!("Quit the app")).show(ui, &pal).clicked() {
                                self.quit_ask = true;
                            }
                        },
                    );
                }
            });
        });
    }

    /// Update: a package (all cards) when connected over the network, the main board's UF2 file over USB.
    fn update_card(&mut self, ui: &mut Ui) {
        if self.desk.ctl.as_ref().is_some_and(|c| c.update().is_some()) { self.package_card(ui) } else { self.firmware_card(ui) }
    }

    fn package_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(state) = self.desk.ctl.as_ref().and_then(|c| c.update().cloned()) else { return };
        w::card_with(ui, &pal, ic::DOWNLOAD_SIMPLE, t!("Updates"), self.store_tag(Act::Package), |ui| {
            w::hint(ui, &pal, t!("The package updates all boards of the machine together. If the new version does not work, the machine returns to the old one by itself."));
            if let Update::Idle { version } = &state {
                w::kv(ui, &pal, t!("Installed version"), version.clone());
            }
            if let Some((what, part)) = self.desk.update_progress() {
                w::kv(ui, &pal, what, t!("{:.0}%", part * 100.0));
                w::progress(ui, &pal, part, ORANGE);
            }
            self.said(ui, self.desk.update_note());
            self.lock_note(ui, Act::Package);
            let can = self.desk.can(Act::Package);
            if matches!(state, Update::Ready { .. }) {
                if Btn::new(t!("Install")).icon(ic::DOWNLOAD_SIMPLE).tone(Tone::Primary).size(ui.available_width(), 50.0).enabled(can).show(ui, &pal).clicked()
                    && let Some(c) = self.desk.ctl.as_mut()
                {
                    c.install();
                }
                w::note(ui, &pal, ic::WARNING, YELLOW, t!("Do not switch the machine off while installing. Torch and motion stay locked."));
            }
            if !state.busy() && Btn::new(t!("Choose package")).icon(ic::FILE_ARROW_UP).width(ui.available_width()).enabled(can).show(ui, &pal).clicked() {
                self.open_dialog(true);
            }
        });
    }

    #[cfg(not(desktop))]
    fn firmware_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::DOWNLOAD_SIMPLE, t!("Firmware update"), |ui| {
            w::hint(ui, &pal, t!("This version cannot update the firmware. Use the desktop app, or plug in the Pico while holding BOOTSEL and copy the .uf2 file to the RP2350 drive."));
        });
    }

    #[cfg(desktop)]
    fn firmware_card(&mut self, ui: &mut Ui) {
        use sts_core::flash::Step;
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::DOWNLOAD_SIMPLE, t!("Firmware update"), |ui| {
            self.lock_note(ui, Act::Firmware);
            w::hint(ui, &pal, t!("Choose the firmware file (.uf2). The app puts the board into update mode and copies the file itself."));
            w::steps(
                ui,
                &pal,
                &[t!("Choose the file"), t!("The board enters update mode"), t!("The file is copied, the board restarts")],
                match self.desk.flasher.step {
                    Step::Idle => usize::from(self.desk.firmware.is_some()),
                    Step::WaitingDrive { .. } | Step::Failed(_) => 1,
                    Step::Done { .. } => 3,
                },
            );
            let pick = if self.desk.firmware.is_some() { t!("Choose another file") } else { t!("Choose UF2 file") };
            if Btn::new(pick).icon(ic::FILE_ARROW_UP).width(ui.available_width()).show(ui, &pal).clicked() {
                self.open_dialog(true);
            }
            if let Some(fw) = &self.desk.firmware {
                let (name, chip, kb) = (fw.name.clone(), fw.info.chip.label(), fw.info.payload as f64 / 1024.0);
                w::list(ui, |ui| {
                    w::kv(ui, &pal, t!("File"), name);
                    w::kv(ui, &pal, t!("Processor"), format!("{chip}, {kb:.0} KB"));
                });
                self.said(ui, self.desk.firmware_note());
                let waiting = matches!(self.desk.flasher.step, Step::WaitingDrive { .. });
                let label = if waiting { t!("Waiting for the board…") } else { t!("Update") };
                if Btn::new(label).icon(ic::DOWNLOAD_SIMPLE).tone(Tone::Primary).size(ui.available_width(), 50.0).enabled(!waiting && self.desk.can(Act::Firmware)).show(ui, &pal).clicked() {
                    self.desk.flash();
                }
                self.said(ui, self.desk.flash_note());
            }
            w::note(ui, &pal, ic::WARNING, YELLOW, t!("Switch off the motor drivers and the plasma source while updating. Machine settings are kept."));
        });
    }
}
