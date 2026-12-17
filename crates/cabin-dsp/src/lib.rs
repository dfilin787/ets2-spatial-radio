//! cabin-dsp — 4.1-cabin 3D spatial audio DSP core.
//!
//! Faithful Rust port of `LiveCabinDSP.c` from the original
//! [ets2-spatial-radio](https://github.com/uawannacry/ets2-spatial-radio)
//! project (GPL-3.0). The processing math is kept bit-for-bit equivalent
//! to the C original so golden tests can compare against reference output.
//!
//! Simulates a physical 4.1-speaker truck/car cabin around the driver's head:
//!   1. Front Left (FL) door/dash speaker
//!   2. Front Right (FR) passenger dash/door speaker (with cross-cab Haas delay)
//!   3. Rear Left (RL) sleeper/B-pillar surround speaker
//!   4. Rear Right (RR) sleeper/B-pillar surround speaker
//!   5. Under-seat / sleeper subwoofer (< 115 Hz cabin pressure)
//!   6. 4-tap windshield / side-glass / sleeper-wall early reflections
//!
//! Every speaker source is spatialized in real time at 48 kHz using:
//!   - Fractional-sample Binaural ITD (Interaural Time Difference)
//!   - 2-band Binaural Head-Shadowing (low diffraction vs. high shadowing)
//!   - Front/back Pinna directivity cues as you rotate the camera 360 deg
//!   - Asymmetric window-open acoustic bleed (wnd_left, wnd_right, cabin_out)

#![forbid(unsafe_code)]

pub mod settings;
pub mod spatial;
pub mod state;

pub use settings::{CabinSettings, Preset};
pub use spatial::compute_spatial_targets;
pub use state::CabinDSPState;

/// Size of each per-speaker circular delay buffer (samples at 48 kHz).
pub const CABIN_DELAY_SIZE: usize = 4096;
/// Mask for fast modulo indexing into the delay buffers.
pub const CABIN_DELAY_MASK: u32 = (CABIN_DELAY_SIZE - 1) as u32;
