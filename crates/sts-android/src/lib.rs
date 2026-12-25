//! Android entry point. A phone or tablet connects over the network, or with a USB cable and an OTG adapter (`sts_core::serial`).
//! Build: `cargo sts android`, or `cargo sts android --bench` with the virtual bench inside (needs the Android NDK and SDK).

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    // `adb logcat` shows the lines of the log file too
    let _ = sts_ui::applog::ECHO.set(Box::new(android_logger::AndroidLogger::new(android_logger::Config::default().with_max_level(log::LevelFilter::Info))));
    #[cfg(feature = "bench")]
    let bench = Some(sts_sim::window::open_inside as sts_ui::app::OpenInside);
    #[cfg(not(feature = "bench"))]
    let bench = None;
    if let Err(e) = sts_ui::run_android(app, bench) {
        log::error!("sts-ui: {e}");
    }
}
