//! Shared-memory "cabin bus" between the launcher, the in-game hook and the
//! music-app hooks.
//!
//! Layout is `#[repr(C)]` over a fixed-size mapping so all processes agree on
//! the ABI. Filled in during milestone M1/M3; this crate is scaffolded now so
//! the workspace builds and the DSP core can depend only on plain data.
//!
//! TODO(M1): implement `CabinBus` with CreateFileMappingW / MapViewOfFile
//! (Windows) exposing:
//!   - resolved CabinSettings (preset/intensity/rear/position)
//!   - live game state (cabin_rot, wnd_left, wnd_right, cabin_out)
//!   - "external music playing" flag used to duck `bus:/radio`
//!   - a monotonic generation counter so readers know when to recompute targets

#![forbid(unsafe_code)]

use cabin_dsp::CabinSettings;

/// Snapshot of everything the DSP needs, readable across processes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CabinBusSnapshot {
    pub settings: CabinSettings,
    pub cabin_rot: f32,
    pub wnd_left: f32,
    pub wnd_right: f32,
    pub cabin_out: f32,
    /// 0..1 how much to duck the in-game radio because external music plays.
    pub duck: f32,
    /// Bumped every time a writer changes the snapshot.
    pub generation: u32,
}

impl Default for CabinBusSnapshot {
    fn default() -> Self {
        CabinBusSnapshot {
            settings: CabinSettings::default(),
            cabin_rot: 0.0,
            wnd_left: 0.0,
            wnd_right: 0.0,
            cabin_out: 0.0,
            duck: 0.0,
            generation: 0,
        }
    }
}
