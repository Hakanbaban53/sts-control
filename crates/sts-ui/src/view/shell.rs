//! Screen layout: phone, wide phone, upright tablet or a layout with a side panel, by screen size.
//! Top bar, bottom navigation, dialogs (start, resume, connection, files) and notices.

use crate::app::{Page, StsApp};
use crate::machine::scene;
use crate::theme::*;
use crate::widgets::{self as w, Btn, Dialog, H_LG, Item, Tone, ic};
use egui::{Align, Frame, Layout, Margin, RichText, Ui, Vec2, vec2};
use sts_core::Take;
use sts_core::controller::Tone as Mood;
use sts_core::desk::{Ask, Confirm, Note, Question, file_name, from_card};
use sts_core::estimate::{human, length, size_text};
use sts_core::job::{Issue, Level};
use sts_core::rules::Act;
use sts_core::settings::Theme;
use sts_core::t;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// Narrow, upright phone: preview on top, panels in tabs, navigation at the bottom.
    Phone,
    /// Phone held sideways: preview on the left, narrow panel on the right.
    PhoneWide,
    /// Upright tablet: preview on top, two columns of panels below.
    Stack,
    /// Desktop, wide tablet and square screen: preview in the middle, panel on the right.
    Side,
}

pub fn form(size: Vec2) -> Form {
    if size.x < 620.0 {
        Form::Phone
    } else if size.y < 520.0 {
        Form::PhoneWide
    } else if size.y > size.x * 1.15 {
        Form::Stack
    } else {
        Form::Side
    }
}

/// Width of the dialogs with a lot in them: a phone held sideways has room for two columns.
fn dialog_width(form: Form) -> f32 {
    if form == Form::PhoneWide { 760.0 } else { 440.0 }
}

/// Width of the side panel: wider on a nearly square screen.
pub fn side_width(size: Vec2) -> f32 {
    let aspect = size.x / size.y.max(1.0);
    if aspect < 1.3 { (size.x * 0.44).clamp(340.0, 480.0) } else { (size.x * 0.3).clamp(350.0, 420.0) }
}

impl StsApp {
    pub fn shell(&mut self, ui: &mut Ui) {
        let size = ui.available_size();
        // The keyboard of a tablet makes the screen short. The layout stays: with another one the field being typed in would be gone
        let typing = ui.ctx().text_edit_focused() && self.whole.x == size.x;
        self.whole = if typing { self.whole.max(size) } else { size };
        let form = form(self.whole);
        self.keyboard = self.whole.y - size.y > 100.0;
        let pal = self.pal;
        let margin = match form {
            Form::Phone | Form::PhoneWide => Margin { left: 12, right: 12, top: 8, bottom: 4 },
            _ => Margin { left: 16, right: 16, top: 10, bottom: 6 },
        };
        egui::Panel::top("top").show_separator_line(false).frame(Frame::new().fill(pal.bg).inner_margin(margin)).show(ui, |ui| self.header(ui, form));
        if form == Form::Phone && !self.keyboard {
            egui::Panel::bottom("navigation").show_separator_line(false).frame(Frame::new().fill(pal.card).inner_margin(Margin { left: 8, right: 8, top: 6, bottom: 4 })).show(ui, |ui| {
                let top = ui.max_rect().top() - 6.0;
                ui.painter().with_clip_rect(ui.ctx().content_rect()).hline(ui.ctx().content_rect().x_range(), top, egui::Stroke::new(1.0, pal.ring));
                self.bottom_nav(ui)
            });
        } else {
            // egui tells the fields apart by counting: without this the one that is typed in would be another one and lose the keyboard
            ui.skip_ahead_auto_ids(1);
        }
        match self.page {
            Page::Machine => self.machine_page(ui, form, size),
            Page::Settings => self.settings_page(ui, form),
            Page::System => self.system_page(ui, form),
            Page::Bench => {
                if let Some(b) = &mut self.inside {
                    b.ui(ui, self.gl.as_ref(), pal);
                }
            }
        }
        let ctx = ui.ctx().clone();
        if self.desk.confirm_start {
            self.start_dialog(&ctx, form);
        }
        if self.desk.resume.is_some() {
            self.resume_dialog(&ctx, form);
        }
        if self.desk.connect_open {
            self.connect_dialog(&ctx, form);
        }
        if self.desk.take_ask {
            self.take_dialog(&ctx, form);
        }
        if self.desk.confirm.is_some() {
            self.confirm_dialog(&ctx, form);
        }
        if self.desk.restore.is_some() {
            self.restore_dialog(&ctx, form);
        }
        if self.close_ask || self.quit_ask {
            self.close_dialog(&ctx, form);
        }
        if self.desk.files.open {
            self.files_dialog(&ctx, form);
        }
        self.draw_toast(&ctx, form);
    }

    fn header(&mut self, ui: &mut Ui, form: Form) {
        let pal = self.pal;
        let phone = form == Form::Phone;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 42.0), Layout::left_to_right(Align::Center), |ui| {
            w::logo(ui, 36.0);
            ui.add_space(4.0);
            if !phone {
                if form != Form::PhoneWide {
                    ui.label(RichText::new("Steel's Plazma").font(bold(17.0)));
                }
                ui.add_space(14.0);
                let pages: Vec<_> = self.pages().map(|(p, _, name)| (p, name)).collect();
                w::segmented(ui, &pal, &mut self.page, &pages, false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (icon, tip) = if pal.dark { (ic::SUN, t!("Light theme")) } else { (ic::MOON, t!("Dark theme")) };
                if w::icon_btn(ui, &pal, icon, tip).clicked() {
                    self.set_theme(if pal.dark { Theme::Light } else { Theme::Dark });
                }
                // Only the icon on a narrow screen: the badge already shows the state
                let name = self.desk.ctl.as_ref().map(|c| c.transport_name());
                let wide = matches!(form, Form::Side | Form::Stack) && ui.available_width() > 300.0;
                let label = if wide { name.unwrap_or_else(|| t!("Connect").into()) } else { String::new() };
                let icon = if self.desk.ctl.is_some() && self.desk.link_lost().is_none() { ic::LINK_SIMPLE } else { ic::LINK_SIMPLE_BREAK };
                if Btn::new(&label).icon(icon).tip(t!("Connection")).show(ui, &pal).clicked() {
                    self.open_connect();
                }
                // The machine page has the large STOP; on other pages it appears here while the machine runs
                let stop = self.page != Page::Machine && self.desk.busy();
                if stop && Btn::new(t!("STOP")).icon(ic::STOP).tone(Tone::Danger).tip(t!("Cuts motion and torch at once (Esc)")).show(ui, &pal).clicked() {
                    self.desk.stop();
                }
                // On a narrow screen STOP takes the place of the badge
                if !(phone && stop) {
                    let (text, color) = self.badge();
                    w::pill(ui, &pal, &text, color);
                }
                // The name only where the badge leaves room for it
                if phone && ui.available_width() > 60.0 {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.label(RichText::new("ST-S").font(bold(18.0))));
                }
            });
        });
    }

    /// The connect dialog does not open during a job, so that it does not cover STOP and the connection is not cut.
    pub fn open_connect(&mut self) {
        if self.desk.refused(Act::Disconnect) {
            return;
        }
        if self.desk.link_lost().is_some() {
            self.desk.close_link(); // a lost connection must not look "Connected"
        }
        self.desk.connect_open = true;
        self.desk.scan_ports();
    }

    /// Pages in the navigation; the bench only while it is open inside the app.
    fn pages(&self) -> impl Iterator<Item = (Page, &'static str, &'static str)> + use<> {
        let bench = self.inside.is_some();
        [(Page::Machine, ic::CROSSHAIR, t!("Machine")), (Page::Bench, ic::CUBE, t!("Bench")), (Page::Settings, ic::SLIDERS_HORIZONTAL, t!("Settings")), (Page::System, ic::CPU, t!("System"))]
            .into_iter()
            .filter(move |p| p.0 != Page::Bench || bench)
    }

    fn bottom_nav(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let items: Vec<_> = self.pages().collect();
        let each = ui.available_width() / items.len() as f32;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (page, icon, label) in items {
                let sel = self.page == page;
                let (rect, resp) = ui.allocate_exact_size(vec2(each, 52.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, sel, label));
                let t = ui.ctx().animate_bool_with_time(resp.id, sel, 0.16);
                let c = if sel { pal.ink(ORANGE) } else { pal.muted };
                let at = rect.center() - vec2(0.0, 9.0);
                if t > 0.0 {
                    ui.painter().rect_filled(egui::Rect::from_center_size(at, vec2(30.0 + 28.0 * t, 28.0)), 14.0, pal.accent_soft.gamma_multiply(t));
                }
                let family = if sel { fill_family() } else { egui::FontFamily::Proportional };
                ui.painter().text(at, egui::Align2::CENTER_CENTER, icon, egui::FontId::new(20.0, family), c);
                let font = if sel { bold(12.0) } else { egui::FontId::proportional(12.0) };
                ui.painter().text(rect.center() + vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, label, font, c);
                if resp.clicked() {
                    self.page = page;
                }
            }
        });
    }

    // -----------------------------------------------------------------------------------------
    // Dialogs

    /// Two equal buttons at the bottom of a dialog: (confirm, cancel).
    fn answer(ui: &mut Ui, pal: &Palette, q: &Question, icon: &str, tone: Tone) -> (bool, bool) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let bw = (ui.available_width() - 10.0) / 2.0;
            let n = Btn::new(t!("Cancel")).size(bw, H_LG).show(ui, pal).clicked();
            let y = Btn::new(q.yes).icon(icon).tone(tone).enabled(q.enabled).size(bw, H_LG).show(ui, pal).clicked();
            (y, n)
        })
        .inner
    }

    /// What to look at before cutting.
    fn checklist(ui: &mut Ui, pal: &Palette) {
        w::surface(ui, pal, pal.field, R_CTRL, Margin::symmetric(14, 10), false, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.label(RichText::new(t!("Check before starting")).font(bold(13.0)).color(pal.muted));
            for (icon, line) in [ic::SQUARE_HALF_BOTTOM, ic::CROSSHAIR, ic::HAND_PALM].into_iter().zip(sts_core::desk::checklist()) {
                w::check_line(ui, pal, icon, GREEN, line);
            }
        });
    }

    fn start_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let Some(p) = &self.desk.program else {
            self.desk.confirm_start = false;
            return;
        };
        let (name, st) = (p.name.clone(), self.desk.stats);
        let time = self.desk.est.map(|e| format!("~{}", human(e.total_s))).unwrap_or_else(|| "?".into());
        let q = self.desk.question(&Ask::Start);
        // Warnings above everything else, the rest below the switches
        let (serious, rest): (Vec<_>, Vec<_>) = self.desk.start_notes().into_iter().partition(|i| i.level != Level::Info);
        // A mistyped delay or speed is seen here, before the sheet is spoiled. On a phone held sideways they stand where there is room
        let rows = self.desk.values.map(|v| v.rows());
        let values = |ui: &mut Ui| rows.iter().for_each(|r| w::stats(ui, &pal, r));
        let wide = form == Form::PhoneWide;
        let (mut go, mut cancel) = (false, false);
        let close = Dialog { id: "start", phone: form == Form::Phone, width: dialog_width(form), title: &q.title, sub: &name }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (go, cancel) = Self::answer(ui, &pal, &q, ic::PLAY, Tone::Success);
                return;
            }
            w::halves(ui, wide, |ui, second| {
                if !second {
                    w::stats(ui, &pal, &[(time.clone(), t!("Time")), (length(st.cut_mm), t!("Cut")), (st.pierces.to_string(), t!("Pierces"))]);
                    if !wide {
                        values(ui);
                    }
                    self.notes(ui, &serious);
                    return Self::checklist(ui, &pal);
                }
                w::list(ui, |ui| {
                    w::switch_row(ui, &pal, &mut self.desk.dry_run, t!("Dry run"), t!("The torch stays off, the machine follows the whole path"));
                    if self.desk.sd_ready() {
                        w::switch_row(ui, &pal, &mut self.desk.use_sd, t!("Cut from the SD card"), from_card());
                    }
                });
                if wide {
                    values(ui);
                }
                self.notes(ui, &rest);
            });
        });
        if go {
            self.desk.start_job();
        }
        if go || cancel || close {
            self.desk.confirm_start = false;
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let Some(ask) = self.desk.confirm.clone() else { return };
        let q = self.desk.question(&Ask::Confirm(ask.clone()));
        let (icon, tone) = match ask {
            Confirm::Run(_) => (ic::PLAY, Tone::Success),
            Confirm::Delete(_) => (ic::TRASH, Tone::Danger),
            Confirm::Overwrite(_) => (ic::UPLOAD_SIMPLE, Tone::Primary),
            Confirm::Forget => (ic::X, Tone::Danger),
        };
        let (mut go, mut cancel) = (false, false);
        let close = Dialog { id: "sd-confirm", phone: form == Form::Phone, width: 420.0, title: &q.title, sub: &q.text }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (go, cancel) = Self::answer(ui, &pal, &q, icon, tone);
                return;
            }
            match &ask {
                Confirm::Run(_) => {
                    self.notes(ui, &self.desk.zero_notes());
                    w::note(ui, &pal, ic::CHECK_CIRCLE, GREEN, t!("The job shown in the preview will be cut."));
                    Self::checklist(ui, &pal);
                }
                Confirm::Overwrite(f) => w::list(ui, |ui| w::kv(ui, &pal, t!("Name on card"), file_name(f))),
                Confirm::Delete(_) | Confirm::Forget => {}
            }
        });
        if go {
            self.desk.confirmed(ask);
        }
        if go || cancel || close {
            self.desk.confirm = None;
        }
    }

    fn resume_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let total = self.desk.cut_ix.total();
        let starts = self.desk.cut_ix.contour_starts().to_vec();
        let Some(mut r) = self.desk.resume else { return };
        let max = self.desk.cut_ix.restart_at(total);
        let (mut go, mut cancel) = (false, false);
        let q = self.desk.question(&Ask::Resume);
        let sub = format!("{} {}", q.text, t!("Tap the drawing to move it."));
        let close = Dialog { id: "resume", phone: form == Form::Phone, width: dialog_width(form), title: &q.title, sub: &sub }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (go, cancel) = Self::answer(ui, &pal, &q, ic::PLAY, Tone::Success);
                return;
            }
            let k = self.desk.cut_ix.contour_of(r.d);
            w::halves(ui, form == Form::PhoneWide, |ui, second| {
                if !second {
                    self.notes(ui, &self.desk.resume_notes());
                    if self.desk.zero_moved().is_some()
                        && Btn::new(t!("Put the old zero back")).icon(ic::ARROW_U_UP_LEFT).width(ui.available_width()).enabled(self.desk.can(Act::Move)).show(ui, &pal).clicked()
                    {
                        self.desk.zero_back();
                    }
                    let (short, wide) = (ctx.content_rect().height() < 700.0, ui.available_width());
                    ui.allocate_ui(vec2(wide, if short { 120.0 } else { 200.0 }), |ui| {
                        let resp = self.resume_view.show(ui, &scene(&self.desk, &pal, true, true));
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t!("Drawing of the job")));
                        if let Some((d, _)) = self.resume_view.clicked(&resp).and_then(|p| self.desk.cut_ix.nearest(p)) {
                            r.d = self.desk.cut_ix.restart_at(d);
                        }
                    });
                    w::stats(ui, &pal, &[(format!("{:.1} mm", r.d), t!("Start point")), (format!("{:.0} mm", total - r.d), t!("Remaining")), (format!("{} / {}", k + 1, starts.len()), t!("Contour"))]);
                    return;
                }
                w::slider(ui, &pal, &mut r.d, 0.0..=max, 0.0, t!("Restart point"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let bw = (ui.available_width() - 24.0) / 4.0;
                    for (label, delta) in [("−10", -10.0), ("−1", -1.0), ("+1", 1.0), ("+10", 10.0)] {
                        if Btn::new(label).width(bw).tip("mm").show(ui, &pal).clicked() {
                            r.d = self.desk.cut_ix.restart_at(r.d + delta);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let bw = (ui.available_width() - 16.0) / 3.0;
                    if Btn::new(t!("Previous")).icon(ic::SKIP_BACK).width(bw).tip(t!("Start of the previous contour")).show(ui, &pal).clicked() {
                        r.d = self.desk.cut_ix.previous_start(r.d);
                    }
                    if Btn::new(t!("Next")).icon(ic::SKIP_FORWARD).width(bw).tip(t!("Start of the next contour")).show(ui, &pal).clicked() {
                        r.d = self.desk.cut_ix.next_start(r.d);
                    }
                    if Btn::new(t!("Torch")).icon(ic::CROSSHAIR).width(bw).enabled(self.desk.tool_pos().is_some()).tip(t!("Cut point nearest to the torch")).show(ui, &pal).clicked()
                        && let Some(d) = self.desk.nearest_cut()
                    {
                        r.d = d;
                    }
                });
                w::list(ui, |ui| {
                    w::switch_row(ui, &pal, &mut self.desk.set.resume_along_path, t!("Travel along the finished cut"), t!("Travels with the torch off and avoids tipped-up parts"));
                });
                self.lock_note(ui, Act::Move);
            });
        });
        if close || cancel || go {
            self.resume_view.fit_next(); // for the next time, perhaps with another file
        }
        if close || cancel {
            self.desk.resume = None;
        } else if go {
            self.desk.start_resume(r.d);
        } else {
            self.desk.resume = Some(r);
        }
    }

    /// A backup of the board settings was opened: shows what would change.
    fn restore_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let changes = self.desk.restore.clone().unwrap_or_default();
        let (mut yes, mut no) = (false, false);
        let q = self.desk.question(&Ask::Restore);
        let close = Dialog { id: "restore", phone: form == Form::Phone, width: 460.0, title: &q.title, sub: &q.text }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (yes, no) = Self::answer(ui, &pal, &q, ic::FILE_ARROW_UP, Tone::Primary);
                return;
            }
            w::list(ui, |ui| {
                for c in &changes {
                    w::kv(ui, &pal, &c.name(), format!("{} → {}", c.now, c.new));
                }
            });
        });
        if yes {
            self.desk.restore_now();
        } else if no || close {
            self.desk.restore = None;
        }
    }

    /// The other device is sending a job line by line (no SD card): control can be taken only by stopping the job.
    fn take_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let q = self.desk.question(&Ask::Take);
        let (mut yes, mut no) = (false, false);
        let close = Dialog { id: "takeover", phone: form == Form::Phone, width: 420.0, title: &q.title, sub: "" }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (yes, no) = Self::answer(ui, &pal, &q, ic::HAND_POINTING, Tone::Danger);
                return;
            }
            w::note(ui, &pal, ic::WARNING, YELLOW, &q.text);
        });
        if yes {
            self.desk.take_control(Take::Stop);
        } else if no || close {
            self.desk.take_ask = false;
        }
    }

    /// Closing the window, or leaving the app on a phone, was asked for while a job runs; or quitting it there, which is always asked about.
    fn close_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let q = self.desk.question(match self.leave {
            _ if self.quit_ask => &Ask::Quit,
            Some(_) => &Ask::Leave,
            None => &Ask::Close,
        });
        let alone = !self.desk.running() || self.desk.ctl.as_ref().is_some_and(|c| c.sd_running());
        let (mut yes, mut no) = (false, false);
        let close = Dialog { id: "closing", phone: form == Form::Phone, width: 420.0, title: &q.title, sub: "" }.show_with(ctx, &pal, |ui, foot| {
            if foot {
                (yes, no) = Self::answer(ui, &pal, &q, ic::X, Tone::Danger);
                return;
            }
            let (icon, color) = if alone { (ic::INFO, BLUE) } else { (ic::WARNING, YELLOW) };
            w::note(ui, &pal, icon, color, &q.text);
        });
        if yes {
            if self.quit_ask {
                self.quit(true);
            } else if let Some(leave) = self.leave {
                self.desk.leave();
                leave();
            } else {
                self.close_ok = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if yes || no || close {
            self.close_ask = false;
            self.quit_ask = false;
        }
    }

    fn connect_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let connected = self.desk.ctl.as_ref().map(|c| (c.transport_name(), c.board.clone(), c.firmware_label()));
        let sub = match (&connected, sts_core::USB) {
            (None, true) => t!("Plug the board in with the USB cable or enter the machine on the network."),
            (None, false) => t!("Enter the network address of the machine."),
            _ => "",
        };
        let title = if connected.is_some() { t!("Connection") } else { t!("Connect to the machine") };
        let close = Dialog { id: "connect", phone: form == Form::Phone, width: dialog_width(form), title, sub }.show(ctx, &pal, |ui| {
            if let Some((name, board, fw)) = &connected {
                w::list(ui, |ui| {
                    w::kv(ui, &pal, t!("Connected"), name.clone());
                    w::kv(ui, &pal, t!("Board"), board.clone().unwrap_or_else(|| t!("Reading").into()));
                    w::kv(ui, &pal, t!("Firmware"), fw.clone().unwrap_or_else(|| t!("Reading").into()));
                });
                if self.desk.ctl.as_ref().and_then(|c| c.role()) == Some(&sts_core::Role::Mine)
                    && Btn::new(t!("Release control")).icon(ic::LOCK_SIMPLE_OPEN).size(ui.available_width(), 44.0).enabled(self.desk.can(Act::ReleaseControl)).show(ui, &pal).clicked()
                {
                    if let Some(c) = self.desk.ctl.as_mut() {
                        c.release_control();
                    }
                    self.desk.connect_open = false;
                }
                if Btn::new(t!("Disconnect")).icon(ic::PLUGS).size(ui.available_width(), 44.0).enabled(self.desk.can(Act::Disconnect)).show(ui, &pal).clicked() {
                    self.desk.disconnect();
                    self.desk.connect_open = false;
                }
                return;
            }
            let wide = form == Form::PhoneWide;
            w::halves(ui, wide, |ui, second| {
                if second {
                    self.connect_network(ui);
                } else {
                    self.connect_usb(ui);
                }
                if second != wide {
                    self.connect_trial(ui);
                }
            });
        });
        if close {
            self.desk.close_connect();
        }
    }

    /// Boards on the USB cable.
    fn connect_usb(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        if sts_core::USB {
            w::title_row(ui, &pal, ic::USB, t!("USB cable"));
            if self.desk.boot_drive {
                let mut go = false;
                w::list(ui, |ui| go = Item::new(ic::DOWNLOAD_SIMPLE, t!("Board is in update mode"), t!("Load the firmware to use it")).show(ui, &pal).clicked());
                if go {
                    self.page = Page::System;
                    self.desk.connect_open = false;
                }
            } else if self.desk.ports.is_empty() {
                w::note(
                    ui,
                    &pal,
                    ic::USB,
                    BLUE,
                    if cfg!(target_os = "android") {
                        t!("No board found. Plug it in with an OTG adapter; on some phones OTG is also turned on in the settings.")
                    } else {
                        t!("No board found. It appears here when plugged in. If not, try another cable, some only charge.")
                    },
                );
            } else {
                let ports = self.desk.ports.clone();
                let mut open = None;
                w::list(ui, |ui| {
                    for p in &ports {
                        if Item::new(if p.ours { ic::CPU } else { ic::USB }, &p.label, &p.path).show(ui, &pal).clicked() {
                            open = Some(p.path.clone());
                        }
                    }
                });
                if let Some(p) = open {
                    self.desk.set.last_port = p;
                    self.desk.connect_serial();
                }
            }
            ui.add_space(6.0);
        }
    }

    /// A machine on the network.
    fn connect_network(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        w::title_row(ui, &pal, ic::WIFI_HIGH, t!("Network"));
        if let Some(r) = self.desk.pair_why {
            if self.desk.for_the_button() {
                w::note(ui, &pal, ic::LOCK_SIMPLE, YELLOW, t!("Waiting for the pair button on the machine. This device connects by itself as soon as it is pressed."));
            } else {
                w::note(ui, &pal, ic::LOCK_SIMPLE, YELLOW, sts_core::remote::refusal_text(r));
            }
        }
        let line = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui, f32)| {
            ui.horizontal(|ui| {
                let fw = ui.available_width() - 124.0;
                ui.allocate_ui_with_layout(vec2(116.0, w::H_MD), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(116.0);
                    ui.add(egui::Label::new(RichText::new(label).color(pal.muted)).wrap());
                });
                add(ui, fw);
            });
        };
        let field = |hint, width, mono| w::Field { hint, width, height: w::H_MD, mono, secret: false, enabled: true };
        line(ui, t!("Machine address"), &mut |ui, w| {
            let r = field("sts17.local", w, false).show(ui, &pal, &mut self.desk.set.wifi_addr);
            // The link in the QR holds both the address and the code
            if r.changed() && self.desk.set.wifi_addr.contains(sts_core::Secret::LINK) {
                self.desk.take_link(&self.desk.set.wifi_addr.clone());
            }
        });
        line(ui, t!("This device"), &mut |ui, w| {
            field(t!("Workshop PC"), w, false).show(ui, &pal, &mut self.desk.set.device_name);
        });
        line(ui, t!("Code"), &mut |ui, w| {
            if let Some(link) = field(t!("First time only"), w, true).show_code(ui, &pal, &mut self.desk.pair_code) {
                self.desk.take_link(&link);
            }
        });
        w::hint(ui, &pal, t!("For the first connection press the pair button on the machine and enter the code from the label within 2 minutes."));
        if self.desk.for_the_button() {
            if Btn::new(t!("Cancel")).icon(ic::X).size(ui.available_width(), 44.0).show(ui, &pal).clicked() {
                self.desk.stop_calling();
            }
            return;
        }
        let calling = self.desk.calling();
        if Btn::new(if calling { t!("Connecting") } else { t!("Connect over the network") })
            .icon(ic::WIFI_HIGH)
            .size(ui.available_width(), 44.0)
            .tone(Tone::Primary)
            .enabled(!calling && !self.desk.set.wifi_addr.trim().is_empty())
            .show(ui, &pal)
            .clicked()
        {
            self.desk.connect_net();
        }
    }

    /// The machines that are not real.
    fn connect_trial(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        ui.add_space(6.0);
        w::list(ui, |ui| {
            if Item::new(ic::FLASK, t!("Virtual machine"), t!("Try everything without a board")).show(ui, &pal).clicked() {
                self.desk.connect_virtual();
            }
            if (self.desk.bench_here || self.open_inside.is_some()) && Item::new(ic::CUBE, t!("Virtual bench"), t!("3D test machine")).show(ui, &pal).clicked() {
                self.connect_bench();
            }
        });
    }

    fn files_dialog(&mut self, ctx: &egui::Context, form: Form) {
        let pal = self.pal;
        let mut pick: Option<std::path::PathBuf> = None;
        let mut cd: Option<std::path::PathBuf> = None;
        let (mut up, mut ask) = (false, false);
        self.desk.files.follow();
        let dir = self.desk.files.dir.display().to_string();
        let close = Dialog { id: "files", phone: form == Form::Phone, width: 500.0, title: t!("Open file"), sub: &dir }.show(ctx, &pal, |ui| {
            if let Some(e) = &self.desk.files.error {
                w::note(ui, &pal, ic::WARNING, YELLOW, &t!("{}. Allow file access on Android or put the file in the Downloads folder.", e));
            }
            if !self.desk.files.allowed {
                w::note(ui, &pal, ic::WARNING, YELLOW, t!("The phone shows this app only folders, not the files in them. Allow access to all files on the page that opens, then come back."));
                ask = Btn::new(t!("Allow file access")).icon(ic::FOLDER_OPEN).tone(Tone::Primary).size(ui.available_width(), 44.0).show(ui, &pal).clicked();
            }
            w::list(ui, |ui| {
                if self.desk.files.dir.parent().is_some() && Item::new(ic::ARROW_BEND_LEFT_UP, t!("Parent folder"), "").trailing("").show(ui, &pal).clicked() {
                    up = true;
                }
                for e in &self.desk.files.entries {
                    let size = if e.is_dir { String::new() } else { size_text(e.size) };
                    let item = Item::new(if e.is_dir { ic::FOLDER } else { ic::FILE_TEXT }, &e.name, &size).trailing(if e.is_dir { ic::CARET_RIGHT } else { "" });
                    if item.show(ui, &pal).clicked() {
                        *(if e.is_dir { &mut cd } else { &mut pick }) = Some(e.path.clone());
                    }
                }
            });
            if self.desk.files.entries.is_empty() && self.desk.files.error.is_none() && self.desk.files.allowed {
                w::empty(ui, &pal, ic::FOLDER_OPEN, t!("No cutting files"), t!("No MPG, CAM, NC or G-code files in this folder."));
            }
        });
        if close {
            self.desk.files.open = false;
        }
        if ask && let Err(e) = sts_core::files::ask() {
            self.desk.fail(t!("The settings of the phone could not be opened: {}", e));
        }
        if up {
            self.desk.files.up();
        }
        if let Some(d) = cd {
            self.desk.files.cd(d);
        }
        if let Some(p) = pick {
            self.desk.files.open = false;
            self.desk.open_path(&p.to_string_lossy());
        }
    }

    pub fn notes(&self, ui: &mut Ui, notes: &[Issue]) {
        for i in notes {
            let (icon, c) = match i.level {
                Level::Error => (ic::X_CIRCLE, RED),
                Level::Warn => (ic::WARNING, YELLOW),
                Level::Info => (ic::INFO, BLUE),
            };
            w::note(ui, &self.pal, icon, c, &i.text);
        }
    }

    /// What the core says about the state of things; nothing is drawn for nothing.
    pub fn said(&self, ui: &mut Ui, note: Option<Note>) {
        let Some(n) = note else { return };
        let (icon, c) = match n.tone {
            Mood::Good => (ic::CHECK_CIRCLE, GREEN),
            Mood::Bad => (ic::X_CIRCLE, RED),
            Mood::Warn | Mood::Cut => (ic::WARNING, YELLOW),
            Mood::Move => (ic::CLOCK, BLUE),
            Mood::Quiet => (ic::INFO, BLUE),
        };
        w::note(ui, &self.pal, icon, c, &n.text);
    }

    fn draw_toast(&mut self, ctx: &egui::Context, form: Form) {
        let Some(m) = self.desk.msg.clone() else { return };
        let (text, color, until) = (m.text, self.color(m.tone), m.until);
        if self.desk.now > until {
            self.desk.msg = None;
            return;
        }
        let pal = self.pal;
        let icon = match m.tone {
            Mood::Good => ic::CHECK_CIRCLE,
            Mood::Bad => ic::WARNING_OCTAGON,
            _ => ic::WARNING,
        };
        // Never over STOP: beside the panel it is in, or above the bar it is in
        let window = ctx.content_rect();
        let room = match self.stop_at.take() {
            Some(stop) if form == Form::Side => window.with_max_x(stop.left()),
            Some(stop) => egui::Rect::from_min_max(window.min, stop.right_top() + vec2(12.0, 14.0)),
            None if form == Form::Phone => window.with_max_y(window.bottom() - 44.0), // above the pages
            None => window,
        };
        // The answers of a dialog are at its bottom: while one is open the message is at the top
        let (pivot, at) = if self.dialog_open() { (egui::Align2::CENTER_TOP, window.center_top() + vec2(0.0, 8.0)) } else { (egui::Align2::CENTER_BOTTOM, room.center_bottom() - vec2(0.0, 28.0)) };
        egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Tooltip).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
            let max = (room.width() - 24.0).min(520.0);
            let g = ui.painter().layout(text.clone(), egui::FontId::proportional(14.0), pal.text, max - 92.0);
            let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 92.0, g.size().y.max(24.0) + 20.0), egui::Sense::hover());
            let p = ui.painter();
            let mut sh = pal.elevation();
            sh.color = egui::Color32::from_black_alpha(if pal.dark { 170 } else { 50 });
            p.add(sh.as_shape(rect, 14));
            p.rect_filled(rect, 14.0, pal.card);
            w::ring(p, rect, 14.0, pal.ring_strong);
            p.text(egui::pos2(rect.left() + 24.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, egui::FontId::new(19.0, fill_family()), pal.ink(color));
            p.galley(egui::pos2(rect.left() + 42.0, rect.center().y - g.size().y / 2.0), g, pal.text);
            let x = egui::Rect::from_center_size(egui::pos2(rect.right() - 24.0, rect.center().y), vec2(34.0, 34.0));
            let r = ui.interact(x, ui.scope_id().with("x"), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().text(x.center(), egui::Align2::CENTER_CENTER, ic::X, egui::FontId::proportional(14.0), if r.hovered() { pal.text } else { pal.muted });
            if r.clicked() {
                self.desk.msg = None;
            }
        });
        if until.is_finite() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sizes_read_naturally() {
        assert_eq!(size_text(812), "812 bytes");
        assert_eq!(size_text(12_700), "12.4 KB");
        assert_eq!(size_text(3 * 1_048_576), "3.0 MB");
    }

    #[test]
    fn forms_by_screen_size() {
        assert_eq!(form(vec2(390.0, 844.0)), Form::Phone); // upright phone
        assert_eq!(form(vec2(844.0, 390.0)), Form::PhoneWide); // phone held sideways
        assert_eq!(form(vec2(820.0, 1180.0)), Form::Stack); // upright tablet
        assert_eq!(form(vec2(1180.0, 820.0)), Form::Side); // tablet held sideways
        assert_eq!(form(vec2(1000.0, 1000.0)), Form::Side); // square
        assert_eq!(form(vec2(1920.0, 1080.0)), Form::Side);
        assert!(side_width(vec2(1000.0, 1000.0)) > side_width(vec2(1920.0, 1080.0)) - 1.0);
    }
}
