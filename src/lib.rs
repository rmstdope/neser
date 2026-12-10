// Internal library for testing purposes only
// This is not published or exposed externally

pub mod gb;
pub mod gba;
pub mod n64;
pub mod nes;
pub mod platform;
pub mod snes;

#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm.rs"]
pub mod wasm;
#[path = "frontends/web/wasm_autorun_state.rs"]
pub mod wasm_autorun;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_gb.rs"]
pub mod wasm_gb;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_gba.rs"]
pub mod wasm_gba;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_gba_debugger.rs"]
pub mod wasm_gba_debugger;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_gba_ppu_viewer.rs"]
pub mod wasm_gba_ppu_viewer;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_lockstep.rs"]
pub mod wasm_lockstep;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_n64.rs"]
pub mod wasm_n64;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_n64_bench.rs"]
pub mod wasm_n64_bench;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_snes.rs"]
pub mod wasm_snes;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_snes_debugger.rs"]
pub mod wasm_snes_debugger;
#[cfg(feature = "wasm")]
#[path = "frontends/web/wasm_snes_ppu_viewer.rs"]
pub mod wasm_snes_ppu_viewer;
#[cfg(all(test, feature = "wasm", target_arch = "wasm32"))]
#[path = "frontends/web/wasm_tests.rs"]
mod wasm_tests;
#[path = "frontends/web/web_console.rs"]
pub mod web_console;

pub mod frontends;
