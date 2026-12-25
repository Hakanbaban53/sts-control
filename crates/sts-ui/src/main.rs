//! Steel's Plazma ST-S machine screen: entry point for the desktop and the browser (WASM).

// On Windows the release build must not open a black console window behind.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(target_arch = "wasm32"))]
use sts_core::t;
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use eframe::Renderer;
    use sts_core::updater;
    // Started by an update, not by the user: no window
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|a| a.to_str()) {
        Some(updater::SELF_CHECK) => return println!("{}", updater::ours()),
        #[cfg(windows)]
        Some(updater::HELPER) => return updater::after_update(args),
        _ => {}
    }
    sts_core::applog::start("window");
    // If one does not open the other is tried. On Windows every computer has DirectX, but maybe not OpenGL.
    let order = if cfg!(windows) { [Renderer::Wgpu, Renderer::Glow] } else { [Renderer::Glow, Renderer::Wgpu] };
    // The window system can be set up only once per process, so the second way opens in a new process.
    use updater::SECOND_RENDERER as SECOND;
    let first_why = std::env::var(SECOND).ok();
    let r = order[usize::from(first_why.is_some())];
    let why = match std::panic::catch_unwind(|| run(r)) {
        Ok(Ok(())) => {
            updater::reopen();
            return sts_core::applog::close();
        }
        Ok(Err(e)) => format!("{r}: {e}"),
        Err(_) => t!("{}: the graphics driver crashed", r),
    };
    eprintln!("{why}");
    log::error!(target: "app", "{why}");
    sts_core::applog::flush();
    // If the window had opened it is not opened again: an app that closes while running must not come back by itself
    let opened = STARTED.load(std::sync::atomic::Ordering::Relaxed);
    if first_why.is_none()
        && !opened
        && let Ok(exe) = std::env::current_exe()
        && let Ok(st) = std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(SECOND, &why).status()
    {
        std::process::exit(st.code().unwrap_or(1));
    }
    let title = if opened { t!("The app closed unexpectedly.") } else { t!("The app window could not be opened. Update the graphics driver and try again.") };
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Steel's Plazma ST-S").set_description(format!("{title}\n\n{}\n{why}", first_why.unwrap_or_default())).show();
    std::process::exit(1);
}

/// Whether the interface was set up: an error before this shows that the way of drawing did not open.
#[cfg(not(target_arch = "wasm32"))]
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(target_arch = "wasm32"))]
fn run(renderer: eframe::Renderer) -> eframe::Result {
    // STS_WINDOW=390x844 STS_SCALE=2: for trying the phone/tablet layout on a computer and for screenshots.
    let size = std::env::var("STS_WINDOW").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))).unwrap_or([1280.0f32, 800.0]);
    let zoom: Option<f32> = std::env::var("STS_SCALE").ok().and_then(|z| z.parse().ok());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Steel's Plazma ST-S")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default())
            .with_inner_size(size)
            .with_min_inner_size([360.0, 520.0])
            .with_drag_and_drop(true),
        renderer,
        ..Default::default()
    };
    eframe::run_native(
        "sts-plazma",
        options,
        Box::new(move |cc| {
            STARTED.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(z) = zoom {
                cc.egui_ctx.set_zoom_factor(z);
            }
            Ok(Box::new(sts_ui::StsApp::new(cc)))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {
    use eframe::wasm_bindgen::JsCast;
    sts_ui::web::start_log();
    wasm_bindgen_futures::spawn_local(async {
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("sts"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("<canvas id=\"sts\"> is missing from index.html");
        eframe::WebRunner::new().start(canvas, eframe::WebOptions::default(), Box::new(|cc| Ok(Box::new(sts_ui::StsApp::new(cc))))).await.expect("the interface could not be started");
    });
}
