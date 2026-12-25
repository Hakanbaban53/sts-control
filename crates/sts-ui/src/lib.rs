//! Steel's Plazma ST-S machine screen (egui). The same code runs on the desktop (Windows, Linux, macOS, Raspberry Pi),
//! in a browser (WASM) and on Android. Phone, tablet, square and desktop layouts by screen size.

pub mod app;
mod platform;
mod style;
mod view;

pub use app::StsApp;
#[cfg(target_os = "android")]
pub use platform::android::run_android;
pub use platform::*;
pub use sts_core::applog;
pub use style::*;
pub use view::*;
