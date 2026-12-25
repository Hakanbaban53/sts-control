//! Calls into Android's own (Java) services: the USB cable, the access to files, leaving the app, staying awake behind other apps.

use crate::desk::Banner;
use crate::t;
use jni::objects::{JClass, JClassLoader, JObject, JValue};
use jni::refs::LoaderContext;
use jni::strings::JNIStr;
use jni::{Env, JavaVM, jni_sig, jni_str};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

macro_rules! call {
    ($env:expr, $of:expr, $name:literal, $sig:literal $(, $arg:expr)*) => {
        $env.call_method($of, jni::jni_str!($name), jni::jni_sig!($sig), &[$(jni::objects::JValue::from($arg)),*])
    };
}
pub(crate) use call;

/// Runs `f` with the app (Java's `Context`).
pub fn with_app<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> io::Result<T> {
    let ctx = ndk_context::android_context();
    // The Java machine and the app object live as long as the process
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        let app = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        f(env, &app)
    })
    .map_err(|e: jni::errors::Error| io::Error::other(e.to_string()))
}

/// Java's `Activity`: the page of the app on the screen, 0 without one.
static PAGE: AtomicUsize = AtomicUsize::new(0);

/// `page`: the new page, 0 when it ends. Android waits for the thread that calls this before it takes the page away,
/// and only that thread uses the page.
pub fn set_page(page: usize) {
    PAGE.store(page, Relaxed);
}

fn with_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> io::Result<T> {
    let page = PAGE.load(Relaxed);
    if page == 0 {
        return Err(io::ErrorKind::NotFound.into());
    }
    with_app(|env, _| {
        let page = unsafe { JObject::from_raw(env, page as _) };
        f(env, &page)
    })
}

/// The page, or the app without one.
fn with_context<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> io::Result<T> {
    if PAGE.load(Relaxed) == 0 { with_app(f) } else { with_activity(f) }
}

/// Leaves the screen as the home key does: the app and its connection stay in memory.
pub fn to_background() {
    if let Err(e) = with_activity(|env, page| call!(env, page, "moveTaskToBack", "(Z)Z", true)?.z()) {
        log::warn!("to the background: {e}");
    }
}

/// Android has ended the page: it was swiped off the list of recent apps, the app was quit, or its memory was needed.
/// It now waits for the main loop to return, and takes the app for frozen if that lasts.
pub fn page_ended() -> bool {
    with_activity(|env, page| call!(env, page, "isDestroyed", "()Z")?.z()).unwrap_or(false)
}

/// Ends the process and the notification with it.
pub fn end() -> ! {
    hide();
    log::info!("the app ends");
    crate::applog::flush();
    // `exit` cleans up under the threads of the graphics driver, which are still running: Android would report a crash
    let gone = with_app(|env, _| {
        let process = jni_str!("android/os/Process");
        let me = env.call_static_method(process, jni_str!("myPid"), jni_sig!("()I"), &[])?.i()?;
        env.call_static_method(process, jni_str!("killProcess"), jni_sig!("(I)V"), &[me.into()])?.v()
    });
    log::warn!("ending the process: {gone:?}");
    std::process::exit(0)
}

/// The text on the clipboard, empty if there is none.
pub fn clipboard() -> io::Result<String> {
    with_activity(|env, page| {
        let name = env.new_string("clipboard")?;
        let service = call!(env, page, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &name)?.l()?;
        let clip = call!(env, &service, "getPrimaryClip", "()Landroid/content/ClipData;")?.l()?;
        if clip.is_null() || call!(env, &clip, "getItemCount", "()I")?.i()? == 0 {
            return Ok(String::new());
        }
        let item = call!(env, &clip, "getItemAt", "(I)Landroid/content/ClipData$Item;", 0)?.l()?;
        let text = call!(env, &item, "coerceToText", "(Landroid/content/Context;)Ljava/lang/CharSequence;", page)?.l()?;
        let text = call!(env, &text, "toString", "()Ljava/lang/String;")?.l()?;
        let text = env.cast_local::<jni::objects::JString>(text)?;
        text.try_to_string(env)
    })
}

/// How many pixels at the bottom of the screen the keyboard covers.
pub fn keyboard() -> i32 {
    static UNKNOWN: AtomicBool = AtomicBool::new(false); // before Android 11 the system does not say
    if UNKNOWN.load(Relaxed) {
        return 0;
    }
    let high = with_activity(|env, page| {
        let window = call!(env, page, "getWindow", "()Landroid/view/Window;")?.l()?;
        let view = call!(env, &window, "getDecorView", "()Landroid/view/View;")?.l()?;
        let edges = call!(env, &view, "getRootWindowInsets", "()Landroid/view/WindowInsets;")?.l()?;
        if edges.is_null() {
            return Ok(0); // the window is not on the screen yet
        }
        let kind = env.call_static_method(jni_str!("android/view/WindowInsets$Type"), jni_str!("ime"), jni_sig!("()I"), &[])?.i()?;
        let ime = call!(env, &edges, "getInsets", "(I)Landroid/graphics/Insets;", kind)?.l()?;
        env.get_field(&ime, jni_str!("bottom"), jni_sig!("I"))?.i()
    });
    high.unwrap_or_else(|e| {
        log::info!("the height of the keyboard is not known: {e}");
        UNKNOWN.store(true, Relaxed);
        0
    })
}

/// One of our own Java classes (`crates/sts-android/java`): Android starts a service only by the name of a class in the app.
pub(crate) fn class<'a>(env: &mut Env<'a>, app: &JObject, name: &JNIStr) -> jni::errors::Result<JClass<'a>> {
    // The classes of the page and the app are Android's own, their loader does not know ours
    let loader = call!(env, app, "getClassLoader", "()Ljava/lang/ClassLoader;")?.l()?;
    let loader = env.cast_local::<JClassLoader>(loader)?;
    LoaderContext::Loader(&loader).load_class(env, name, true)
}

fn stay<'a>(env: &mut Env<'a>, app: &JObject) -> jni::errors::Result<JClass<'a>> {
    class(env, app, jni_str!("com.steelsplazma.sts.Stay"))
}

/// What the notification shows, and when it was changed last.
static SHOWN: Mutex<Option<(Banner, bool, Instant)>> = Mutex::new(None);
/// When Java was last asked for "Quit".
static LOOKED: Mutex<Option<Instant>> = Mutex::new(None);
/// Between two looks for "Quit": this is called with every frame.
const LOOK: Duration = Duration::from_millis(250);

/// Android stops an app that is not on the screen, unless it shows a notification: this one stays as long as there is a `banner`.
/// Called several times a second. `running`: a job is running, quitting from the notification opens the app, which asks.
/// Returns whether "Quit" was pressed there.
pub fn stay_awake(banner: Option<&Banner>, running: bool) -> bool {
    let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if banner.is_none() && shown.is_none() {
        return false;
    }
    // Android ignores a notification that changes more often
    let news = match (banner, shown.as_ref()) {
        (Some(b), Some((old, was, at))) => (b != old || running != *was) && at.elapsed() >= Duration::from_secs(1),
        _ => true,
    };
    let mut looked = LOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    if !news && looked.is_some_and(|at| at.elapsed() < LOOK) {
        return false;
    }
    *looked = Some(Instant::now());
    let quit = with_context(|env, app| {
        let class = stay(env, app)?;
        match banner {
            Some(b) if news => {
                let texts = [&b.title, &b.text, t!("Quit"), t!("Connection to the machine")].map(|t: &str| env.new_string(t));
                let [title, text, quit, channel] = texts;
                let (title, text, quit, channel) = (title?, text?, quit?, channel?);
                let sig = jni_sig!("(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;IZLjava/lang/String;Ljava/lang/String;)V");
                let percent = b.percent.map_or(-1, i32::from);
                let args = [JValue::from(app), (&title).into(), (&text).into(), percent.into(), running.into(), (&quit).into(), (&channel).into()];
                env.call_static_method(&class, jni_str!("show"), sig, &args)?;
                if shown.is_none() {
                    let live = env.call_static_method(&class, jni_str!("live"), jni_sig!("(Landroid/content/Context;)I"), &[app.into()])?.i()?;
                    let live = match live {
                        1 => "live",
                        0 => "not live, the phone does not allow it",
                        _ => "not live, the phone knows no live ones",
                    };
                    log::info!("the notification is shown: {live}");
                }
            }
            Some(_) => {}
            None => env.call_static_method(&class, jni_str!("hide"), jni_sig!("(Landroid/content/Context;)V"), &[app.into()])?.v()?,
        }
        env.call_static_method(&class, jni_str!("quitPressed"), jni_sig!("(Landroid/content/Context;)Z"), &[app.into()])?.z()
    });
    if news {
        *shown = banner.map(|b| (b.clone(), running, Instant::now()));
    }
    quit.unwrap_or_else(|e| {
        if news {
            log::warn!("staying awake: {e}");
        }
        false
    })
}

/// Takes the notification away.
fn hide() {
    if let Err(e) = with_app(|env, app| {
        let class = stay(env, app)?;
        env.call_static_method(&class, jni_str!("hide"), jni_sig!("(Landroid/content/Context;)V"), &[app.into()])?.v()
    }) {
        log::warn!("hiding the notification: {e}");
    }
}

/// Ends the app: closes the page and takes it off the list of recent apps; the main loop ends the process after it. Without a page at once.
pub fn quit() {
    if PAGE.load(Relaxed) == 0 {
        end();
    }
    hide();
    if let Err(e) = with_activity(|env, page| {
        let class = stay(env, page)?;
        env.call_static_method(&class, jni_str!("quit"), jni_sig!("(Landroid/app/Activity;)V"), &[page.into()])?.v()
    }) {
        log::warn!("quitting: {e}");
    }
}
