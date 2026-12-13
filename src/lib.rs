//! Live Formant. No audio device, network transport or host scheduling in the engine.
pub mod bridge;
pub mod engine;
pub mod parameters;
pub mod signal;

#[cfg(feature = "clap")]
mod clap;

pub mod editor;
pub mod view_bridge;
#[cfg(all(target_os = "windows", feature = "native"))]
/// cbindgen:ignore
mod windows_view;
