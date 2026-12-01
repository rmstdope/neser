//! SNES console and platform integration.

pub mod config;
pub mod save_state;
pub mod snes;

pub use snes::{Snes, SnesDebugProbe};
