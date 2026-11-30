#[cfg(not(target_arch = "wasm32"))]
pub mod debugger_tests;
pub mod gba_suite_runner;
pub mod gba_suite_tests;
pub mod save_state_tests;
