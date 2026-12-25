//! Machine page: preview, position, cutting controls, jogging, job, SD card, plate alignment, console.

use crate::app::{Panel, StsApp};
use crate::preview::{LOW, Scene};
use crate::shell::{Form, side_width};
use crate::theme::*;
use crate::widgets::{self as w, Btn, Field, H_SM, Item, Stand, Tile, Tone, ic};
use egui::{Align, Align2, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use sts_core::controller::{Controller, Dir, JobState, SdFile, UploadStage};
use sts_core::desk::{Confirm, Desk, ResumeUi, file_name};
use sts_core::estimate::{coord, human, length, size_text};
use sts_core::grbl::{State, alarm_text};
use sts_core::job::Plate;
use sts_core::rules::Act;
use sts_core::t;
use sts_core::{P, Role, Take};

/// Room for the scroll bar: it stays in the gap on the right and does not cover the cards.
const GUTTER: i8 = 10;
/// Height of the line that stays when the sheet is pulled down.
const STRIP: f32 = 30.0;

/// One-line summary of a running or finished job.
struct JobLine {
    name: String,
    icon: &'static str,
    /// Short status on the right ("42%", "Done").
    state: String,
    /// Explanation below ("Running from the SD card").
    sub: String,
    frac: f32,
    color: egui::Color32,
    running: bool,
    /// Ended before the end.
    stopped: bool,
    /// Resuming is suggested.
    resumable: bool,
}

/// For how long the other device has been in control.
fn since(secs: u32) -> String {
    match secs {
        0..60 => t!("Took control just now.").into(),
        60..3600 => t!("In control for {} minutes.", secs / 60),
        _ => t!("In control for {} hours.", secs / 3600),
    }
}

impl StsApp {
    pub fn machine_page(&mut self, ui: &mut Ui, form: Form, size: Vec2) {
        // During a cut the tabs are of no use (everything on them is locked): the drawing gets their room
        let cutting = self.desk.cutting();
        if std::mem::replace(&mut self.was_cutting, cutting) != cutting {
            self.view.fit_next();
        }
        let pal = self.pal;
        let bg = Frame::new().fill(pal.bg);
        let m = |left, right, top, bottom| Margin { left, right, top, bottom };
        match form {
            Form::Side => {
                egui::Panel::right("right").exact_size(side_width(size)).show_separator_line(false).frame(bg.inner_margin(m(6, 16 - GUTTER, 6, 14))).show(ui, |ui| {
                    self.stop_pinned(ui);
                    scroll(ui, "right-scroll", |ui| {
                        self.dro(ui, size.y < 800.0); // on a low screen the jog keys need the room
                        self.start_hold(ui);
                        self.column(ui);
                    });
                });
                egui::CentralPanel::no_frame().frame(bg.inner_margin(m(16, 6, 6, 14))).show(ui, |ui| self.preview_area(ui, form));
            }
            Form::Stack => {
                // Upright tablet: action bar at the bottom, above it position and jogging on the left and tabs on the right
                egui::Panel::bottom("action").show_separator_line(false).frame(bg.inner_margin(m(16, 16, 6, 14))).show(ui, |ui| self.action_bar(ui));
                egui::Panel::bottom("alt")
                    .exact_size(if cutting { 270.0 } else { (size.y * 0.52).clamp(440.0, 580.0) })
                    .show_separator_line(false)
                    .frame(bg.inner_margin(m(16, 16 - GUTTER, 6, 4)))
                    .show(ui, |ui| {
                        w::two_cols(ui, 12.0 - GUTTER as f32, |l, r| {
                            scroll(l, "left", |ui| {
                                self.dro(ui, false);
                                self.alarm_box(ui);
                                if !cutting {
                                    self.job_status(ui);
                                    self.jog_card(ui, false);
                                }
                            });
                            scroll(r, "right", |ui| {
                                if cutting {
                                    return self.job_status(ui);
                                }
                                self.tabs(ui, false);
                                self.panel_body(ui, false);
                            });
                        });
                    });
                egui::CentralPanel::no_frame().frame(bg.inner_margin(m(16, 16, 6, 6))).show(ui, |ui| self.preview_area(ui, form));
            }
            Form::Phone => {
                egui::Panel::bottom("action").show_separator_line(false).frame(bg.inner_margin(m(12, 12, 6, 10))).show(ui, |ui| self.action_bar(ui));
                self.phone_sheet(ui, size, cutting);
            }
            Form::PhoneWide => {
                // Little height: the action bar stays under the preview, leaving room for the jog keys on the right
                egui::Panel::right("right").exact_size((size.x * 0.46).max(330.0)).show_separator_line(false).frame(bg.inner_margin(m(6, 12 - GUTTER, 4, 10))).show(ui, |ui| {
                    scroll(ui, "right-scroll", |ui| {
                        self.dro(ui, true);
                        self.column(ui);
                    });
                });
                egui::Panel::bottom("action").show_separator_line(false).frame(bg.inner_margin(m(12, 6, 4, 10))).show(ui, |ui| self.action_bar(ui));
                egui::CentralPanel::no_frame().frame(bg.inner_margin(m(12, 6, 4, 4))).show(ui, |ui| self.preview_area(ui, form));
            }
        }
    }

    /// Upright phone: the panel is a sheet over the action bar. Pulled down it leaves the screen to the drawing; START, PAUSE and STOP
    /// are below it and never move.
    fn phone_sheet(&mut self, ui: &mut Ui, size: Vec2, cutting: bool) {
        let pal = self.pal;
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, pal.bg);
        // An alarm and a lost link are explained in the panel: it comes up by itself
        let news = self.desk.link_lost().is_some() || self.desk.ctl.as_ref().is_some_and(|c| c.alarm.is_some());
        if news && !std::mem::replace(&mut self.sheet_news, news) && self.sheet.at == Stand::Down {
            self.sheet.at = Stand::Middle;
        }
        self.sheet_news = news;

        // In the middle the drawing gets what the panel leaves over. On every tab as much as on the jog tab, so that the tabs do not move under the finger
        let need = &mut self.panel_need[usize::from(cutting)];
        if *need == 0.0 {
            *need = size.y * 0.5; // not shown yet
        }
        let full = area.height() - w::HANDLE;
        let drawing = (full - *need).clamp(size.y * 0.18, size.y * 0.46);
        // Over the keyboard there is no room for the drawing: the panel is up until the typing is done
        let at = self.sheet.at;
        if self.keyboard {
            self.sheet.at = Stand::Up;
        }
        let (top, strip) = self.sheet.place(ui, &pal, area, STRIP, full - drawing);
        if self.keyboard {
            self.sheet.at = at;
        }
        let above = egui::Rect::from_min_max(area.min + vec2(12.0, 4.0), pos2(area.right() - 12.0, top - 6.0));
        if above.height() > 40.0 {
            self.preview_area(&mut ui.new_child(egui::UiBuilder::new().max_rect(above)), Form::Phone);
        }

        let body = egui::Rect::from_min_max(pos2(area.left() + 12.0, top + w::HANDLE), pos2(area.right() - 12.0, area.bottom()));
        if strip {
            if let Some(r) = &mut self.stop_at {
                r.set_top(top); // messages stay clear of the handle too
            }
            return self.strip(&mut ui.new_child(egui::UiBuilder::new().max_rect(body.with_max_y(body.top() + STRIP)).layout(Layout::left_to_right(Align::Center))));
        }
        let mut sheet = self.sheet;
        let need = sheet.body(ui, body.with_max_x(area.right() - 12.0 + f32::from(GUTTER)), self.desk.jog_dir.is_some(), |ui| {
            padded(ui, |ui| {
                self.dro(ui, true);
                self.column(ui);
            });
        });
        self.sheet = sheet;
        let old = &mut self.panel_need[usize::from(cutting)];
        if (cutting || self.panel == Panel::Control) && (need - *old).abs() > 0.5 {
            *old = need;
            ui.ctx().request_repaint();
        }
    }

    /// The panel pulled down: position, torch and how far the job is, in one line.
    fn strip(&self, ui: &mut Ui) {
        let pal = self.pal;
        let live = self.desk.status().is_some() && self.desk.link_lost().is_none();
        let at = self.desk.tool_pos().unwrap_or_default();
        ui.spacing_mut().item_spacing.x = 6.0;
        for (axis, v, c) in [("X", at.x, X_COL), ("Y", at.y, Y_COL)] {
            ui.label(RichText::new(axis).font(bold(14.0)).color(c));
            w::digits(ui, &coord(v), 16.0, if live { pal.text } else { pal.faint });
            ui.add_space(6.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (font, c) = if self.desk.torch() { (fill_family(), ORANGE) } else { (egui::FontFamily::Proportional, pal.faint) };
            ui.label(RichText::new(ic::FIRE).font(FontId::new(18.0, font)).color(c));
            if let Some(j) = self.job_line() {
                ui.label(RichText::new(&j.state).font(bold(15.0)).color(pal.ink(j.color)));
                if let Some(left) = self.desk.time_left().filter(|_| j.running) {
                    ui.add(egui::Label::new(RichText::new(format!("~{}", human(left))).size(13.0).color(pal.muted)).truncate());
                }
            }
        });
    }

    /// What goes below the position in single-column layouts.
    fn column(&mut self, ui: &mut Ui) {
        self.alarm_box(ui);
        self.job_status(ui);
        if !self.desk.cutting() {
            self.tabs(ui, true);
            self.panel_body(ui, true);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Preview

    fn preview_area(&mut self, ui: &mut Ui, form: Form) {
        let pal = self.pal;
        let compact = matches!(form, Form::Phone | Form::PhoneWide);
        let rect = ui.available_rect_before_wrap();
        let scene = scene(&self.desk, &pal, compact, false);
        let resp = self.view.show(ui, &scene);
        resp.context_menu(|ui| {
            let Some(p) = self.view.picked else { return };
            ui.label(RichText::new(format!("X {:.1}  Y {:.1}", p.x, p.y)).color(pal.muted));
            if ui.add_enabled(self.desk.can(Act::Move), egui::Button::new(t!("{}  Move the torch here", ic::CROSSHAIR))).clicked() {
                self.desk.go_to(p);
                ui.close();
            }
            if ui.add_enabled(self.desk.program.is_some() && self.desk.can(Act::Plan), egui::Button::new(t!("{}  Resume from the nearest cut point", ic::PLAY))).clicked() {
                if let Some((d, _)) = self.desk.cut_ix.nearest(p) {
                    self.desk.resume = Some(ResumeUi { d });
                }
                ui.close();
            }
        });

        if self.desk.program.is_none() {
            self.preview_empty(ui, rect, compact);
        }
        // Top bar: file on the left, view buttons on the right
        let top = egui::Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(rect.width() - 24.0, 40.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(top).layout(Layout::right_to_left(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let Some(p) = &self.desk.program else { return };
            let (name, fmt) = (p.name.clone(), p.format.to_string());
            if Btn::new("").icon(ic::ARROWS_OUT).tone(Tone::Glass).tip(t!("Fit (double tap)")).show(ui, &pal).clicked() {
                self.view.fit_next();
            }
            if Btn::new("").icon(ic::PATH).tone(Tone::Glass).selected(self.view.show_rapids).tip(t!("Show/hide rapid moves")).show(ui, &pal).clicked() {
                self.view.show_rapids = !self.view.show_rapids;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if self.file_chip(ui, &name, if compact { "" } else { &fmt }) {
                    self.open_dialog(false);
                }
            });
        });
    }

    /// "Open file" and the name of the file that is open. The whole of it can be pressed; the words stand out because the name alone reads
    /// as a title. Pale during a job: pressing it then says why no other file can be opened.
    fn file_chip(&self, ui: &mut Ui, name: &str, format: &str) -> bool {
        let pal = &self.pal;
        let ink = if self.desk.can(Act::Plan) { pal.ink(ORANGE) } else { pal.muted };
        let text = |t: &str, font: FontId, c: egui::Color32| ui.painter().layout_no_wrap(t.to_string(), font, c);
        let (icon, open) = (text(ic::FOLDER_OPEN, FontId::proportional(18.0), ink), text(t!("Open file"), bold(14.0), ink));
        let button = icon.size().x + open.size().x + 28.0;
        // What does not fit goes: first the format, then the name
        let room = ui.available_width() - button - 26.0;
        let format = text(format, FontId::proportional(12.5), pal.muted);
        let fw = if format.size().x > 0.0 && room > format.size().x + 90.0 { format.size().x + 10.0 } else { 0.0 };
        let name = (room > 40.0).then(|| w::elided(ui, name, bold(14.5), pal.text, room - fw));
        let width = button + 8.0 + name.as_ref().map_or(0.0, |n| n.size().x + fw + 18.0);
        let (r, resp) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t!("Open file")));
        let p = ui.painter();
        p.rect_filled(r, R_CTRL as f32, if resp.hovered() { pal.field_hover } else { pal.glass });
        w::ring(p, r, R_CTRL as f32, if resp.has_focus() { ORANGE } else { pal.ring });
        let b = egui::Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(button, 32.0));
        p.rect_filled(b, R_CTRL as f32 - 3.0, if ink == pal.muted { pal.field } else { pal.accent_soft });
        w::ring(p, b, R_CTRL as f32 - 3.0, ink.gamma_multiply(0.55));
        let mut x = b.left() + 10.0;
        let mut put = |g: std::sync::Arc<egui::Galley>, gap: f32| {
            let w = g.size().x;
            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, pal.text);
            x += w + gap;
        };
        put(icon, 8.0);
        put(open, 20.0);
        if let Some(n) = name {
            put(n, 10.0);
            if fw > 0.0 {
                put(format, 0.0);
            }
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t!("Open another file")).clicked()
    }

    fn preview_empty(&mut self, ui: &mut Ui, rect: egui::Rect, compact: bool) {
        if self.desk.watching() || !self.desk.trail.is_empty() {
            return; // the file is on the other device: here only the torch position and the trail are shown
        }
        let pal = self.pal;
        let low = rect.height() < LOW; // only the button and its title fit
        let h = if low {
            80.0
        } else if compact {
            118.0
        } else {
            220.0
        };
        let r = egui::Rect::from_center_size(rect.center(), vec2((rect.width() - 24.0).min(420.0), h));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(Layout::top_down(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if !compact {
                ui.label(RichText::new(ic::FILE_ARROW_UP).size(40.0).color(pal.muted));
                ui.add_space(6.0);
            }
            ui.label(RichText::new(t!("Open a cutting file")).font(bold(if compact { 16.0 } else { 20.0 })));
            if !low {
                ui.label(RichText::new(if compact { t!("MPG, CAM, NC or G-code") } else { t!("MPG, AJAN CAM/NC or G-code. You can also drop it here.") }).size(13.0).color(pal.muted));
                ui.add_space(8.0);
            }
            if Btn::new(t!("Open file")).icon(ic::FOLDER_OPEN).tone(Tone::Primary).show(ui, &pal).clicked() {
                self.open_dialog(false);
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // Position and controls

    fn dro(&self, ui: &mut Ui, compact: bool) {
        let pal = self.pal;
        let s = self.desk.status();
        let wp = self.desk.tool_pos().unwrap_or_default();
        let lost = self.desk.link_lost().is_some();
        let on = self.desk.torch();
        // Without a connection the numbers are old: shown faint
        let num_c = if s.is_some() && !lost { pal.text } else { pal.faint };
        let fire = |ui: &mut Ui, size: f32| {
            let (icon_font, c) = if on { (fill_family(), ORANGE) } else { (egui::FontFamily::Proportional, pal.faint) };
            ui.label(RichText::new(ic::FIRE).font(FontId::new(size, icon_font)).color(c));
        };
        if compact {
            w::surface(ui, &pal, pal.card, R_CARD, Margin::symmetric(16, 10), true, |ui| {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
                    fire(ui, 22.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let half = ui.available_width() / 2.0;
                        for (axis, v, c) in [("X", wp.x, X_COL), ("Y", wp.y, Y_COL)] {
                            ui.allocate_ui_with_layout(vec2(half - 8.0, 32.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.set_min_width(half - 8.0);
                                ui.label(RichText::new(axis).font(bold(15.0)).color(c));
                                w::digits(ui, &coord(v), 23.0, num_c);
                            });
                        }
                    });
                });
            });
            ui.add_space(4.0);
            return;
        }
        w::card(ui, &pal, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (axis, v, c) in [("X", wp.x, X_COL), ("Y", wp.y, Y_COL)] {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 40.0), Layout::left_to_right(Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    ui.painter().rect_filled(r, 9.0, c.gamma_multiply(0.14));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, axis, bold(16.0), c);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new("mm").size(13.0).color(pal.muted));
                        w::digits(ui, &coord(v), 32.0, num_c);
                    });
                });
            }
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top() + 2.0, Stroke::new(1.0, pal.ring));
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(ic::GAUGE).size(17.0).color(pal.muted));
                w::digits(ui, &format!("{:.0}", s.map_or(0.0, |s| s.feed)), 14.0, pal.text);
                ui.label(RichText::new(t!("mm/min")).size(13.0).color(pal.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(self.desk.torch_text()).font(bold(13.5)).color(if on { pal.ink(ORANGE) } else { pal.muted }));
                    fire(ui, 17.0);
                });
            });
        });
    }

    /// The main button follows the state: Connect when disconnected, Open file without a file, Start when ready.
    fn start_hold_buttons(&mut self, ui: &mut Ui, bw: f32, h: f32) {
        let pal = self.pal;
        if self.desk.watching() && self.desk.link_lost().is_none() {
            if Btn::new(t!("Take control here")).icon(ic::HAND_POINTING).tone(Tone::Primary).size(bw * 2.0 + ui.spacing().item_spacing.x, h).show(ui, &pal).clicked() {
                self.desk.take_control(Take::Ask);
            }
            return;
        }
        if self.desk.ctl.is_none() {
            if Btn::new(t!("Connect")).icon(ic::PLUGS).tone(Tone::Primary).size(bw, h).show(ui, &pal).clicked() {
                self.open_connect();
            }
        } else if self.desk.lines.is_empty() && self.desk.can(Act::Move) {
            if Btn::new(t!("Open file")).icon(ic::FOLDER_OPEN).tone(Tone::Primary).size(bw, h).show(ui, &pal).clicked() {
                self.open_dialog(false);
            }
        } else {
            let can_start = self.desk.can(Act::Move) && !self.desk.lines.is_empty();
            if Btn::new(t!("Start")).icon(ic::PLAY).tone(Tone::Success).size(bw, h).enabled(can_start).show(ui, &pal).clicked() {
                self.desk.dry_run = false;
                self.desk.confirm_start = true;
            }
        }
        let state = self.desk.state();
        let live = self.desk.link_lost().is_none();
        // While slowing down (Hold:1) the board ignores the resume command
        let held = live && matches!(state, Some(State::Hold(_)));
        let moving = self.desk.ctl.as_ref().is_some_and(Controller::can_hold);
        let (label, icon, tone) = if held { (t!("Resume"), ic::PLAY, Tone::Success) } else { (t!("Pause"), ic::PAUSE, Tone::Warn) };
        if Btn::new(label)
            .icon(icon)
            .tone(tone)
            .size(bw, h)
            .enabled(moving || held && state != Some(State::Hold(1)))
            .tip(t!("The torch goes out on pause and lights again on resume"))
            .show(ui, &pal)
            .clicked()
            && let Some(c) = self.desk.ctl.as_mut()
        {
            c.toggle_hold();
        }
    }

    fn start_hold(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let bw = (ui.available_width() - 10.0) / 2.0;
            self.start_hold_buttons(ui, bw, 54.0);
        });
        ui.add_space(4.0);
    }

    /// A lost connection: the position is old now, one button reconnects.
    fn link_box(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(why) = self.desk.link_lost().map(str::to_string) else { return };
        w::surface(ui, &pal, RED.gamma_multiply(if pal.dark { 0.16 } else { 0.08 }), R_CARD, Margin::same(14), false, |ui| {
            ui.set_width(ui.available_width());
            if self.desk.ctl.as_ref().is_some_and(|c| c.status.is_none()) {
                // It never spoke: not a lost connection, most likely the board is empty or it is another device
                box_title(ui, &pal, ic::LINK_SIMPLE_BREAK, &why);
                w::hint(ui, &pal, t!("If the board is new, load the firmware on the System page. If it is the right device, unplug and replug the cable."));
            } else {
                box_title(ui, &pal, ic::LINK_SIMPLE_BREAK, &t!("Connection lost. {}", why));
                w::hint(ui, &pal, self.desk.lost_hint());
            }
            ui.horizontal(|ui| {
                let bw = (ui.available_width() - 8.0) / 2.0;
                if Btn::new(t!("Other connection")).icon(ic::PLUGS).width(bw).show(ui, &pal).clicked() {
                    self.open_connect();
                }
                let calling = self.desk.calling();
                let label = if calling { t!("Connecting") } else { t!("Reconnect") };
                if Btn::new(label).icon(ic::ARROW_CLOCKWISE).tone(Tone::Primary).width(bw).enabled(!calling).show(ui, &pal).clicked() {
                    self.desk.reconnect();
                }
            });
        });
        ui.add_space(4.0);
    }

    fn alarm_box(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        self.link_box(ui);
        if self.desk.link_lost().is_some() {
            return;
        }
        let Some(a) = self.desk.ctl.as_ref().and_then(|c| c.alarm) else { return };
        let estop = self.desk.estop();
        w::surface(ui, &pal, RED.gamma_multiply(if pal.dark { 0.16 } else { 0.08 }), R_CARD, Margin::same(14), false, |ui| {
            ui.set_width(ui.available_width());
            box_title(ui, &pal, ic::WARNING_OCTAGON, alarm_text(a));
            if estop {
                w::hint(ui, &pal, t!("Release the emergency stop button on the machine, then unlock. If it was moving, check the zero before you go on."));
                // A board on the desk: it has not run a job yet
                if let Some(c) = self.desk.ctl.as_ref().filter(|c| c.job.is_none() && c.sd_job.is_none()) {
                    let pin = c.parts.as_ref().and_then(|p| p.estop_pin);
                    let where_ = pin.map_or(t!("the emergency stop input to GND").into(), |p| t!("GP{} to GND on the board", p));
                    w::hint(ui, &pal, &t!("If the button is not fitted yet, connect {} to try it on the desk. Keep torch and motor power off.", where_));
                }
            }
            if self.desk.watching() {
                return; // the device in control clears the lock
            }
            // How to go on with the cut is on the "Unfinished job" card; the lock comes first
            if Btn::new(t!("Unlock")).icon(ic::LOCK_OPEN).tone(Tone::Primary).width(ui.available_width()).show(ui, &pal).clicked()
                && let Some(c) = self.desk.ctl.as_mut()
            {
                c.unlock();
            }
        });
        ui.add_space(4.0);
    }

    fn job_line(&self) -> Option<JobLine> {
        let c = self.desk.ctl.as_ref()?;
        let no_alarm = c.alarm.is_none() && self.desk.program.is_some();
        // A finished upload shows on the SD tab, not here
        if let Some(u) = c.upload.as_ref().filter(|_| c.uploading()) {
            return Some(JobLine {
                name: self.desk.sd_label(&u.name),
                icon: ic::UPLOAD_SIMPLE,
                state: t!("{:.0}%", u.progress() * 100.0),
                sub: t!("Uploading to SD card").into(),
                frac: u.progress(),
                color: BLUE,
                running: false,
                stopped: false,
                resumable: false,
            });
        }
        let done = self.desk.done();
        if let Some(j) = &c.sd_job {
            let frac = done.unwrap_or(j.progress());
            let (state, sub, color) = if j.stopped {
                (t!("Stopped").into(), t!("Stopped before the end of the file").to_string(), RED)
            } else if j.done {
                (t!("Done").into(), t!("Was run from the SD card").into(), GREEN)
            } else if j.percent < 0.0 {
                (t!("Starting").into(), t!("Running from the SD card").into(), ORANGE)
            } else if done.is_none() && j.read_ahead() {
                (t!("Cutting").into(), t!("The board has read the whole file, how much is cut is known on the device that started it").into(), ORANGE)
            } else {
                (t!("{:.0}%", frac * 100.0), t!("Running from the SD card").into(), ORANGE)
            };
            return Some(JobLine { name: self.desk.sd_label(&j.name), icon: ic::SIM_CARD, state, sub, frac, color, running: !j.done, stopped: j.stopped, resumable: false });
        }
        let job = c.job.as_ref()?;
        let pr = done.unwrap_or(job.progress());
        let (state, sub, color) = match &job.state {
            JobState::Running => (t!("{:.0}%", pr * 100.0), t!("This device sends the lines, keep it open").into(), ORANGE),
            JobState::Done => (t!("Done").into(), job.finished.map(|f| t!("Took {}", human(f - job.started))).unwrap_or_default(), GREEN),
            JobState::Stopped(why) => (t!("Stopped").into(), why.clone(), RED),
        };
        Some(JobLine {
            name: job.name.clone(),
            icon: ic::FILE_TEXT,
            state,
            sub,
            frac: pr,
            color,
            running: job.state == JobState::Running,
            stopped: matches!(job.state, JobState::Stopped(_)),
            // With an unfinished job on record its own card offers this
            resumable: no_alarm && self.desk.pending.is_none() && !self.desk.watching() && matches!(job.state, JobState::Stopped(_)),
        })
    }

    /// Cutting speed: 10% less, back to 100%, 10% more.
    fn feed_buttons(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let ov = self.desk.status().and_then(|s| s.feed_ov).unwrap_or(100);
        let can = self.desk.can(Act::Steer);
        let mut step = None;
        if Btn::new("").icon(ic::MINUS).size(w::H_MD + 8.0, w::H_MD).enabled(can).icon_size(15.0).tip(t!("Cutting speed −10%")).show(ui, &pal).clicked() {
            step = Some(-1);
        }
        if Btn::new(&t!("{}%", ov)).size(66.0, w::H_MD).enabled(can).tip(t!("Cutting speed override: press for 100%")).selected(ov != 100).show(ui, &pal).clicked() {
            step = Some(0);
        }
        if Btn::new("").icon(ic::PLUS).size(w::H_MD + 8.0, w::H_MD).enabled(can).icon_size(15.0).tip(t!("Cutting speed +10%")).show(ui, &pal).clicked() {
            step = Some(1);
        }
        if let (Some(d), Some(c)) = (step, self.desk.ctl.as_mut()) {
            c.feed_override(d);
        }
    }

    /// Job card: name, progress, time left, and the speed override while it runs.
    fn job_status(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(j) = self.job_line() else { return };
        if j.stopped && self.desk.unfinished().is_some() && !self.desk.watching() {
            return; // the "Unfinished job" card tells it
        }
        w::card(ui, &pal, |ui| {
            let w_ = ui.available_width();
            let (r, _) = ui.allocate_exact_size(vec2(w_, 22.0), Sense::hover());
            let st = ui.painter().layout_no_wrap(j.state.clone(), bold(16.0), pal.ink(j.color));
            let nm = w::elided(ui, &j.name, bold(14.5), pal.text, w_ - st.size().x - 40.0);
            let p = ui.painter();
            p.text(pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, j.icon, FontId::proportional(18.0), pal.muted);
            p.galley(pos2(r.left() + 26.0, r.center().y - nm.size().y / 2.0), nm, pal.text);
            p.galley(pos2(r.right() - st.size().x, r.center().y - st.size().y / 2.0), st, pal.text);
            w::progress(ui, &pal, j.frac, j.color);
            if j.running {
                let mut now = Vec::new();
                if let Some(left) = self.desk.time_left() {
                    now.push((format!("~{}", human(left)), t!("Left")));
                    now.push((sts_core::events::clock_in(left), t!("Ends at")));
                }
                now.extend(self.desk.pierce_now().map(|(n, all)| (format!("{n} / {all}"), t!("Pierce"))));
                if !now.is_empty() {
                    w::stats(ui, &pal, &now);
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), w::H_MD), Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(t!("Speed")).size(13.5).color(pal.muted));
                    w::digits(ui, &format!("{:.0}", self.desk.status().map_or(0.0, |s| s.feed)), 15.0, pal.text);
                    ui.add_space((ui.available_width() - 2.0 * (w::H_MD + 8.0) - 66.0 - 12.0).max(0.0));
                    self.feed_buttons(ui);
                });
                w::hint(ui, &pal, &j.sub);
            } else if !j.sub.is_empty() {
                w::hint(ui, &pal, &j.sub);
            }
            if j.resumable && Btn::new(t!("Resume where it stopped")).icon(ic::ARROW_U_UP_LEFT).width(ui.available_width()).show(ui, &pal).clicked() {
                self.desk.resume_here();
            }
        });
    }

    fn stop_button(&mut self, ui: &mut Ui, width: f32, h: f32) {
        let pal = self.pal;
        let r = Btn::new(t!("STOP")).icon(ic::STOP).tone(Tone::Danger).size(width, h).enabled(self.desk.ctl.is_some()).tip(t!("Cuts motion and torch at once (Esc)")).show(ui, &pal);
        self.stop_at = Some(r.rect);
        if r.clicked() {
            self.desk.stop();
        }
    }

    /// STOP fixed at the bottom of the side panel (does not scroll away).
    fn stop_pinned(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        egui::Panel::bottom("stop").show_separator_line(false).frame(Frame::new().fill(pal.bg).inner_margin(Margin { left: 1, right: GUTTER, top: 8, bottom: 0 })).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let bw = ui.available_width();
            self.stop_button(ui, bw, 60.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(t!("The real emergency stop is the red button on the machine")).size(12.0).color(pal.muted)));
        });
    }

    /// Bottom action bar on phones and tablets: start/hold and STOP are always visible.
    fn action_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let bw = (ui.available_width() - 16.0) / 3.0;
            self.start_hold_buttons(ui, bw, 54.0);
            self.stop_button(ui, bw, 54.0);
        });
    }

    fn pending_banner(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some((name, done)) = self.desk.unfinished() else { return };
        let sd = self.desk.pending.as_ref().is_some_and(|j| j.sd);
        w::card_titled(ui, &pal, ic::CLOCK_COUNTER_CLOCKWISE, t!("Unfinished job"), |ui| {
            w::hint(ui, &pal, &t!("{}: {} cut{}.", name, done, if sd { t!(" (from the SD card)") } else { "" }));
            let unseen = self.desk.unseen_note();
            let over = unseen.is_some();
            if let Some(n) = unseen {
                w::hint(ui, &pal, &n.text);
            } else if let Some(why) = self.job_line().filter(|j| j.stopped).map(|j| j.sub) {
                w::hint(ui, &pal, &why);
            }
            self.notes(ui, &self.desk.zero_notes());
            ui.horizontal(|ui| {
                let bw = (ui.available_width() - 8.0) / 2.0;
                if Btn::new(t!("Discard")).icon(ic::X).width(bw).show(ui, &pal).clicked() {
                    self.desk.confirm = Some(Confirm::Forget);
                }
                if Btn::new(t!("Continue"))
                    .icon(ic::ARROW_U_UP_LEFT)
                    .tone(if over { Tone::Neutral } else { Tone::Primary })
                    .width(bw)
                    .enabled(self.desk.can(Act::Move) || self.desk.ctl.is_none())
                    .show(ui, &pal)
                    .clicked()
                {
                    self.desk.continue_pending();
                }
            });
        });
    }

    /// Takes the place of the tabs while another device is in control.
    fn lock_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let (title, text) = match self.desk.ctl.as_ref().and_then(|c| c.role()) {
            Some(Role::Other { name, secs }) => (t!("{} has control", name), t!("{} You are only watching.", since(*secs))),
            _ => (t!("Nobody is controlling the machine").into(), t!("Take control to use it.").into()),
        };
        w::card_titled(ui, &pal, ic::LOCK_SIMPLE, &title, |ui| {
            w::hint(ui, &pal, &text);
            w::hint(ui, &pal, t!("STOP works on every device."));
        });
    }

    fn tabs(&mut self, ui: &mut Ui, with_jog: bool) {
        if self.desk.watching() {
            return self.lock_card(ui);
        }
        let pal = self.pal;
        self.pending_banner(ui);
        let mut items = vec![(Panel::Control, t!("Jog")), (Panel::Job, t!("Job")), (Panel::Sd, "SD"), (Panel::Plate, t!("Plate")), (Panel::Console, t!("Console"))];
        let mut p = self.panel;
        if !with_jog {
            items.remove(0);
            if p == Panel::Control {
                p = Panel::Job;
            }
        }
        if w::segmented(ui, &pal, &mut p, &items, true) {
            self.panel = p;
        }
        ui.add_space(4.0);
    }

    fn panel_body(&mut self, ui: &mut Ui, with_jog: bool) {
        if self.desk.watching() {
            return;
        }
        // egui counts the widgets above to tell them apart. A card that comes or goes there must not take the cursor out of the field being
        // typed in (the arrow keys would move the machine then), nor let go of a held arrow button
        let id = egui::Id::unique(("panel", self.panel as u8));
        ui.scope_builder(egui::UiBuilder::new().scope_id(id), |ui| match self.panel {
            Panel::Control if with_jog => self.jog_card(ui, true),
            Panel::Control | Panel::Job => self.job_card(ui),
            Panel::Sd => self.sd_card(ui),
            Panel::Plate => self.plate_card(ui, with_jog),
            Panel::Console => self.console_card(ui),
        });
    }

    // -----------------------------------------------------------------------------------------
    // Jogging

    /// `in_tab`: the card is on the "Jog" tab, its title is not repeated.
    fn jog_card(&mut self, ui: &mut Ui, in_tab: bool) {
        if self.desk.watching() {
            return;
        }
        let pal = self.pal;
        // grblHAL does not accept G10/G0 during motion (error:9): the zero buttons come on once it stops
        let idle = self.desk.can(Act::Move);
        w::card(ui, &pal, |ui| {
            if !in_tab {
                w::title_row(ui, &pal, ic::ARROWS_OUT_CARDINAL, t!("Jogging"));
            }
            self.jog_pad(ui, |app, ui, size| {
                if Btn::new(t!("Set zero")).icon(ic::CROSSHAIR).size(size.x, size.y).enabled(idle).tip(t!("The torch position becomes the work zero (X0 Y0)")).show(ui, &pal).clicked() {
                    app.desk.zero_here();
                }
                app.goto_zero_button(ui, size);
                if Btn::new(t!("Frame"))
                    .icon(ic::FRAME_CORNERS)
                    .size(size.x, size.y)
                    .enabled(idle && app.desk.program.is_some())
                    .tip(t!("Goes around the cutting area with the torch off"))
                    .show(ui, &pal)
                    .clicked()
                {
                    app.desk.run_frame();
                }
            });
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 36.0), Layout::right_to_left(Align::Center), |ui| {
                w::num(ui, &pal, &mut self.desk.set.jog_feed, 50.0..=sts_core::estimate::MAX_RATE, 10.0, t!(" mm/min"), 112.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new(t!("Speed")).size(13.5).color(pal.muted));
                    w::slider(ui, &pal, &mut self.desk.set.jog_feed, 100.0..=sts_core::estimate::MAX_RATE, 100.0, t!("Jog speed"));
                });
            });
            if in_tab && ui.input(|i| !i.any_touches()) && ui.ctx().content_rect().width() >= 700.0 {
                ui.label(RichText::new(t!("Keyboard: arrows jog, space pauses, Esc stops")).size(12.0).color(pal.muted));
            }
        });
    }

    fn goto_zero_button(&mut self, ui: &mut Ui, size: Vec2) {
        let idle = self.desk.can(Act::Move);
        if Btn::new(t!("Go to zero")).icon(ic::HOUSE).size(size.x, size.y).enabled(idle).tip(t!("Goes to X0 Y0 with the torch off")).show(ui, &self.pal).clicked()
            && let Some(c) = self.desk.ctl.as_mut()
        {
            c.goto_zero();
        }
    }

    /// Step selector, arrow keys, and next to them a column of three buttons drawn by `side`.
    fn jog_pad(&mut self, ui: &mut Ui, side: impl FnOnce(&mut Self, &mut Ui, Vec2)) {
        let pal = self.pal;
        let enabled = self.desk.can(Act::Jog) && matches!(self.desk.state(), Some(State::Idle | State::Jog));
        let mut step = self.desk.set.jog_step;
        w::segmented(ui, &pal, &mut step, &[(0.0, t!("Hold")), (100.0, "100"), (10.0, "10"), (1.0, "1"), (0.1, "0.1")], true);
        self.desk.set.jog_step = step;
        let continuous = step == 0.0;
        let mut held_dir: Option<(f64, f64)> = None;
        let mut click_dir: Option<(f64, f64)> = None;
        const GAP: f32 = 8.0;
        // Arrow keys on the left, zero buttons on the right
        let full = ui.available_width();
        let side_w = (full * 0.40).clamp(118.0, 190.0);
        // Three rows do not fit a low screen: the keys go in two rows, as on a keyboard
        let short = ui.ctx().content_rect().height() < 700.0;
        let key = ((full - side_w - 16.0 - 2.0 * GAP) / 3.0).clamp(44.0, if short { 62.0 } else { 66.0 });
        let pad = 3.0 * key + 2.0 * GAP;
        let tall = if short { 2.0 * key + GAP } else { pad };
        let (area, _) = ui.allocate_exact_size(vec2(full, tall.max(132.0)), Sense::hover());
        let at = |c: f32, r: f32| egui::Rect::from_min_size(area.min + vec2(c * (key + GAP), r * (key + GAP)), vec2(key, key));
        for (icon, name, dir, c, r) in [
            (ic::ARROW_UP, "Y+", (0.0, 1.0), 1.0, 0.0),
            (ic::ARROW_LEFT, "X−", (-1.0, 0.0), 0.0, 1.0),
            (ic::ARROW_RIGHT, "X+", (1.0, 0.0), 2.0, 1.0),
            (ic::ARROW_DOWN, "Y−", (0.0, -1.0), 1.0, if short { 1.0 } else { 2.0 }),
        ] {
            let btn = Btn::new("").icon(icon).icon_size(22.0).size(key, key).enabled(enabled || self.desk.jog_dir == Some(dir)).tip(name);
            let resp = btn.show(&mut ui.new_child(egui::UiBuilder::new().max_rect(at(c, r)).id_salt(name)), &pal);
            // egui drops a press longer than 0.8 s or one that slides a little from the button: a motion that has started lasts until the finger lifts
            let still = || ui.input(|i| i.pointer.primary_down() && i.pointer.latest_pos().is_some() && i.pointer.press_origin().is_some_and(|p| resp.rect.contains(p)));
            if continuous && (resp.is_pointer_button_down_on() || self.desk.jog_dir == Some(dir) && still()) {
                held_dir = Some(dir);
            }
            if !continuous && resp.clicked() {
                click_dir = Some(dir);
            }
        }
        let mid = if short { at(0.0, 0.0) } else { at(1.0, 1.0) }.center();
        if continuous {
            ui.painter().text(mid, Align2::CENTER_CENTER, ic::HAND_TAP, FontId::proportional(22.0), pal.faint);
        } else {
            ui.painter().text(mid - vec2(0.0, 7.0), Align2::CENTER_CENTER, format!("{step}"), bold(17.0), pal.text);
            ui.painter().text(mid + vec2(0.0, 11.0), Align2::CENTER_CENTER, "mm", FontId::proportional(12.0), pal.muted);
        }
        let col = egui::Rect::from_min_max(pos2(area.left() + pad + 16.0, area.top()), area.max);
        // A new sub-area: even if the column is short the cursor continues below the arrow keys
        {
            let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(col).id_salt("zero"));
            ui.spacing_mut().item_spacing.y = GAP;
            let size = vec2(col.width(), ((area.height() - 2.0 * GAP) / 3.0).min(47.9));
            side(self, ui, size);
        }
        let feed = self.desk.set.jog_feed;
        if let Some(c) = self.desk.ctl.as_mut() {
            if let Some((dx, dy)) = click_dir {
                c.jog(dx * step, dy * step, feed);
            }
            match held_dir {
                Some(d) => {
                    c.jog_hold(d, feed);
                    self.desk.jog_dir = Some(d);
                    ui.ctx().request_repaint();
                }
                None if self.desk.jog_dir.is_some()
                    && !ui.ctx().input(|i| i.keys_down.iter().any(|k| matches!(k, egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown))) =>
                {
                    c.jog_release();
                    self.desk.jog_dir = None;
                }
                None => {}
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Job

    fn job_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some((sheet, warnings)) = self.desk.program.as_ref().map(|p| (p.sheet.clone(), p.warnings.clone())) else {
            w::card_titled(ui, &pal, ic::FILE_TEXT, t!("Job"), |ui| {
                w::empty(ui, &pal, ic::FILE_DASHED, t!("No file open"), t!("Open a cutting file to see its size, time and placement here."));
                if !self.desk.set.recent.is_empty() {
                    w::section(ui, &pal, t!("Recent files"));
                    let mut open = None;
                    w::list(ui, |ui| {
                        for path in &self.desk.set.recent {
                            let dir = std::path::Path::new(path).parent().map(|d| d.display().to_string()).unwrap_or_default();
                            if Item::new(ic::FILE_TEXT, &file_name(path), &dir).show(ui, &pal).clicked() {
                                open = Some(path.clone());
                            }
                        }
                    });
                    if let Some(path) = open {
                        self.desk.open_path(&path);
                    }
                }
            });
            return;
        };
        w::card(ui, &pal, |ui| {
            let st = self.desk.stats;
            let time = self.desk.est.map(|e| format!("~{}", human(e.total_s))).unwrap_or_default();
            w::stats(ui, &pal, &[(time, t!("Time")), (length(st.cut_mm), t!("Cut")), (st.pierces.to_string(), t!("Pierces"))]);
            self.notes(ui, &self.desk.issues);
            w::list(ui, |ui| {
                if let Some(s) = &sheet {
                    w::kv(ui, &pal, t!("Sheet"), format!("{} × {} mm", s.width, s.height));
                    let mut t: Vec<String> = s.material.iter().cloned().collect();
                    t.extend(s.thickness.map(|th| format!("{th} mm")));
                    t.extend(s.repeat.filter(|&n| n > 1).map(|n| t!("{} sheets", n)));
                    if !t.is_empty() {
                        w::kv(ui, &pal, t!("Material"), t.join(", "));
                    }
                }
                if let Some(b) = self.desk.part_bounds {
                    w::kv(ui, &pal, t!("Cutting area"), format!("{:.1} × {:.1} mm", b.width(), b.height()));
                }
            });
            if !warnings.is_empty() {
                egui::CollapsingHeader::new(RichText::new(t!("Warnings in the file: {}", warnings.len())).size(13.5).color(pal.ink(YELLOW))).show(ui, |ui| {
                    for t in &warnings {
                        ui.label(RichText::new(t).size(12.5).color(pal.muted));
                    }
                });
            }
        });
        w::card_titled(ui, &pal, ic::CHECK_SQUARE, t!("Before cutting"), |ui| {
            let ready = self.desk.can(Act::Move);
            w::list(ui, |ui| {
                if Item::new(ic::FRAME_CORNERS, t!("Trace the frame"), t!("Goes around with the torch off: is the sheet large enough")).enabled(ready).show(ui, &pal).clicked() {
                    self.desk.run_frame();
                }
                if Item::new(ic::PATH, t!("Dry run"), t!("Follows the whole path without lighting the torch")).enabled(ready).show(ui, &pal).clicked() {
                    self.desk.dry_run = true;
                    self.desk.confirm_start = true;
                }
                if Item::new(ic::ARROW_U_UP_LEFT, t!("Start in the middle"), t!("Continues the cut from the point you choose")).enabled(self.desk.can(Act::Plan)).show(ui, &pal).clicked() {
                    self.desk.resume_here();
                }
            });
        });
        self.placement_card(ui);
    }

    fn placement_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let locked = !self.desk.can(Act::Plan);
        w::card_titled(ui, &pal, ic::BOUNDING_BOX, t!("Placement"), |ui| {
            let mut t = self.desk.part_t;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let tw = ((ui.available_width() - 24.0) / 5.0).floor();
                let tile = |icon, label, tip, selected, enabled: bool| Tile { icon, label, tip, selected, enabled: enabled && !locked };
                if tile(ic::FLIP_HORIZONTAL, t!("Horizontal"), t!("Mirror horizontally"), t.mirror_x, true).show(ui, &pal, tw).clicked() {
                    t.mirror_x = !t.mirror_x;
                }
                if tile(ic::FLIP_VERTICAL, t!("Vertical"), t!("Mirror vertically"), t.mirror_y, true).show(ui, &pal, tw).clicked() {
                    t.mirror_y = !t.mirror_y;
                }
                if tile(ic::ARROW_COUNTER_CLOCKWISE, "90°", t!("Rotate 90°"), false, true).show(ui, &pal, tw).clicked() {
                    t.rotate_deg = (t.rotate_deg + 90.0) % 360.0;
                }
                if tile(ic::ALIGN_BOTTOM_SIMPLE, t!("To zero"), t!("Puts the lower left corner of the part on the work zero (or plate corner)"), false, true).show(ui, &pal, tw).clicked()
                    && let Some(b) = &self.desk.base
                {
                    t = b.align_to_origin(t);
                }
                if tile(ic::ERASER, t!("Reset"), t!("Restores the placement from the file"), false, !t.is_identity()).show(ui, &pal, tw).clicked() {
                    t = Default::default();
                }
            });
            if t != self.desk.part_t {
                self.desk.part_t = t;
                self.desk.rebuild();
                self.view.fit_next();
            }
            if !self.desk.part_t.is_identity() {
                let t = &self.desk.part_t;
                w::hint(ui, &pal, &t!("Rotation {:.0}°, offset X {:.1}, Y {:.1} mm", t.rotate_deg, t.offset.x, t.offset.y));
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // SD card

    fn sd_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let Some(c) = self.desk.ctl.as_ref() else {
            w::card_titled(ui, &pal, ic::SIM_CARD, t!("SD card"), |ui| {
                self.not_connected(ui, t!("Cutting files on the card appear here once connected."));
            });
            return;
        };
        if !c.sd_capable {
            w::card_titled(ui, &pal, ic::SIM_CARD, t!("SD card"), |ui| {
                w::empty(ui, &pal, ic::SIM_CARD, t!("This firmware has no SD card support"), t!("Connect the card slot and load the sts17-pico2 firmware to see files here."));
                if Btn::new(t!("Firmware page")).icon(ic::CPU).width(ui.available_width()).show(ui, &pal).clicked() {
                    self.page = crate::app::Page::System;
                }
            });
            return;
        }
        let (busy, uploading) = (c.sd_busy(), c.uploading());
        let files = c.sd_files.clone();
        let error = c.sd_error.clone();
        let upload_note = c.upload.as_ref().and_then(|u| match &u.stage {
            UploadStage::Failed(e) => Some((ic::X_CIRCLE, RED, t!("{} could not be loaded: {}", self.desk.sd_label(&u.name), e))),
            UploadStage::Done if !u.run_after => Some((ic::CHECK_CIRCLE, GREEN, t!("{} uploaded to the card", self.desk.sd_label(&u.name)))),
            _ => None,
        });
        let idle = self.desk.can(Act::Move);
        let mut refresh = false;
        let count = files.as_ref().map_or(0, |f| f.len());
        if let (Some(sel), Some(f)) = (&self.desk.sd_sel, &files)
            && !busy
            && !uploading
            && !f.iter().any(|x| x.path == *sel)
        {
            self.desk.sd_sel = None;
        }
        w::card_with(
            ui,
            &pal,
            ic::SIM_CARD,
            t!("SD card"),
            |ui| {
                if busy {
                    ui.add(egui::Spinner::new().size(18.0).color(ORANGE));
                } else if Btn::new("").icon(ic::ARROW_CLOCKWISE).height(H_SM).enabled(idle).tip(t!("Refresh list")).show(ui, &pal).clicked() {
                    refresh = true;
                }
                if count > 0 {
                    ui.label(RichText::new(t!("{} files", count)).size(13.0).color(pal.muted));
                }
            },
            |ui| {
                if let Some(e) = &error {
                    w::note(ui, &pal, ic::WARNING, YELLOW, e);
                }
                match &files {
                    Some(f) if !f.is_empty() => {
                        w::list(ui, |ui| {
                            for f in f {
                                let sel = self.desk.sd_sel.as_deref() == Some(f.path.as_str());
                                let sub = if f.unusable { t!("{}, this name cannot be run", size_text(f.size)) } else { size_text(f.size) };
                                let trail = if sel { ic::CHECK } else { "" };
                                if Item::new(ic::FILE_TEXT, f.name(), &sub).selected(sel).trailing(trail).show(ui, &pal).clicked() {
                                    self.desk.sd_sel = if sel { None } else { Some(f.path.clone()) };
                                }
                                if sel {
                                    self.sd_actions(ui, f, idle);
                                }
                            }
                        });
                        if self.desk.sd_sel.is_none() && idle {
                            w::hint(ui, &pal, t!("Choose a file: preview it first, then cut."));
                        }
                    }
                    Some(_) if error.is_none() => w::empty(ui, &pal, ic::SIM_CARD, t!("No files on the card"), t!("Upload the open file below, or copy NC files to the card on a computer.")),
                    None if self.desk.link_lost().is_some() => self.lock_note(ui, Act::Move),
                    None if error.is_none() => w::empty(ui, &pal, ic::SIM_CARD, t!("Reading the card"), t!("The file list appears shortly.")),
                    _ => {}
                }
            },
        );
        w::card_titled(ui, &pal, ic::UPLOAD_SIMPLE, t!("Upload to card"), |ui| {
            if let Some((icon, col, t)) = &upload_note {
                w::note(ui, &pal, icon, *col, t);
            }
            let Some((open, target)) = self.desk.program.as_ref().map(|p| p.name.clone()).zip(self.desk.sd_target()) else {
                w::hint(ui, &pal, t!("Open a cutting file first. It is written to the card with placement and plate alignment applied."));
                return;
            };
            w::list(ui, |ui| {
                w::kv(ui, &pal, t!("Current file"), open);
                w::kv(ui, &pal, t!("Name on the card"), target.clone());
            });
            if Btn::new(t!("Upload to card")).icon(ic::UPLOAD_SIMPLE).size(ui.available_width(), 44.0).enabled(idle).show(ui, &pal).clicked() {
                if files.as_ref().is_some_and(|f| f.iter().any(|x| x.name().eq_ignore_ascii_case(&target))) {
                    self.desk.confirm = Some(Confirm::Overwrite(target));
                } else {
                    self.desk.sd_upload_open();
                }
            }
        });
        if refresh
            && let Some(c) = self.desk.ctl.as_mut()
            && let Err(e) = c.sd_refresh()
        {
            self.desk.warn(e);
        }
    }

    /// What can be done with the chosen file, right under it: with a long list it would be out of sight at the end.
    fn sd_actions(&mut self, ui: &mut Ui, f: &SdFile, idle: bool) {
        let pal = self.pal;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if Btn::new("").icon(ic::TRASH).size(46.0, 46.0).tip(t!("Delete")).enabled(idle).show(ui, &pal).clicked() {
                self.desk.confirm = Some(Confirm::Delete(f.path.clone()));
            }
            let bw = (ui.available_width() - 8.0) * 0.42;
            if Btn::new(t!("Preview")).icon(ic::EYE).size(bw, 46.0).enabled(idle).tip(t!("Reads and draws the file from the card, does not cut")).show(ui, &pal).clicked() {
                self.desk.sd_preview(&f.path);
            }
            if Btn::new(t!("Cut from card")).icon(ic::PLAY).tone(Tone::Primary).size(ui.available_width(), 46.0).enabled(idle && !f.unusable).show(ui, &pal).clicked() {
                self.desk.sd_cut(&f.path);
            }
        });
        ui.add_space(8.0);
    }

    // -----------------------------------------------------------------------------------------
    // Plate alignment

    fn plate_card(&mut self, ui: &mut Ui, with_jog: bool) {
        let pal = self.pal;
        let n = self.desk.plate_pts.len();
        let plan = self.desk.can(Act::Plan);
        let can = self.desk.can(Act::Move);
        w::card_titled(ui, &pal, ic::ANGLE, t!("Plate alignment"), |ui| {
            w::hint(
                ui,
                &pal,
                t!(
                    "If the sheet lies at an angle, move the torch to its corners and save them in any order. Two corners (bottom or left edge) give the angle; a third also measures the sheet. Job zero is the sheet's lower left corner."
                ),
            );
            let save = |app: &mut Self, ui: &mut Ui, size: Vec2| {
                if Btn::new(t!("Save corner")).icon(ic::MAP_PIN).tone(Tone::Primary).size(size.x, size.y).enabled(can).tip(t!("Current torch position")).show(ui, &app.pal).clicked() {
                    app.desk.plate_point();
                }
            };
            let clear = |app: &mut Self, ui: &mut Ui, size: Vec2| {
                if Btn::new(t!("Delete")).icon(ic::TRASH).size(size.x, size.y).enabled(n > 0 && plan).tip(t!("Clears the saved points")).show(ui, &app.pal).clicked() {
                    app.desk.plate_reset();
                }
            };
            if with_jog {
                self.jog_pad(ui, |app, ui, size| {
                    save(app, ui, size);
                    clear(app, ui, size);
                    app.goto_zero_button(ui, size);
                });
            } else {
                ui.horizontal(|ui| {
                    clear(self, ui, vec2((ui.available_width() - 8.0) * 0.32, 46.0));
                    save(self, ui, vec2(ui.available_width(), 46.0));
                });
            }
            // Asked again: "Delete" above empties the list in this very frame
            if !self.desk.plate_pts.is_empty() {
                plate_diagram(ui, &pal, &self.desk.plate_pts, self.desk.plate.as_ref());
                let mut gone = None;
                w::list(ui, |ui| {
                    for (i, p) in self.desk.plate_pts.iter().enumerate() {
                        w::row(ui, &pal, &t!("Corner {}", i + 1), &format!("X {:.2}  Y {:.2}", p.x, p.y), |ui| {
                            if Btn::new("").icon(ic::X).height(H_SM).enabled(plan).tip(t!("Remove this corner")).show(ui, &pal).clicked() {
                                gone = Some(i);
                            }
                        });
                    }
                });
                if let Some(i) = gone {
                    self.desk.plate_remove(i);
                }
            }
            if self.desk.ctl.is_none() {
                w::note(ui, &pal, ic::INFO, BLUE, t!("Points are taken from the torch position. Connect to the machine first."));
            }
            if let Some(e) = &self.desk.plate_err {
                w::note(ui, &pal, ic::WARNING, YELLOW, e);
            }
            if let Some(pl) = &self.desk.plate {
                w::list(ui, |ui| {
                    w::kv(ui, &pal, t!("Angle"), format!("{:.3}°", pl.angle_deg));
                    w::kv(ui, &pal, t!("Zero corner"), format!("X {:.2}, Y {:.2}", pl.origin.x, pl.origin.y));
                    if let Some(s) = pl.size {
                        w::kv(ui, &pal, t!("Plate"), format!("{:.1} × {:.1} mm", s.x, s.y));
                    }
                });
                self.said(ui, self.desk.plate_note());
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // Console

    fn console_card(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let shown = self.show_gcode;
        let mut show_gcode = shown;
        w::card_with(
            ui,
            &pal,
            ic::TERMINAL_WINDOW,
            t!("Console"),
            |ui| {
                w::segmented_h(ui, &pal, &mut show_gcode, &[(false, t!("Log")), (true, "G-code")], false, 28.0);
            },
            |ui| {
                let enabled = self.desk.can(Act::Console);
                let mut send = false;
                ui.horizontal(|ui| {
                    let fw = ui.available_width() - 48.0;
                    let r = Field { hint: t!("Command: $$ or G0 X10 Y10"), width: fw, height: w::H_MD, mono: true, secret: false, enabled }.show(ui, &pal, &mut self.mdi);
                    if w::entered(ui, &r) {
                        send = true;
                        r.request_focus();
                    }
                    if Btn::new("").icon(ic::PAPER_PLANE_RIGHT).tone(Tone::Primary).enabled(enabled && !self.mdi.trim().is_empty()).tip(t!("Send")).show(ui, &pal).clicked() {
                        send = true;
                    }
                });
                if send && !self.mdi.trim().is_empty() {
                    if let Some(c) = self.desk.ctl.as_mut() {
                        c.typed(&self.mdi);
                    }
                    self.mdi.clear();
                }
                if shown && self.desk.lines.is_empty() && self.desk.ctl.as_ref().is_none_or(|c| c.job.is_none()) {
                    w::empty(ui, &pal, ic::CODE, t!("No G-code"), t!("Open a file to list the lines that go to the machine."));
                } else if shown {
                    inset(ui, &pal, |ui| self.gcode_list(ui));
                } else {
                    log_lines(ui, &pal, self.desk.ctl.as_ref());
                }
            },
        );
        self.show_gcode = show_gcode;
    }

    fn gcode_list(&self, ui: &mut Ui) {
        let pal = self.pal;
        let job = self.desk.ctl.as_ref().and_then(|c| c.job.as_ref());
        let current = job.map(|j| j.acked);
        let lines = job.filter(|j| j.state == JobState::Running).map_or(&self.desk.lines, |j| &j.lines);
        let row_h = 18.0;
        let mut area = w::list_area(ui).id_salt("gcode");
        if let Some(c) = current {
            area = area.vertical_scroll_offset(((c as f32) * (row_h + 2.0) - 120.0).max(0.0));
        }
        area.show_rows(ui, row_h, lines.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for i in range {
                let done = current.is_some_and(|c| i < c);
                let here = current == Some(i);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:>5}", i + 1)).monospace().color(pal.faint));
                    let c = if here {
                        ORANGE
                    } else if done {
                        pal.faint
                    } else {
                        pal.text
                    };
                    ui.add(egui::Label::new(RichText::new(&lines[i]).monospace().color(c)).truncate());
                });
            }
        });
    }
}

/// What the preview draws. `mini`: the small one in the resume dialog.
pub fn scene<'a>(desk: &'a Desk, pal: &'a Palette, compact: bool, mini: bool) -> Scene<'a> {
    Scene {
        pal,
        program: desk.program.as_ref(),
        paths: &desk.paths,
        trail: desk.trail.segments(),
        tool: desk.tool_pos(),
        torch: desk.torch(),
        time: desk.now,
        // The sheet lies on the table whatever is open: drawn even when the alignment is not applied (a file from the card)
        plate: desk.plate.as_ref(),
        plate_pts: &desk.plate_pts,
        resume: desk.resume.and_then(|r| desk.program.as_ref().and_then(|p| desk.cut_ix.point_at(p, r.d))),
        compact,
        mini,
    }
}

/// Title of a red warning box: icon on the left, wraps to the next line if long.
fn box_title(ui: &mut Ui, pal: &Palette, icon: &str, text: &str) {
    let g = ui.painter().layout(text.to_string(), bold(14.5), pal.ink(RED), ui.available_width() - 34.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(24.0)), Sense::hover());
    ui.painter().text(pos2(r.left() + 11.0, r.center().y), Align2::CENTER_CENTER, icon, FontId::new(22.0, fill_family()), RED);
    ui.painter().galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, pal.text);
}

/// Console box: an area with a dark background inside a card.
fn inset(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui)) {
    w::surface(ui, pal, pal.canvas, R_CTRL, Margin::symmetric(12, 10), false, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
}

/// Scroll area in the panels: shadows and rings are not clipped at the edge. Returns the height of what is in it.
fn scroll(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) -> f32 {
    let out = egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        padded(ui, add);
    });
    out.content_size.y
}

fn padded(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin { left: 1, right: GUTTER, top: 1, bottom: 6 }).show(ui, add);
}

/// The corners taken, at their places on the map with their numbers; the job's zero corner has an orange ring.
fn plate_diagram(ui: &mut Ui, pal: &Palette, pts: &[P], plate: Option<&Plate>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 118.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, R_CTRL as f32, pal.canvas);
    w::ring(p, r, R_CTRL as f32, pal.ring);
    let sheet = plate.and_then(|p| p.corners());
    let all = || pts.iter().chain(sheet.iter().flatten());
    let Some(&first) = all().next() else { return };
    let (lo, hi) = all().fold((first, first), |(lo, hi), q| (P::new(lo.x.min(q.x), lo.y.min(q.y)), P::new(hi.x.max(q.x), hi.y.max(q.y))));
    let area = r.shrink(20.0);
    let k = (f64::from(area.width()) / (hi.x - lo.x).max(1.0)).min(f64::from(area.height()) / (hi.y - lo.y).max(1.0));
    let mid = lo.lerp(hi, 0.5);
    let at = |q: P| area.center() + vec2(((q.x - mid.x) * k) as f32, ((mid.y - q.y) * k) as f32);
    if let Some(c) = sheet {
        p.add(egui::Shape::convex_polygon(c.map(at).to_vec(), pal.sheet_fill, Stroke::new(1.5, GREEN)));
    } else if let (Some(_), [a, b]) = (plate, pts) {
        p.line_segment([at(*a), at(*b)], Stroke::new(1.5, GREEN));
    }
    if let Some(pl) = plate {
        p.circle_stroke(at(pl.origin), 13.5, Stroke::new(2.0, ORANGE));
    }
    for (i, q) in pts.iter().enumerate() {
        p.circle_filled(at(*q), 10.0, GREEN);
        p.text(at(*q), Align2::CENTER_CENTER, format!("{}", i + 1), bold(12.0), egui::Color32::WHITE);
    }
}

pub fn log_lines(ui: &mut Ui, pal: &Palette, ctl: Option<&sts_core::Controller>) {
    let Some(c) = ctl else {
        w::empty(ui, pal, ic::TERMINAL_WINDOW, t!("Log is empty"), t!("Lines sent and received appear here once connected."));
        return;
    };
    inset(ui, pal, |ui| {
        w::list_area(ui).id_salt("log-inner").stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for l in &c.log {
                let (tag, col) = match l.dir {
                    Dir::Sent => ("›", pal.muted),
                    Dir::Received if l.text.starts_with("error") || l.text.starts_with("ALARM") => ("‹", pal.ink(RED)),
                    Dir::Received => ("‹", pal.text),
                    Dir::Note => ("•", pal.ink(ORANGE)),
                };
                ui.label(RichText::new(format!("{tag}\u{a0}{}", l.text)).font(FontId::monospace(12.5)).color(col));
            }
            if let Some(e) = &c.link_error {
                ui.label(RichText::new(format!("! {e}")).font(FontId::monospace(12.5)).color(pal.ink(RED)));
            }
        });
    });
}
