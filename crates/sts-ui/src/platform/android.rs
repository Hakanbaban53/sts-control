//! The app on Android. eframe's own main loop runs nothing while there is no window, that is while another app is on the screen or the
//! phone is locked; this one goes on looking at the machine then ([`StsApp::away`]).
//!
//! Android can also take the page itself away: the user swipes the app off the list of recent apps. While there is a connection the app
//! goes on without a page ([`keep`]), and the next page, from the notification or the icon, shows the same app again. For that a second
//! main loop is needed in one process, which winit refuses; `cargo sts apk` builds it without that refusal (`patch_winit` in `sts-dev`).

use crate::StsApp;
use crate::app::OpenInside;
use eframe::{App, EframeWinitApplication, Frame, UserEvent};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::AndroidApp;
use winit::window::WindowId;

/// How often the machine is looked at without a window. It takes a device that is silent for three seconds for gone.
const LOOK: Duration = Duration::from_millis(250);

/// Pages that Android has opened and that have not ended yet; more than one only for a moment.
static PAGES: AtomicUsize = AtomicUsize::new(0);
/// Held by the page that has the app.
static TURN: Mutex<()> = Mutex::new(());
/// The app while there is no page.
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
static PUT: Condvar = Condvar::new();

struct Kept(StsApp);

// SAFETY: not everything in the app may be used by two threads (`Rc`), but it is moved as a whole: the thread of the old page puts it
// into `KEPT` when nothing of its main loop is left, and from there only the one that holds the lock reaches it
unsafe impl Send for Kept {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Called from `android_main` in the package `sts-android`, on a thread of its own for every page. `bench`: opens the virtual bench, if the
/// app carries it.
pub fn run_android(android: AndroidApp, bench: Option<OpenInside>) -> eframe::Result {
    PAGES.fetch_add(1, SeqCst);
    let turn = lock(&TURN);
    static FIRST: Once = Once::new();
    let dir = android.internal_data_path();
    FIRST.call_once(|| {
        if let Some(dir) = dir.clone() {
            // SAFETY: no other thread is running yet. The system has no temporary folder that an app may write to
            unsafe { std::env::set_var("TMPDIR", &dir) };
            let _ = sts_core::DATA_DIR.set(dir);
        }
        sts_core::applog::start("Android");
    });
    sts_core::android::set_page(android.activity_as_ptr() as usize);
    crate::system::set_window(Some(android.clone()));
    let shown = show(android, bench, dir);
    // Android goes on taking the page away when this thread is done
    crate::system::set_window(None);
    sts_core::android::set_page(0);
    let kept = shown.map(|app| app.into_iter().for_each(keep));
    PAGES.fetch_sub(1, SeqCst);
    drop(turn);
    kept
}

/// Runs the page until Android ends it; returns the app that was on it.
fn show(android: AndroidApp, bench: Option<OpenInside>, dir: Option<std::path::PathBuf>) -> eframe::Result<Option<StsApp>> {
    let events = EventLoop::<UserEvent>::with_user_event().with_android_app(android).build().inspect_err(|e| {
        // Built without `cargo sts apk`: a clean start is all that is left
        log::error!("no second page: {e}");
        sts_core::android::end()
    })?;
    let app = Shared::default();
    let ours = app.clone();
    // eframe knows no folder for its settings on Android, and without one it never calls `App::save`
    let options = eframe::NativeOptions { persistence_path: dir.map(|d| d.join("app.ron")), ..Default::default() };
    let create = move |cc: &eframe::CreationContext| {
        let app = match lock(&KEPT).take() {
            Some(Kept(mut app)) => {
                log::info!("a new page for the app that went on without one");
                app.dress(&cc.egui_ctx);
                app
            }
            None => {
                let mut app = StsApp::new(cc);
                app.open_inside = bench;
                app.leave = Some(sts_core::android::to_background);
                app.quit = Some(sts_core::android::quit);
                app
            }
        };
        *ours.0.borrow_mut() = app;
        Ok(Box::new(ours) as Box<dyn App>)
    };
    let inner = eframe::create_native("sts-plazma", options, Box::new(create), &events);
    events.run_app(&mut Loop { inner, app: app.clone(), away: true })?;
    // A page that ended before it had a window has not taken the app
    Ok(lock(&KEPT).is_none().then(|| app.0.take()))
}

/// Goes on with the app without a page, for its connection; when that ends the process ends too.
fn keep(app: StsApp) {
    *lock(&KEPT) = Some(Kept(app));
    PUT.notify_all();
    static KEEPER: Once = Once::new();
    KEEPER.call_once(|| {
        std::thread::spawn(|| {
            loop {
                let mut kept = PUT.wait_while(lock(&KEPT), |k| k.is_none()).unwrap_or_else(PoisonError::into_inner);
                // A page that is opening takes the app in a moment, connected or not
                if kept.as_mut().is_some_and(|k| !k.0.away()) && PAGES.load(SeqCst) == 0 {
                    sts_core::android::end();
                }
                drop(kept);
                std::thread::sleep(LOOK);
            }
        });
    });
}

/// The app, reached by eframe and by the loop around it.
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<StsApp>>);

impl App for Shared {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.0.borrow_mut().save(storage);
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.0.borrow_mut().on_exit(gl);
    }
    fn auto_save_interval(&self) -> Duration {
        self.0.borrow().auto_save_interval()
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut Frame) {
        self.0.borrow_mut().logic(ctx, frame);
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame) {
        self.0.borrow_mut().ui(ui, frame);
    }
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.0.borrow_mut().raw_input_hook(ctx, input);
    }
}

struct Loop<'a> {
    inner: EframeWinitApplication<'a>,
    app: Shared,
    /// There is no window, or not yet.
    away: bool,
}

impl ApplicationHandler<UserEvent> for Loop<'_> {
    fn suspended(&mut self, l: &ActiveEventLoop) {
        self.inner.suspended(l); // `StsApp::save`: hand motions end
        self.away = true;
    }
    fn resumed(&mut self, l: &ActiveEventLoop) {
        self.away = false;
        self.inner.resumed(l);
    }
    /// The last step of every round.
    fn about_to_wait(&mut self, l: &ActiveEventLoop) {
        self.inner.about_to_wait(l);
        if !self.away {
            return;
        }
        l.set_control_flow(ControlFlow::WaitUntil(Instant::now() + LOOK));
        let ended = sts_core::android::page_ended();
        if lock(&KEPT).is_some() {
            if ended {
                l.exit();
            }
            return; // the window that takes the app is not there yet
        }
        let mut app = self.app.0.borrow_mut();
        if ended || PAGES.load(SeqCst) > 1 {
            log::info!("the page has ended");
            if !app.page_ends() && ended {
                sts_core::android::end();
            }
            return l.exit();
        }
        app.away();
    }
    fn new_events(&mut self, l: &ActiveEventLoop, cause: StartCause) {
        self.inner.new_events(l, cause);
    }
    fn user_event(&mut self, l: &ActiveEventLoop, e: UserEvent) {
        self.inner.user_event(l, e);
    }
    fn window_event(&mut self, l: &ActiveEventLoop, id: WindowId, e: WindowEvent) {
        self.inner.window_event(l, id, e);
    }
    fn device_event(&mut self, l: &ActiveEventLoop, id: DeviceId, e: DeviceEvent) {
        self.inner.device_event(l, id, e);
    }
    fn exiting(&mut self, l: &ActiveEventLoop) {
        // eframe wants to save the place of the window, and stops the app if there is none
        if !self.away {
            self.inner.exiting(l);
        }
    }
    fn memory_warning(&mut self, l: &ActiveEventLoop) {
        self.inner.memory_warning(l);
    }
}
