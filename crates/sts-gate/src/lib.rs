//! Board-independent core of the network card.
//!
//! There is no hardware, network library or clock here: incoming bytes and the time are handed in, and what has to be sent
//! is listed outside. The board-specific layer (ESP32, Pico, the imitation on a computer) only carries it.
//!
//! - [`frame`]: messages between a phone/computer and the network card (the same over TCP and WebSocket).
//! - [`auth`]: pairing, login and command signatures.
//! - [`update`]: receiving a signed package, installing it, and going back if it does not hold.
//! - [`web`]: interface files and WebSocket for browsers.
//! - [`hub`]: the loop of the connections.
//! - [`keep`]: the network card's flash record.
//! - [`lan`]: being found by name, and handing out addresses on the machine's own Wi-Fi.
//! - [`serial`]: the two wires to the main Pico.
//! - [`gate`]: one person in control at a time, taking over, and what to do when a connection breaks.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod auth;
pub mod frame;
pub mod gate;
pub mod hub;
pub mod keep;
pub mod lan;
pub mod serial;
pub mod torch;
pub mod update;
pub mod web;

pub use auth::{Device, DeviceId, Nonce, Secret, Session};
pub use frame::{Decoder, FromGate, Net, PORT, PROTO, Refusal, Role, Take, ToGate};
pub use gate::{Card, Gate, Out, Paired};
pub use hub::{Hub, Todo, Wire};
pub use update::{Store, Update, Why};
