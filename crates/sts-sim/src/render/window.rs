//! Window of the virtual bench: 3D picture on the left, faults and events on the right. The app runs separately and connects over "USB".

use crate::bench::{Bench, Options};
use crate::design::Design;
use crate::marks::{Marking, Request};
use crate::scene::{Merged, OrbitCamera, Scene, View, merge, move_to};
use crate::shape::to_world;
use crate::sound::{Ear, Sound};
use crate::spec::Spec;
use crate::world::Severity;
use egui::{Color32, Margin, RichText, ScrollArea, Sense, Ui, vec2};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;
use sts_core::estimate::coord;
#[cfg(not(target_os = "android"))]
use sts_core::record::Recording;
use sts_core::t;
use sts_ui::app::{Gl, Inside};
#[cfg(not(target_os = "android"))]
use sts_ui::picker::Pickers;
use sts_ui::theme::{self, BLUE, Palette, RED, YELLOW, bold};
use sts_ui::widgets::{self as w, Btn, Tone, ic};

/// Gap between the buttons over the picture, and their margin.
const GAP: i8 = 6;

type Shared = Arc<Mutex<Bench>>;

thread_local! {
    /// three-d objects live only on the drawing thread.
    static SCENE: RefCell<Option<(Scene, Shown)>> = const { RefCell::new(None) };
}

/// What is in the scene: rebuilt when it changes.
#[derive(Clone, Default)]
struct Shown {
    /// A machine drawn elsewhere; the built-in parts if there is none.
    drawing: Option<Arc<Design>>,
    parts: Arc<Vec<Merged>>,
    /// Goes up when the model or the marks change.
    version: u32,
    selected: Option<Arc<str>>,
}

/// The bench in a window of its own.
pub fn open_window(t: Bench) -> Result<(), String> {
    let size = std::env::var("STS_WINDOW").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))).unwrap_or([1400.0f32, 860.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(t!("STS17 virtual bench")).with_inner_size(size).with_min_inner_size([360.0, 520.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let bench = BenchView::new(t);
    eframe::run_native(
        "sts-bench",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(theme::fonts());
            theme::apply(&cc.egui_ctx, &Palette::new(true));
            Ok(Box::new(bench))
        }),
    )
    .map_err(|e| t!("The window could not be opened: {}", e))
}

/// The bench as a page of the app, where an app has only one window (Android).
pub fn open_inside() -> Result<Box<dyn Inside>, String> {
    // Empty on a computer, where the models are files
    let built_in: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/machines.rs"));
    if let Some(data) = sts_core::data_dir().filter(|_| !built_in.is_empty()) {
        crate::spec::unpack(&data.join("machines"), built_in)?;
    }
    Ok(Box::new(BenchView::new(Bench::new(Spec::preferred(), Options::default())?)))
}

impl Inside for BenchView {
    fn ui(&mut self, ui: &mut Ui, gl: Option<&Gl>, pal: Palette) {
        self.pal = pal;
        self.draw(ui, gl);
    }
}

/// STS_VIEW=torch|top: for taking screenshots.
fn initial_view() -> View {
    match std::env::var("STS_VIEW").as_deref() {
        Ok("torch") => View::Torch,
        Ok("top") => View::Top,
        _ => View::Overview,
    }
}

fn locked(t: &Shared) -> MutexGuard<'_, Bench> {
    t.lock().unwrap_or_else(|e| e.into_inner())
}

/// A machine that has been read, with its parts ready for the graphics card.
type Loaded = Result<(Design, Vec<Merged>), String>;

#[cfg(not(target_os = "android"))]
enum Pick {
    Firmware,
    Recording,
}

pub struct BenchView {
    t: Shared,
    /// The firmware runs on a thread of its own: cutting does not stall when the window is minimised or drawing slows down.
    work: Option<JoinHandle<()>>,
    closing: Arc<AtomicBool>,
    pal: Palette,
    eye: OrbitCamera,
    error: Option<String>,
    shown: Shown,
    /// The machine being read on a thread of its own: a drawing takes seconds on a phone.
    loading: Option<Receiver<Loaded>>,
    /// Whether marking parts is open.
    marking: Option<Marking>,
    models: Vec<(String, PathBuf)>,
    /// The system's file dialogs, and whether one asks for a firmware or a recording.
    #[cfg(not(target_os = "android"))]
    pickers: Pickers<Pick>,
    /// The panel under the picture on an upright screen.
    sheet: w::Sheet,
    /// None if there is no sound device.
    sound: Option<Sound>,
}

impl Drop for BenchView {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        let _ = self.work.take().map(JoinHandle::join);
        SCENE.with_borrow_mut(|s| *s = None);
    }
}

impl eframe::App for BenchView {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.draw(ui, frame.gl());
    }
}

impl BenchView {
    pub fn new(t: Bench) -> Self {
        let eye = OrbitCamera::new(initial_view(), &t.d.t);
        let (t, closing): (Shared, _) = (Arc::new(Mutex::new(t)), Arc::new(AtomicBool::new(false)));
        let sound = Sound::open();
        let work = std::thread::spawn({
            let (t, closing, ear) = (t.clone(), closing.clone(), sound.as_ref().map(Sound::ear));
            move || {
                while !closing.load(Ordering::Relaxed) {
                    let mut k = locked(&t);
                    let busy = k.step();
                    if let Some(ear) = &ear {
                        ear.listen(&k.d);
                    }
                    drop(k);
                    if !busy {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            }
        });
        let mut p = Self {
            t,
            work: Some(work),
            closing,
            pal: Palette::new(true),
            eye,
            error: None,
            shown: Shown::default(),
            loading: None,
            marking: None,
            models: Spec::all(),
            #[cfg(not(target_os = "android"))]
            pickers: Pickers::default(),
            sheet: w::Sheet::default(),
            sound,
        };
        p.open_drawing();
        p
    }

    fn draw(&mut self, ui: &mut Ui, gl: Option<&Gl>) {
        self.watch_loading();
        #[cfg(not(target_os = "android"))]
        self.watch_pickers(ui.ctx());
        let size = ui.available_size();
        if size.x > size.y {
            let card = egui::Frame::new().fill(self.pal.bg).inner_margin(Margin::same(12));
            egui::Panel::right("right").exact_size((size.x * 0.4).min(348.0)).resizable(false).frame(card).show(ui, |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.cards(ui)));
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ui, |ui| self.show_scene(ui, gl));
        } else {
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(area, 0.0, self.pal.bg);
            let (top, down) = self.sheet.place(ui, &self.pal, area, 0.0, size.y * 0.45);
            let picture = area.with_max_y(top);
            if picture.height() > 40.0 {
                self.show_scene(&mut ui.new_child(egui::UiBuilder::new().max_rect(picture)), gl);
            }
            if !down {
                let mut sheet = self.sheet;
                sheet.body(ui, area.with_min_y(top + w::HANDLE).shrink2(vec2(12.0, 0.0)), false, |ui| self.cards(ui));
                self.sheet = sheet;
            }
        }
        let live = SCENE.with_borrow(|s| s.as_ref().is_none_or(|(s, _)| s.live()));
        ui.ctx().request_repaint_after(Duration::from_millis(if live { 16 } else { 100 }));
    }

    fn show_scene(&mut self, ui: &mut Ui, gl: Option<&Gl>) {
        let (r, replies) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if self.loading.is_some() && self.marking.is_none() {
            let c = r.center();
            egui::Spinner::new().color(theme::ORANGE).paint_at(ui, egui::Rect::from_center_size(c - vec2(0.0, 22.0), vec2(36.0, 36.0)));
            ui.painter().text(c + vec2(0.0, 18.0), egui::Align2::CENTER_CENTER, t!("Loading the machine"), bold(15.0), self.pal.text);
            return;
        }
        let d = replies.drag_delta();
        if let Some(two) = ui.input(|i| i.multi_touch()) {
            self.eye.pan(two.translation_delta.x, two.translation_delta.y, r.aspect_ratio());
        } else if replies.dragged_by(egui::PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
            self.eye.orbit(d.x, d.y);
        } else if replies.dragged() {
            self.eye.pan(d.x, d.y, r.aspect_ratio());
        }
        if replies.hovered() {
            self.eye.zoom(ui.input(|i| i.smooth_scroll_delta().y + (i.zoom_delta() - 1.0) * 400.0));
        }
        let Some(gl) = gl.cloned() else {
            self.error = Some(t!("The 3D picture needs OpenGL").into());
            return;
        };
        if let (Some(i), Some(z)) = (&mut self.marking, &self.shown.drawing) {
            if let Some(p) = replies.interact_pointer_pos().filter(|_| replies.clicked()) {
                let k = locked(&self.t);
                let place = (k.d.x, k.d.y, k.d.z);
                let camera = self.eye.camera(three_d::Viewport::new_at_origo(r.width() as u32, r.height() as u32), to_world(place.0, place.1, place.2));
                let points = three_d::PhysicalPoint { x: p.x - r.left(), y: r.bottom() - p.y };
                i.selected = z.pick_part(camera.position_at_pixel(points), camera.view_direction_at_pixel(points), |h| move_to(h, place, z.origin)).map(|v| z.geo[v].name().clone());
            }
            self.shown.selected = i.selected.clone();
        }
        let (t, eye, shown, ear) = (self.t.clone(), self.eye, self.shown.clone(), self.sound.as_ref().map(Sound::ear));
        ui.painter().add(egui::PaintCallback {
            rect: r,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(move |info, _| SCENE.with_borrow_mut(|s| draw(s, &gl, &t, &eye, &shown, ear.as_ref(), &info)))),
        });

        let pal = self.pal;
        let mut corners = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(12.0)));
        egui::Frame::new().fill(pal.bg).corner_radius(theme::R_CTRL + GAP as u8).inner_margin(GAP).show(&mut corners, |ui| {
            ui.spacing_mut().item_spacing.x = f32::from(GAP);
            ui.horizontal(|ui| {
                for (b, name) in [(View::Overview, t!("Overview")), (View::Torch, t!("Torch")), (View::Top, t!("Top"))] {
                    if Btn::new(name).selected(self.eye.view == b).width(84.0).height(36.0).show(ui, &pal).clicked() {
                        self.eye = OrbitCamera::new(b, &locked(&self.t).d.t);
                    }
                }
                if let Some(s) = &mut self.sound {
                    let (icon, tip) = if s.on() { (ic::SPEAKER_HIGH, t!("Turn the sound off")) } else { (ic::SPEAKER_SLASH, t!("Turn the sound on")) };
                    if Btn::new("").icon(icon).height(36.0).tip(tip).show(ui, &pal).clicked() {
                        s.turn(!s.on());
                    }
                }
            });
        });
        let k = locked(&self.t);
        let d = &k.d;
        let status = format!("X {}   Y {}   Z {:.1}   {}", coord(d.x), coord(d.y), d.z, t!("{} mm/min", format!("{:.0}", d.speed)));
        let p = ui.painter();
        p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 44.0), r.max), 0.0, Color32::from_black_alpha(130));
        p.text(r.left_bottom() + vec2(18.0, -13.0), egui::Align2::LEFT_BOTTOM, status, bold(14.0), Color32::from_gray(225));
        if r.width() > 760.0 {
            p.text(r.right_bottom() + vec2(-18.0, -13.0), egui::Align2::RIGHT_BOTTOM, t!("Drag: turn   Shift: pan   Wheel: zoom"), egui::FontId::proportional(12.0), Color32::from_gray(150));
        }
    }

    fn cards(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let shared = self.t.clone();
        let mut k = locked(&shared);
        ui.spacing_mut().item_spacing.y = 10.0;
        if let Some(h) = &self.error {
            w::note(ui, &pal, ic::WARNING, RED, h);
        }
        if let (Some(i), Some(z)) = (&mut self.marking, self.shown.drawing.clone()) {
            match i.panel(ui, &pal, &z) {
                Some(Request::Mark(rule)) => {
                    let mut z = (*z).clone();
                    self.check(z.set_mark(rule));
                    self.shown.drawing = Some(Arc::new(z.clone()));
                    self.load(move || Ok(z)); // the old picture stays until the new one is ready
                }
                Some(Request::Done) => {
                    self.marking = None;
                    self.shown.selected = None;
                }
                None => {}
            }
            return;
        }
        self.status(ui, &mut k);
        if k.playback().is_none() {
            self.faults(ui, &mut k);
        }
        self.sheet_card(ui, &mut k);
        w::card_titled(ui, &pal, ic::LIST_BULLETS, t!("Events"), |ui| {
            if k.d.events.is_empty() {
                w::hint(ui, &pal, t!("Nothing has happened yet"));
            }
            w::list_area(ui).id_salt("events").show(ui, |ui| {
                for o in k.d.events.iter().rev().take(200) {
                    let c = match o.severity {
                        Severity::Info => pal.muted,
                        Severity::Warning => pal.ink(YELLOW),
                        Severity::Error => pal.ink(RED),
                    };
                    ui.horizontal_top(|ui| {
                        ui.add_sized([46.0, 16.0], egui::Label::new(RichText::new(format!("{:.1}", o.us as f64 / 1e6)).size(12.0).color(pal.faint)));
                        ui.add(egui::Label::new(RichText::new(&o.label).size(12.5).color(c)).wrap());
                    });
                }
            });
        });
    }

    fn status(&mut self, ui: &mut Ui, k: &mut Bench) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::CUBE, &k.d.t.name.clone(), |ui| {
            if let Some((current, last)) = k.playback() {
                w::kv(ui, &pal, t!("Machine recording"), format!("{} / {} s", current / 1000, last / 1000));
                w::progress(ui, &pal, current as f32 / last.max(1) as f32, BLUE);
                if Btn::new(t!("Close the recording")).width(ui.available_width()).show(ui, &pal).clicked() {
                    self.check(k.power(true));
                }
            } else {
                w::kv(ui, &pal, t!("Board"), if k.has_power() { t!("Running") } else { t!("Off") });
                w::kv(ui, &pal, t!("App"), if k.app_connected() { t!("Connected") } else { t!("Connect > Virtual bench") });
            }
            if let Some((code, opened)) = k.net_code() {
                w::kv(ui, &pal, t!("Code"), code);
                if Btn::new(if opened { t!("Pairing is open") } else { t!("Pairing button") })
                    .icon(ic::WIFI_HIGH)
                    .selected(opened)
                    .width(ui.available_width())
                    .tip(t!("The button on the machine: one new device can pair within 2 minutes"))
                    .show(ui, &pal)
                    .clicked()
                {
                    k.pair();
                }
            }
            let o = &k.d.totals;
            w::kv(ui, &pal, t!("Cut"), sts_core::estimate::length(o.cut_mm));
            w::kv(ui, &pal, t!("Pierces / parts"), format!("{} / {}", o.pierce, k.d.sheet.parts.len()));
            if o.lost_steps > 0 {
                w::kv(ui, &pal, t!("Lost steps"), o.lost_steps.to_string());
            }
            self.model(ui, k);
            let mut speed = k.speed();
            if w::segmented(ui, &pal, &mut speed, &[(1.0, "1x"), (4.0, "4x"), (16.0, "16x")], true) {
                k.set_speed(speed);
            }
            // There is no system file dialog on Android
            #[cfg(not(target_os = "android"))]
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 8.0) / 2.0;
                let now = ui.input(|i| i.time);
                let mut pick = |dialog: rfd::AsyncFileDialog, what| self.pickers.open(async { Some(dialog.pick_file().await?.path().into()) }, what, now);
                if Btn::new("Firmware").icon(ic::CPU).width(width).tip(t!("Try a newly built firmware (output of sim/native/build.sh)")).show(ui, &pal).clicked() {
                    pick(rfd::AsyncFileDialog::new().set_title(t!("Choose the firmware")), Pick::Firmware);
                }
                if Btn::new(t!("Open recording")).icon(ic::PLAY_CIRCLE).width(width).tip(t!("Play the recording of the real machine")).show(ui, &pal).clicked() {
                    pick(rfd::AsyncFileDialog::new().add_filter(t!("Machine recording"), &["rec"]), Pick::Recording);
                }
            });
        });
    }

    /// The machine goes on while the dialog is open; what was picked is taken here.
    #[cfg(not(target_os = "android"))]
    fn watch_pickers(&mut self, ctx: &egui::Context) {
        let Some((path, what)) = self.pickers.answer(ctx) else { return };
        let t = self.t.clone();
        let mut k = locked(&t);
        self.check(match what {
            Pick::Firmware => k.firmware(path),
            Pick::Recording => std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|m| Recording::parse(&m)).map(|r| k.play(r)),
        });
    }

    fn model(&mut self, ui: &mut Ui, k: &mut Bench) {
        let pal = self.pal;
        if self.models.len() > 1 {
            w::row(ui, &pal, "Model", t!("Changing it starts with a new sheet"), |ui| {
                let mut i = self.models.iter().position(|(name, _)| *name == k.d.t.name).unwrap_or(usize::MAX);
                let names: Vec<_> = self.models.iter().enumerate().map(|(i, (name, _))| (i, name.as_str())).collect();
                if w::select(ui, "Model", &mut i, &names, 150.0) {
                    let route = self.models[i].1.clone();
                    let r = self.pick_model(k, &route);
                    self.error = r.err().or(self.error.take());
                }
            });
        }
        if self.shown.drawing.is_some() && Btn::new(t!("Mark parts")).icon(ic::TAG).width(ui.available_width()).tip(t!("Which part is a motor, which one is the torch")).show(ui, &pal).clicked() {
            self.marking = self.shown.drawing.as_deref().map(Marking::new);
        }
    }

    fn pick_model(&mut self, k: &mut Bench, route: &Path) -> Result<(), String> {
        self.error = None;
        k.machine(Spec::read_from(route)?)?;
        self.eye = OrbitCamera::new(self.eye.view, &k.d.t);
        self.read_drawing(k);
        Ok(())
    }

    fn open_drawing(&mut self) {
        let t = self.t.clone();
        self.read_drawing(&mut locked(&t));
    }

    /// Starts reading the drawing of the model; a model without one has the built-in parts.
    fn read_drawing(&mut self, k: &mut Bench) {
        if k.d.t.design.is_none() {
            self.loading = None;
            return self.show_drawing(None);
        }
        let t = k.d.t.clone();
        self.load(move || Design::read_from(&t).unwrap_or_else(|| Err(String::new())));
    }

    /// Gets a machine ready to be drawn while the window goes on.
    fn load(&mut self, read: impl FnOnce() -> Result<Design, String> + Send + 'static) {
        let (tx, rx) = channel();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(read().map(|z| {
                let parts = merge(&z);
                (z, parts)
            }));
        });
    }

    /// Shows the machine once it is ready; if it could not be read the built-in parts are drawn and the reason is shown.
    fn watch_loading(&mut self) {
        let Some(answer) = self.loading.as_ref().map(Receiver::try_recv) else { return };
        let z = match answer {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(t!("The drawing could not be read").into()),
            Ok(z) => z,
        };
        self.loading = None;
        match z {
            Ok((z, parts)) => {
                // After a mark they were already said when the drawing was read
                if self.marking.is_none() {
                    let mut k = locked(&self.t);
                    z.warnings.iter().for_each(|u| k.d.event(Severity::Warning, u.clone()));
                }
                self.show_drawing(Some((z, parts)));
            }
            Err(e) => {
                self.error = Some(e);
                self.show_drawing(None);
            }
        }
    }

    fn show_drawing(&mut self, z: Option<(Design, Vec<Merged>)>) {
        let (drawing, parts) = z.unzip();
        self.shown.drawing = drawing.map(Arc::new);
        self.shown.parts = Arc::new(parts.unwrap_or_default());
        self.shown.version += 1;
    }

    fn check(&mut self, r: Result<(), String>) {
        self.error = r.err();
    }

    fn faults(&mut self, ui: &mut Ui, k: &mut Bench) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::LIGHTNING, t!("Try a fault"), |ui| {
            let width = ui.available_width();
            let estop = k.estop_pressed();
            if Btn::new(if estop { t!("Twist to release the emergency stop") } else { t!("EMERGENCY STOP") })
                .icon(ic::HAND_PALM)
                .tone(if estop { Tone::Neutral } else { Tone::Danger })
                .width(width)
                .height(46.0)
                .show(ui, &pal)
                .clicked()
            {
                k.estop(!estop);
            }
            let half = (width - 8.0) / 2.0;
            ui.horizontal(|ui| {
                let plugged = k.cable_plugged();
                if Btn::new(if plugged { t!("Pull the cable") } else { t!("Plug in the cable") }).icon(ic::USB).selected(!plugged).width(half).show(ui, &pal).clicked() {
                    k.cable(!plugged);
                }
                let on = k.has_power();
                if Btn::new(if on { t!("Cut the power") } else { t!("Restore the power") }).icon(ic::PLUG).selected(!on).width(half).show(ui, &pal).clicked() {
                    let r = k.power(!on);
                    self.check(r);
                }
            });
            ui.horizontal(|ui| {
                if Btn::new(t!("Put out the arc")).icon(ic::FIRE).width(half).enabled(k.d.torch).show(ui, &pal).clicked() {
                    k.break_arc();
                }
                if Btn::new(t!("Jam the motor")).icon(ic::GEAR).width(half).tip(t!("One gantry motor loses 5 mm worth of steps")).show(ui, &pal).clicked() {
                    k.jam(5.0);
                }
            });
            let mut person = k.d.person;
            if w::switch_row(ui, &pal, &mut person, t!("Someone is in the area"), t!("Someone walks into where the area sensor would be")) {
                k.person(person);
            }
        });
    }

    fn sheet_card(&mut self, ui: &mut Ui, k: &mut Bench) {
        let pal = self.pal;
        w::card_titled(ui, &pal, ic::SQUARE, t!("Sheet"), |ui| {
            let old = k.d.t.sheet;
            let mut o = old;
            let [max_x, max_y] = k.d.t.table_size();
            w::row(ui, &pal, t!("Length x width"), &t!("At most {:.0} x {:.0}", max_x, max_y), |ui| {
                w::num(ui, &pal, &mut o.y, 50.0..=max_y, 10.0, "", 76.0);
                w::num(ui, &pal, &mut o.x, 50.0..=max_x, 10.0, "", 76.0);
            });
            w::row(ui, &pal, t!("Thickness"), "", |ui| w::num(ui, &pal, &mut o.thickness, 0.5..=40.0, 0.5, " mm", 96.0));
            // When its position or angle changes, the sheet on the bench moves together with its cuts
            let (mut place, mut angle) = (old.corner, old.angle);
            // As far as the sheet stays on the table: a field whose number is corrected from outside forgets what is being typed
            let end = |v: f64| k.d.t.fit_sheet(crate::spec::Sheet { corner: [v; 2], ..old }).corner;
            let (low, high) = (end(f64::MIN), end(f64::MAX));
            w::row(ui, &pal, t!("Position"), t!("From the left and the front, mm"), |ui| {
                w::num(ui, &pal, &mut place[1], low[1]..=high[1], 2.0, "", 76.0);
                w::num(ui, &pal, &mut place[0], low[0]..=high[0], 2.0, "", 76.0);
            });
            let most = k.d.t.largest_angle(old);
            w::row(ui, &pal, t!("Angle"), &t!("At most {:.1}° for a sheet of this size", most), |ui| w::num(ui, &pal, &mut angle, -most..=most, 0.5, "°", 96.0));
            if (place, angle) != (old.corner, old.angle) {
                k.d.move_sheet(place, angle);
            }
            // Other dimensions mean another sheet: the cuts are gone
            if Btn::new(t!("Place an uncut sheet")).width(ui.available_width()).show(ui, &pal).clicked() || o != old {
                k.d.new_sheet(o);
            }
        });
    }
}

fn draw(s: &mut Option<(Scene, Shown)>, gl: &Arc<eframe::glow::Context>, t: &Shared, eye: &OrbitCamera, g: &Shown, ear: Option<&Ear>, info: &egui::PaintCallbackInfo) {
    use three_d::{Context, RenderTarget, ScissorBox, Viewport};
    let mut k = locked(t);
    if s.as_ref().is_none_or(|(_, old)| old.version != g.version) {
        let c = match s.take() {
            Some((old, _)) => old.context().clone(),
            None => match Context::from_gl_context(gl.clone()) {
                Ok(c) => c,
                Err(_) => return,
            },
        };
        k.d.sheet.dirty.fill(true);
        *s = Some((Scene::new(&c, &k.d, g.drawing.as_deref().map(|z| (z, g.parts.as_slice()))), Shown { selected: None, ..g.clone() }));
    }
    let Some((s, old)) = s else { return };
    if old.selected != g.selected {
        s.sec(g.drawing.as_deref().zip(g.selected.as_deref()));
        old.selected = g.selected.clone();
    }
    let estop = k.estop_pressed();
    s.update_bench(&mut k.d, estop);
    let landed = s.take_landed();
    if let Some(ear) = ear {
        landed.into_iter().for_each(|kg| ear.landed(kg));
    }
    drop(k); // the drawing can take long, the firmware should not wait
    let v = info.viewport_in_pixels();
    let c = info.clip_rect_in_pixels();
    let [w, h] = info.screen_size_px;
    let target = RenderTarget::screen(s.context(), w, h);
    s.draw(
        &target,
        Viewport { x: v.left_px, y: v.from_bottom_px, width: v.width_px as u32, height: v.height_px as u32 },
        ScissorBox { x: c.left_px, y: c.from_bottom_px, width: c.width_px as u32, height: c.height_px as u32 },
        eye,
    );
}
