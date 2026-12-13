//! Live Formant. No audio device, network transport or host scheduling in the engine.
pub mod bridge;
pub mod engine;
pub mod parameters;
pub mod signal;

// Unwinding must stop on the Rust side of a non-unwinding ABI.
fn boundary<T>(failure: T, operation: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)).unwrap_or(failure)
}

#[cfg(any(test, feature = "clap"))]
mod clap;

pub mod editor;
pub mod view_bridge;
#[cfg(all(target_os = "windows", feature = "native"))]
/// cbindgen:ignore
mod windows_view;
