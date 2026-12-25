//! Virtual bench of the Steel's Plazma ST-S. Documentation: `crates/sts-sim/AGENTS.md`.

pub mod bench;
pub mod run;

mod model;
mod physics;
#[cfg(feature = "window")]
mod render;

pub use model::*;
pub use physics::*;
#[cfg(feature = "window")]
pub use render::*;
