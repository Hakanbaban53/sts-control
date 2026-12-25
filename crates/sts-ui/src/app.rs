//! State and work of the app. Drawing is in the modules `shell`, `machine` and `pages`.

#[cfg(desktop)]
use crate::picker::Pickers;
use crate::preview::View;
#[cfg(not(target_arch = "wasm32"))]
use crate::settings_file::SettingsFile;
use crate::theme::{self, *};
use crate::widgets::{Sheet, Stand};
use egui::{Color32, Key, Ui};
use std::cell::RefCell;
#[cfg(desktop)]
use std::path::PathBuf;
use std::rc::Rc;
use sts_core::controller::Tone;
#[cfg(target_arch = "wasm32")]
use sts_core::desk::file_name;
use sts_core::desk::{Confirm, Desk, Opened, ResumeUi};
use sts_core::grbl::State;
use sts_core::rules::Act;
use sts_core::settings::{Settings, Theme};
use sts_core::{Lang, P, demo::Demo, t};

/// If an arrow key is held longer than this the machine moves continuously.
const HOLD_S: f64 = 0.35;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    #[default]
    Machine,
    Settings,
    System,
    /// The virtual bench, if it is open inside the app.
    Bench,
}

/// What the 3D picture is drawn with; there is none while the app itself is drawn another way.
pub type Gl = std::sync::Arc<eframe::glow::Context>;

/// The virtual bench as a page of the app. It is in `sts-sim`, which is built on this crate, so the app is given a way to open it.
pub trait Inside {
    fn ui(&mut self, ui: &mut Ui, gl: Option<&Gl>, pal: Palette);
}

pub type OpenInside = fn() -> Result<Box<dyn Inside>, String>;

/// Tabs under the preview on phones and narrow screens.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Panel {
    #[default]
    Control,
    Job,
    Sd,
    Plate,
    Console,
}

pub type Incoming = Rc<RefCell<Option<(String, Vec<u8>)>>>;

#[derive(Default)]
pub struct StsApp {
    /// Job, connection, settings.
    pub desk: Desk,
    pub pal: Palette,
    pub page: Page,
    pub panel: Panel,
    pub view: View,
    /// Closing the window was asked for while a job runs; `close_ok`: the user confirmed.
    pub close_ask: bool,
    pub close_ok: bool,
    /// Leaves the app without closing it, for the back key; none where a window is closed instead.
    pub leave: Option<fn()>,
    /// Ends the app where it goes on without being seen (Android), and the question before it.
    pub quit: Option<fn()>,
    pub quit_ask: bool,
    #[cfg(not(target_arch = "wasm32"))]
    kept: SettingsFile,
    /// When the settings were saved last (Android, see `save`).
    #[cfg(target_os = "android")]
    saved: Option<std::time::Instant>,
    /// Status last written in the window title.
    #[cfg(desktop)]
    titled: String,
    #[cfg(desktop)]
    was_running: bool,
    /// The arrow key being held, and when it was pressed.
    arrow: Option<((f64, f64), f64)>,
    /// Our own clock while the app is open; none in tests, which use egui's virtual clock.
    clock: Option<web_time::Instant>,
    pub mdi: String,
    /// Wi-Fi name and password being typed.
    pub wifi: (String, String),
    /// Steps/mm correction being typed: axis (0 X, 1 Y), distance asked for, distance measured.
    pub measure: (u32, f64, f64),
    /// Operator PIN being typed.
    pub pin_text: String,
    pub incoming: Incoming,
    /// The system's file dialogs: with a text one asks where to save it, without one which file to open.
    #[cfg(desktop)]
    pub pickers: Pickers<Option<String>>,
    pub show_gcode: bool,
    /// The layout of the machine page was the one for a cut in the last frame.
    pub was_cutting: bool,
    /// Where the large STOP was drawn in this frame: messages stay clear of it.
    pub stop_at: Option<egui::Rect>,
    /// Upright phone: height that the jog tab and the job card need under the preview, measured when they were last shown.
    pub panel_need: [f32; 2],
    /// Size of the screen without the keyboard of a phone.
    pub whole: egui::Vec2,
    /// The keyboard takes a part of the screen.
    pub keyboard: bool,
    pub sheet: Sheet,
    /// An alarm or a lost link was there in the last frame.
    pub sheet_news: bool,
    /// Small drawing in the resume dialog.
    pub resume_view: View,
    /// Opens the virtual bench inside the app; none where it has a window of its own or is not bundled.
    pub open_inside: Option<OpenInside>,
    pub inside: Option<Box<dyn Inside>>,
    pub gl: Option<Gl>,
    pub demo_autostart: bool,
    /// Theme applied last (visual settings are set up again when it changes).
    pub applied_dark: Option<bool>,
}

impl StsApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let first = || Settings { lang: crate::system::lang(), ..Default::default() };
        #[cfg(target_arch = "wasm32")]
        let mut app = Self::with_settings(cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_else(first));
        #[cfg(not(target_arch = "wasm32"))]
        let mut app = Self::with_saved(sts_core::data_dir(), first);
        // Desktop: `sts-ui [file] [--demo|--demo-cut] [--light|--dark] [--page=settings|system] [--panel=job|sd|plate|console]`
        #[cfg(desktop)]
        for a in std::env::args().skip(1) {
            app.arg(&a);
        }
        app.dress(&cc.egui_ctx);
        app.desk.auto.on = sts_core::USB && app.desk.set.auto_connect && app.desk.ctl.is_none();
        app.clock = Some(web_time::Instant::now());
        #[cfg(not(target_arch = "wasm32"))]
        app.desk.watch_versions(sts_core::updater::Source::built_in(), None);
        #[cfg(target_arch = "wasm32")]
        if app.desk.set.device_name == t!("Browser")
            && let Some(name) = crate::web::device_name(app.desk.set.device_id[0])
        {
            app.desk.set.device_name = name;
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(host) = crate::web::host() {
            app.desk.set.wifi_addr = host;
            if !app.scanned() && !app.desk.set.machines.is_empty() {
                app.desk.connect_net();
            }
        }
        app
    }

    /// Sets up a new window: fonts and colours.
    pub fn dress(&mut self, ctx: &egui::Context) {
        ctx.set_fonts(theme::fonts());
        theme::apply(ctx, &self.pal);
        self.applied_dark = Some(self.pal.dark);
    }

    /// Connects with the link of the QR that opened the page, or was opened while the page was already there.
    #[cfg(target_arch = "wasm32")]
    fn scanned(&mut self) -> bool {
        let found = !self.desk.streaming() && crate::web::scanned().is_some_and(|link| self.desk.take_link(&link));
        if found {
            self.desk.connect_net();
        }
        found
    }

    /// For the command line (and tests).
    pub fn arg(&mut self, a: &str) {
        self.follow(); // the page of an earlier file must not override the page asked for by this option
        match a {
            "--demo" | "--demo-cut" => {
                self.desk.connect_virtual();
                // --demo-cut: cuts the file on the virtual machine at once (for demonstrations; not available on a real port).
                self.demo_autostart = a == "--demo-cut";
            }
            // Virtual machine with the emergency stop pressed: for trying the alarm look
            "--demo-estop" => {
                let mut d = Demo::new();
                d.set_estop(true);
                self.desk.connect(Box::new(d));
            }
            // The look of a lost connection
            "--demo-lost" => {
                self.desk.connect_virtual();
                if let Some(c) = self.desk.ctl.as_mut() {
                    c.link_error = Some(t!("The board does not answer").into());
                }
            }
            "--light" => self.set_theme(Theme::Light),
            "--dark" => self.set_theme(Theme::Dark),
            s if s.starts_with("--lang=") => {
                if let Some(l) = Lang::from_code(&s[7..]) {
                    self.desk.set_lang(l);
                }
            }
            "--page=settings" => self.page = Page::Settings,
            "--page=system" => self.page = Page::System,
            "--page=bench" => self.page = Page::Bench,
            "--panel=job" => self.panel = Panel::Job,
            "--panel=sd" => self.panel = Panel::Sd,
            "--panel=plate" => self.panel = Panel::Plate,
            "--panel=console" => self.panel = Panel::Console,
            "--sheet=down" => self.sheet.at = Stand::Down,
            "--sheet=up" => self.sheet.at = Stand::Up,
            "--gcode" => self.show_gcode = true,
            // Opens dialogs directly for screenshots and tests
            "--dialog=start" => self.desk.confirm_start = true,
            "--dialog=resume" => self.desk.resume = Some(ResumeUi { d: self.desk.cut_ix.total() * 0.4 }),
            "--dialog=connect" => self.desk.connect_open = true,
            "--dialog=files" => self.desk.files.open(),
            // --sd-pick=NAME, --sd-run=NAME, --sd-delete=NAME: selection and confirmation dialogs on the SD tab
            s if s.starts_with("--sd-") => {
                self.panel = Panel::Sd;
                if let Some((k, v)) = s[5..].split_once('=') {
                    self.desk.sd_sel = Some(v.to_string());
                    self.desk.confirm = match k {
                        "run" => Some(Confirm::Run(v.to_string())),
                        "delete" => Some(Confirm::Delete(v.to_string())),
                        _ => None,
                    };
                }
            }
            s if s.starts_with("--device=") => self.desk.set.device_name = s[9..].into(),
            s if s.starts_with("--code=") => self.desk.pair_code = sts_core::Secret::letters(&s[7..]).collect(),
            s if s.starts_with("--net=") => {
                self.desk.set.wifi_addr = s[6..].into();
                self.desk.connect_net();
            }
            "--bench" => self.connect_bench(),
            s if s.starts_with("--port=") => {
                // --port=COM3: also opens a port that is not in the list
                self.desk.set.last_port = s[7..].to_string();
                self.desk.connect_serial();
            }
            s if s.starts_with("--plate=") => {
                // --plate=x,y;x,y[;x,y;x,y] (for demonstrations and screenshots)
                self.desk.plate_pts = s[8..].split(';').filter_map(|p| p.split_once(',')).filter_map(|(x, y)| Some(P::new(x.parse().ok()?, y.parse().ok()?))).collect();
                self.desk.apply_plate();
            }
            path => self.desk.open_path(path),
        }
    }

    /// With the settings kept in `dir`.
    #[cfg(not(target_arch = "wasm32"))]
    fn with_saved(dir: Option<std::path::PathBuf>, first: impl Fn() -> Settings) -> Self {
        let Some(dir) = dir else { return Self::with_settings(first()) };
        // On Android eframe's own file is where `run_android` puts it
        let old = eframe::storage_dir("sts-plazma").unwrap_or_else(|| dir.clone()).join("app.ron");
        let (kept, set, broken) = SettingsFile::open(&dir, &old);
        let mut app = Self { kept, ..Self::with_settings(set.unwrap_or_else(first)) };
        if let Some(copy) = broken {
            app.desk.alert(t!("The settings could not be read, the app starts with the default ones. The old file was kept: {}", copy.display()));
        }
        app
    }

    pub fn with_settings(set: Settings) -> Self {
        let pal = Palette::new(set.theme != Theme::Light);
        let desk = Desk::new(set);
        #[cfg(target_arch = "wasm32")]
        let desk = {
            let mut desk = desk;
            desk.dial = Some(|addr| Ok(Box::new(crate::web::Ws::open(addr)?)));
            desk
        };
        Self { pal, desk, measure: (0, 500.0, 0.0), ..Default::default() }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.desk.set.theme = theme;
        self.pal = Palette::new(theme != Theme::Light);
    }

    /// Connects to the virtual bench; where it runs inside the app it is started first.
    pub fn connect_bench(&mut self) {
        if let (Some(open), None) = (self.open_inside, &self.inside) {
            match open() {
                Ok(b) => self.inside = Some(b),
                Err(e) => return self.desk.fail(e),
            }
        }
        self.desk.connect_bench();
    }

    /// A dialog is open: the keyboard must not jog.
    pub fn dialog_open(&self) -> bool {
        self.desk.take_ask
            || self.close_ask
            || self.quit_ask
            || self.desk.confirm_start
            || self.desk.resume.is_some()
            || self.desk.connect_open
            || self.desk.confirm.is_some()
            || self.desk.restore.is_some()
            || self.desk.files.open
    }
}

impl eframe::App for StsApp {
    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        #[cfg(target_arch = "wasm32")]
        eframe::set_value(_storage, eframe::APP_KEY, &self.desk.set);
        #[cfg(desktop)]
        self.kept.save(&self.desk.set);
        // eframe calls this when the window goes away: from here until it is back nothing runs, no line goes out
        #[cfg(target_os = "android")]
        {
            self.desk.leave();
            self.kept.finish(&self.desk.set);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.kept.finish(&self.desk.set);
    }

    /// On Android `save` means that the app leaves the screen; the regular saving is in `logic`.
    #[cfg(target_os = "android")]
    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::MAX
    }

    /// `ui` is not called while the window is minimised or behind another one. The job must still go on:
    /// if no line goes out the board turns the torch off after a few seconds.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "android")]
        if self.saved.get_or_insert_with(std::time::Instant::now).elapsed().as_secs() >= 30 {
            self.saved = None;
            self.kept.save(&self.desk.set);
        }
        #[cfg(target_arch = "wasm32")]
        self.scanned();
        self.poll(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.gl.is_none() {
            self.gl = frame.gl().cloned();
        }
        self.frame(ui);
    }

    #[cfg(target_os = "android")]
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        input.safe_area_insets = crate::system::insets(ctx).or(input.safe_area_insets);
        crate::system::keep_screen_on(self.desk.running());
        self.stay();
    }
}

impl StsApp {
    /// One frame: update the state, draw. Tests call this without eframe.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // The phone's clock and navigation bars: their icons are white, so the space under them stays dark in every theme
        let (all, safe) = (ctx.viewport_rect(), ctx.content_rect());
        if all != safe {
            ui.painter().with_clip_rect(all).rect_filled(all, 0.0, egui::Color32::from_rgb(11, 12, 15));
            return self.frame_in(&mut ui.new_child(egui::UiBuilder::new().max_rect(safe)));
        }
        self.frame_in(ui);
    }

    fn frame_in(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.desk.set.theme == Theme::System {
            self.pal = Palette::new(crate::system::dark(&ctx).unwrap_or(true));
        }
        if self.applied_dark != Some(self.pal.dark) {
            if self.applied_dark.is_none() {
                ctx.set_fonts(theme::fonts());
            }
            theme::apply(&ctx, &self.pal);
            self.applied_dark = Some(self.pal.dark);
        }
        self.poll(&ctx);
        self.tick(&ctx);
        #[cfg(desktop)]
        self.window(&ctx);
        self.shell(ui);
        #[cfg(desktop)]
        self.watch_pickers(&ctx);
    }

    /// The app was asked to end, on its page or from the notification. A job is asked about first.
    pub fn quit(&mut self, sure: bool) {
        let Some(quit) = self.quit else { return };
        if self.desk.running() && !sure {
            self.quit_ask = true;
            return;
        }
        self.quit_ask = false;
        self.desk.leave(); // a job sent line by line pauses, the torch goes out
        self.desk.disconnect();
        quit();
    }

    /// The app is not on the screen and there is no window: called a few times a second instead of [`Self::frame`]. Says whether there is
    /// still a connection to keep.
    pub fn away(&mut self) -> bool {
        self.desk.poll_away(self.clock.map_or(0.0, |t| t.elapsed().as_secs_f64()));
        #[cfg(target_os = "android")]
        self.stay();
        self.desk.banner().is_some()
    }

    /// The page on the screen has ended. Says whether the app goes on without one, for its connection. What was drawn with its graphics goes
    /// with it, so also the virtual bench inside the app.
    #[cfg(target_os = "android")]
    pub fn page_ends(&mut self) -> bool {
        self.gl = None;
        if self.inside.take().is_some() {
            self.desk.disconnect();
        }
        self.desk.banner().is_some()
    }

    /// Android keeps an app running only while it shows a notification.
    #[cfg(target_os = "android")]
    fn stay(&mut self) {
        if sts_core::android::stay_awake(self.desk.banner().as_ref(), self.desk.running()) {
            self.quit(false);
        }
    }

    /// egui's clock stops while the window is hidden; connection timeouts use our own clock.
    fn poll(&mut self, ctx: &egui::Context) {
        self.desk.poll(self.clock.map_or_else(|| ctx.input(|i| i.time), |t| t.elapsed().as_secs_f64()));
        // A new version was put in place of this one: the window closes, `main` opens it
        #[cfg(desktop)]
        if self.desk.leaving() {
            self.close_ok = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // How soon to look again; a key or a click does not wait for it
        let ms = if self.desk.resting() {
            100
        } else if self.desk.ctl.is_some() || self.desk.connecting() {
            33
        } else if self.desk.waiting() {
            250
        } else {
            60_000 // for a new version of the app
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(ms));
    }

    /// So that it can be followed from the taskbar: the title shows the status, and the window calls for attention when the job ends or the machine stops.
    #[cfg(desktop)]
    fn window(&mut self, ctx: &egui::Context) {
        use egui::{UserAttentionType, ViewportCommand as V};
        if ctx.input(|i| i.viewport().close_requested()) && self.desk.running() && !self.close_ok {
            ctx.send_viewport_cmd(V::CancelClose);
            self.close_ask = true;
        }
        let running = self.desk.running();
        let mut now = self.desk.ctl.as_ref().map_or(String::new(), |c| c.headline().0);
        if running && let Some((_, p)) = self.desk.progress() {
            now = format!("{now} {}", t!("{:.0}%", p * 100.0));
        }
        let file = self.desk.program.as_ref().map(|p| p.name.as_str());
        let title = [now.as_str()].into_iter().filter(|s| !s.is_empty()).chain(file).chain(["Steel's Plazma ST-S"]).collect::<Vec<_>>().join(" · ");
        if title == self.titled {
            return;
        }
        ctx.send_viewport_cmd(V::Title(title.clone()));
        let stopped = self.was_running && !running || self.desk.ctl.as_ref().is_some_and(|c| c.headline().1 == sts_core::controller::Tone::Bad);
        if stopped && !ctx.input(|i| i.focused) {
            ctx.send_viewport_cmd(V::RequestUserAttention(UserAttentionType::Informational));
        }
        self.was_running = running;
        self.titled = title;
    }

    fn tick(&mut self, ctx: &egui::Context) {
        if self.demo_autostart && matches!(self.desk.state(), Some(State::Idle)) && !self.desk.lines.is_empty() {
            self.demo_autostart = false;
            self.desk.start_job();
        }
        self.desk.sd_shown = self.page == Page::Machine && self.panel == Panel::Sd;
        self.desk.tick();
        let incoming = self.incoming.borrow_mut().take();
        if let Some((name, bytes)) = incoming {
            self.desk.open_bytes(name, bytes);
        }
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            #[cfg(not(target_arch = "wasm32"))]
            self.desk.open_path(&f.path().to_string_lossy());
            #[cfg(target_arch = "wasm32")]
            {
                let name = file_name(f.path());
                let incoming = self.incoming.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(b) = f.bytes_async().await {
                        *incoming.borrow_mut() = Some((name, b));
                    }
                });
            }
        }
        // The user disconnected (a lost connection still has a controller): the bench closes
        if self.desk.ctl.is_none() && self.inside.is_some() && !self.desk.waiting() {
            self.inside = None;
        }
        if self.page == Page::Bench && self.inside.is_none() {
            self.page = Page::Machine;
        }
        self.follow();
        self.back(ctx);
        self.keys(ctx);
    }

    /// The back key of a phone: closes the open dialog (`Dialog` sees to it), then goes to the machine page, then leaves the app.
    fn back(&mut self, ctx: &egui::Context) {
        if self.dialog_open() || !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::BrowserBack)) {
            return;
        }
        if self.page != Page::Machine {
            self.page = Page::Machine;
        } else if self.sheet.at == Stand::Up && crate::shell::form(ctx.content_rect().size()) == crate::shell::Form::Phone {
            self.sheet.at = Stand::Middle;
        } else if let Some(leave) = self.leave {
            if self.desk.streaming() { self.close_ask = true } else { leave() }
        }
    }

    /// Goes to the page of the file that was opened and fits the drawing to the screen.
    fn follow(&mut self) {
        match self.desk.opened.take() {
            Some(Opened::Job) => {
                self.page = Page::Machine;
                self.desk.refit = true;
            }
            Some(Opened::Package) => self.page = Page::System,
            None => {}
        }
        if std::mem::take(&mut self.desk.refit) {
            self.view.fit_next();
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.desk.ctl.is_none() {
            return;
        }
        // Esc stops everywhere: also on another page, in a text field or with a dialog open
        if ctx.input(|i| i.key_pressed(Key::Escape)) && (self.desk.busy() || self.page == Page::Machine && !self.dialog_open()) {
            self.desk.stop();
            return;
        }
        if ctx.egui_wants_keyboard_input() || self.page != Page::Machine || self.dialog_open() {
            return;
        }
        let (step, feed) = (self.desk.set.jog_step, self.desk.set.jog_feed);
        let (mut toggle, mut pressed, mut held) = (false, None, None);
        ctx.input(|i| {
            toggle = i.key_pressed(Key::Space);
            for (k, dx, dy) in [(Key::ArrowLeft, -1.0, 0.0), (Key::ArrowRight, 1.0, 0.0), (Key::ArrowUp, 0.0, 1.0), (Key::ArrowDown, 0.0, -1.0)] {
                // key_pressed is also true for repeats of a held key: the first press is told apart by its duration
                if i.focused && i.key_down(k) {
                    held = Some((dx, dy));
                } else if i.key_pressed(k) {
                    pressed = Some((dx, dy)); // pressed and released in the same frame
                }
            }
        });
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        if toggle && self.desk.busy() && self.desk.refused(Act::Steer) {
            return;
        }
        let Some(c) = self.desk.ctl.as_mut() else { return };
        if toggle {
            c.toggle_hold();
        }
        let fresh = held.filter(|d| self.arrow.is_none_or(|(old, _)| old != *d));
        if let Some(d) = fresh {
            self.arrow = Some((d, self.desk.now));
        }
        if let Some(d) = pressed.or(fresh) {
            c.jog_key(d, step, feed, false);
        }
        match (held, self.arrow) {
            (Some(d), Some((_, since))) if step == 0.0 || self.desk.now - since > HOLD_S => {
                c.jog_key(d, step, feed, true);
                self.desk.jog_dir = Some(d);
            }
            (None, _) => {
                self.arrow = None;
                if self.desk.jog_dir.is_some() && !pointer_down {
                    c.jog_release();
                    self.desk.jog_dir = None;
                }
            }
            _ => {}
        }
        if held.is_some() {
            ctx.request_repaint();
        }
    }

    pub fn badge(&self) -> (String, Color32) {
        let Some(c) = self.desk.ctl.as_ref() else {
            let text = if self.desk.connecting() { t!("Connecting") } else { t!("Not connected") };
            return (text.into(), self.pal.muted);
        };
        let (text, tone) = c.headline();
        (text, self.color(tone))
    }

    pub fn color(&self, tone: Tone) -> Color32 {
        match tone {
            Tone::Good => GREEN,
            Tone::Cut => ORANGE,
            Tone::Move => BLUE,
            Tone::Warn => YELLOW,
            Tone::Bad => RED,
            Tone::Quiet => self.pal.muted,
        }
    }

    /// Saves a text file: system dialog on computers, download in browsers, the Downloads folder on Android.
    pub fn save_text(&mut self, name: &str, text: String) {
        #[cfg(desktop)]
        {
            let dialog = rfd::AsyncFileDialog::new().set_file_name(name);
            self.pick(async { Some(dialog.save_file().await?.path().into()) }, Some(text));
        }
        #[cfg(target_os = "android")]
        self.write_text(&sts_core::files::Browser::default().dir.join(name), &text);
        #[cfg(target_arch = "wasm32")]
        {
            self.kept(&text);
            let name = name.to_string();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(f) = rfd::AsyncFileDialog::new().set_file_name(name).save_file().await {
                    let _ = f.write(text.as_bytes()).await;
                }
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn write_text(&mut self, path: &std::path::Path, text: &str) {
        match std::fs::write(path, text) {
            Ok(()) => {
                self.kept(text);
                self.desk.ok(t!("Saved: {}", path.display()));
            }
            Err(e) => self.desk.fail(t!("{} could not be written: {}", path.display(), e)),
        }
    }

    /// The text is in a file. If it is the finished recording, that waits no longer; one finished meanwhile still does.
    fn kept(&mut self, text: &str) {
        self.desk.recording.take_if(|r| r == text);
    }

    /// File picker: system dialog on computers, file input in browsers, list inside the app on Android.
    pub fn open_dialog(&mut self, firmware: bool) {
        if self.desk.refused(Act::Plan) {
            return;
        }
        #[cfg(desktop)]
        {
            let dialog = if firmware {
                rfd::AsyncFileDialog::new().add_filter(t!("Updates"), &["sts", "uf2", "UF2"])
            } else {
                let exts: Vec<String> = sts_core::load::EXTENSIONS.iter().flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
                rfd::AsyncFileDialog::new().add_filter(t!("Cutting file"), &exts)
            };
            self.pick(async { Some(dialog.pick_file().await?.path().into()) }, None);
        }
        #[cfg(target_os = "android")]
        {
            let _ = firmware;
            self.desk.files.open();
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = firmware;
            let incoming = self.incoming.clone();
            wasm_bindgen_futures::spawn_local(async move {
                if let Some(f) = rfd::AsyncFileDialog::new().pick_file().await {
                    let bytes = f.read().await;
                    *incoming.borrow_mut() = Some((f.file_name(), bytes));
                }
            });
        }
    }

    /// Opens the system's file dialog; `save`: the text it is for. The window goes on, [`Self::watch_pickers`] takes the answer.
    #[cfg(desktop)]
    pub fn pick(&mut self, dialog: impl Future<Output = Option<PathBuf>> + 'static, save: Option<String>) {
        // The dialog takes the keyboard: Esc would close it and not stop the machine. On macOS this window takes no clicks under it either
        if self.desk.busy() {
            return self.desk.warn(t!("The file window opens once the machine has stopped."));
        }
        self.pickers.open(dialog, save, self.desk.now);
    }

    #[cfg(desktop)]
    fn watch_pickers(&mut self, ctx: &egui::Context) {
        match self.pickers.answer(ctx) {
            Some((path, Some(text))) => self.write_text(&path, &text),
            // A job may have started while the dialog was open: its file stays
            Some((path, None)) if !self.desk.refused(Act::Plan) => self.desk.open_path(&path.to_string_lossy()),
            _ => {}
        }
    }
}
