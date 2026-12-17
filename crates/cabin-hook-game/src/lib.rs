//! cabin-hook-game — injected DLL that hooks FMOD Studio's update in
//! `eurotrucks2.exe` and attaches the 4.1-cabin spatial DSP to `bus:/radio`.
//!
//! Windows-only. On other platforms this crate compiles to an empty cdylib so
//! the workspace still builds for tests.

#[cfg(windows)]
pub mod dsp;
#[cfg(windows)]
pub mod engine;
#[cfg(windows)]
pub mod fmod;
#[cfg(windows)]
pub mod hook;
#[cfg(windows)]
pub mod iat;
#[cfg(windows)]
pub mod log;
