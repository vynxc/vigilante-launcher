//! Version-aware in-process hooks for `EOSSDK-Win64-Shipping.dll`.
//!
//! The implementation is shared between Linux (loaded into Proton/Wine game
//! processes through `LD_PRELOAD`) and Windows (loaded by the game-process
//! injector). All unknown SDK API layouts fail open.

pub mod detour;
mod native;

pub use native::start;

/// Append a line to the EOS hook log (used by the Windows payload wrapper for
/// process-propagation diagnostics).
pub fn log(message: &str) {
    native::log_line(message);
}
