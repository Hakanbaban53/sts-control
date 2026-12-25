//! State, settings, locks and language of the app: everything of it that is not drawing.

pub mod applog;
pub mod backup;
pub mod desk;
pub mod events;
pub mod files;
pub mod flash;
pub mod help;
pub mod lang;
pub mod lock;
pub mod rules;
pub mod settings;
#[cfg(not(target_arch = "wasm32"))]
pub mod updater;
