//! Things specific to the operating system and the browser.

#[cfg(target_os = "android")]
pub mod android;
pub mod paste;
#[cfg(desktop)]
pub mod picker;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings_file;
pub mod system;
#[cfg(target_arch = "wasm32")]
pub mod web;
