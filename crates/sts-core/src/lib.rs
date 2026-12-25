//! Core of Steels Control.
//!
//! - Reading files: ESSI/MPG, AJAN G-code (.CAM/.NC), general G-code → [`Program`]
//! - [`export::to_grbl`]: plain G-code for grblHAL (M3/M5 torch, G4 pierce delay)
//! - Preview geometry, dimensions and time estimate
//! - [`controller::Controller`]: connecting to grblHAL, sending jobs, hold/resume/stop, jogging
//! - [`demo::Demo`]: virtual machine for trying the interface without a board
//!
//! The interface on the desktop, on Android and in the browser (WASM), the `sts` commands and the virtual bench share this library.

// Folders are only for order: modules are used directly as `sts_core::desk`, `sts_core::job`.
#[cfg(target_os = "android")]
pub mod android;
mod app;
mod format;
mod machine;
mod work;

pub use app::*;
pub use format::*;
pub use machine::*;
pub use work::*;

pub use controller::Controller;
pub use export::ExportOptions;
pub use lang::Lang;
pub use load::load;
pub use program::{Bounds, Format, Kind, Op, P, Path, Program, Stats};
pub use sts_gate::auth;
pub use sts_gate::web::WS_PATH;
pub use sts_gate::{Card, Device, DeviceId, Net, Paired, Refusal, Role, Secret, Take, Update, Why};
pub use sts_package;
pub use sts_package::app::{ID, NAME};

/// The machine can be connected with a USB cable. A browser reaches it only over the network.
pub const USB: bool = !cfg!(target_arch = "wasm32");

/// Folder for application data (set by `run_android` on Android).
pub static DATA_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Folder for files such as the journal and pairing data. None in a browser.
pub fn data_dir() -> Option<std::path::PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    DATA_DIR.get().cloned().or_else(|| {
        let env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from);
        if cfg!(windows) {
            env("APPDATA").map(|p| p.join(ID))
        } else if cfg!(target_os = "macos") {
            env("HOME").map(|p| p.join("Library/Application Support").join(ID))
        } else {
            env("XDG_DATA_HOME").map(|p| p.join(ID)).or_else(|| env("HOME").map(|p| p.join(".local/share").join(ID)))
        }
    })
}

/// The lock of what several threads share, also after one of them panicked with it: what we keep in them is whole after every write.
pub fn held<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Rewrites a file: it is written next to the old one first and then takes its place, so an app that ends meanwhile leaves the old one whole.
/// It does not wait for the disk, so the window may call it during a cut. A power cut in the next seconds can cost the file on some file systems.
pub fn save_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    replace_file(path, bytes, false)
}

/// [`save_file`] that waits until the new content is on the disk: after a power cut there is the old file or the new one. Can take long, not for the window.
pub fn save_file_synced(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    replace_file(path, bytes, true)
}

fn replace_file(path: &std::path::Path, bytes: &[u8], sync: bool) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let new = path.with_extension("new");
    std::fs::write(&new, bytes)?;
    if sync {
        std::fs::File::options().write(true).open(&new)?.sync_all()?;
    }
    std::fs::rename(new, path)
}
