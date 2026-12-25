//! Talking to the machine: connections, commands, SD card, virtual machine.

pub mod controller;
pub mod demo;
pub mod demo_update;
pub mod grbl;
#[cfg(not(target_arch = "wasm32"))]
pub mod host;
pub mod record;
pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod serial;
pub mod tcp;
pub mod ymodem;
