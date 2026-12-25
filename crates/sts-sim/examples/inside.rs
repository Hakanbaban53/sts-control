//! The app with the virtual bench inside it, the way it runs on Android, in a window the size of a phone:
//! `cargo run -p sts-sim --example inside`. STS_WINDOW=844x390 for another size; arguments go to the app.

fn main() -> eframe::Result {
    let size = std::env::var("STS_WINDOW").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]))).unwrap_or([390.0f32, 844.0]);
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size), renderer: eframe::Renderer::Glow, ..Default::default() };
    let app = |cc: &eframe::CreationContext| {
        let mut a = sts_ui::StsApp::with_settings(Default::default());
        a.open_inside = Some(sts_sim::window::open_inside);
        cc.egui_ctx.set_fonts(sts_ui::theme::fonts());
        std::env::args().skip(1).for_each(|x| a.arg(&x));
        Ok(Box::new(a) as Box<dyn eframe::App>)
    };
    eframe::run_native("sts-inside", options, Box::new(app))
}
