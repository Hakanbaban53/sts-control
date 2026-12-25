//! Choices of the operating system: light/dark theme and language.

#[cfg(target_os = "android")]
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use sts_core::Lang;
#[cfg(target_os = "android")]
use winit::platform::android::activity::AndroidApp;

/// The page of the app on Android: theme, language, edges of the screen.
/// The window reaches under the clock and the navigation keys: content is drawn in the area outside them.
#[cfg(target_os = "android")]
static WINDOW: std::sync::Mutex<Option<AndroidApp>> = std::sync::Mutex::new(None);
/// The screen is kept on.
#[cfg(target_os = "android")]
static AWAKE: AtomicBool = AtomicBool::new(false);

/// A new page is there (`run_android`), or it has ended.
#[cfg(target_os = "android")]
pub fn set_window(app: Option<AndroidApp>) {
    AWAKE.store(false, Relaxed);
    *WINDOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = app;
}

#[cfg(target_os = "android")]
fn window() -> Option<AndroidApp> {
    WINDOW.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

#[cfg(target_os = "android")]
pub fn insets(ctx: &egui::Context) -> Option<egui::SafeAreaInsets> {
    // The position of the bars arrives a little after start-up and changes when the phone turns; there is no event for it
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
    let app = window()?;
    let (r, w) = (app.content_rect(), app.native_window()?);
    let k = ctx.pixels_per_point();
    let side = |v: i32| v.max(0) as f32 / k;
    let below = (w.height() - r.bottom).max(sts_core::android::keyboard());
    (r.right > r.left && r.bottom > r.top).then(|| egui::SafeAreaInsets(egui::epaint::MarginF32 { left: side(r.left), top: side(r.top), right: side(w.width() - r.right), bottom: side(below) }))
}

/// A phone that turns its screen off stops the app too, and a cut whose lines the app is sending would stop with it.
#[cfg(target_os = "android")]
pub fn keep_screen_on(on: bool) {
    use winit::platform::android::activity::WindowManagerFlags as Flags;
    if let Some(app) = window().filter(|_| AWAKE.swap(on, Relaxed) != on) {
        let (add, remove) = if on { (Flags::KEEP_SCREEN_ON, Flags::empty()) } else { (Flags::empty(), Flags::KEEP_SCREEN_ON) };
        app.set_window_flags(add, remove);
    }
}

/// Whether the system uses the dark theme. `None` if unknown.
pub fn dark(ctx: &egui::Context) -> Option<bool> {
    let told = ctx.system_theme().map(|t| t == egui::Theme::Dark);
    #[cfg(target_os = "android")]
    let told = told.or_else(|| {
        use winit::platform::android::activity::ndk::configuration::UiModeNight;
        match window()?.config().ui_mode_night() {
            UiModeNight::Yes => Some(true),
            UiModeNight::No => Some(false),
            _ => None,
        }
    });
    #[cfg(target_os = "linux")]
    let told = told.or_else(|| portal::dark(ctx));
    told
}

pub fn lang() -> Lang {
    #[cfg(target_os = "android")]
    return window().and_then(|a| a.config().language()).map_or(Lang::En, |l| Lang::from_locale(&l));
    #[cfg(not(target_os = "android"))]
    Lang::system()
}

/// Linux desktops do not tell the window about the theme; the common portal is asked every few seconds, and at once when the window gets focus.
#[cfg(target_os = "linux")]
mod portal {
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::Duration;

    static ANSWER: AtomicU8 = AtomicU8::new(0); // numbers of the portal: 1 dark, 2 light, 0 not chosen
    static FOCUSED: AtomicBool = AtomicBool::new(true);

    pub fn dark(ctx: &egui::Context) -> Option<bool> {
        static ASK: OnceLock<Mutex<mpsc::Sender<()>>> = OnceLock::new();
        let focused = ctx.input(|i| i.focused);
        let came_back = !FOCUSED.swap(focused, Relaxed) && focused;
        let now = ASK.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                loop {
                    let answer = ask();
                    if answer.is_some_and(|n| ANSWER.swap(n, Relaxed) != n) {
                        ctx.request_repaint();
                    }
                    // A desktop without the portal is not asked all the time
                    let wait = if answer.is_some() { 5 } else { 60 };
                    if rx.recv_timeout(Duration::from_secs(wait)) == Err(mpsc::RecvTimeoutError::Disconnected) {
                        return;
                    }
                }
            });
            Mutex::new(tx)
        });
        if came_back {
            let _ = now.lock().map(|a| a.send(()));
        }
        match ANSWER.load(Relaxed) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn ask() -> Option<u8> {
        const P: &str = "org.freedesktop.portal";
        let (dest, read) = (format!("{P}.Desktop"), format!("{P}.Settings"));
        let what = ["org.freedesktop.appearance", "color-scheme"];
        let path = "/org/freedesktop/portal/desktop";
        let run = |c: &str, a: &[&str]| std::process::Command::new(c).args(a).output().ok().filter(|o| o.status.success());
        // Answer: "v v u 1" or "(<<uint32 1>>,)"
        let out = run("busctl", &["--user", "call", &dest, path, &read, "Read", "ss", what[0], what[1]])
            .or_else(|| run("gdbus", &["call", "--session", "--dest", &dest, "--object-path", path, "--method", &format!("{read}.Read"), what[0], what[1]]))?;
        out.stdout.iter().rev().find(|b| b.is_ascii_digit()).map(|b| b - b'0')
    }
}
