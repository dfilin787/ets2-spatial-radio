//! Global DSP state and the FMOD read callback (the audio hot path).
//!
//! Mirrors `CabinDSPState` + `cabin_spatial_dsp_read()` from `LiveCabinDSP.c`.
//! The processing math lives in the `cabin-dsp` crate; this module only
//! bridges FMOD's interleaved buffers to it and reads live config.

#![cfg(windows)]

use cabin_dsp::spatial::{compute_spatial_targets, SpatialTargets};
use cabin_dsp::state::CabinDSPState;
use cabin_dsp::CabinSettings;
use std::ffi::{c_int, c_uint, c_void};
use std::sync::{Mutex, OnceLock};

use crate::fmod::{FMOD_RESULT, FMOD_OK};

/// Snapshot of what the mixer thread needs, refreshed from the shared bus.
struct LiveConfig {
    settings: CabinSettings,
    rot: f32,
    cabin_out: f32,
    wnd_left: f32,
    wnd_right: f32,
    generation: u32,
}

static STATE: OnceLock<Mutex<CabinDSPState>> = OnceLock::new();
static LIVE: OnceLock<Mutex<LiveConfig>> = OnceLock::new();

fn state() -> &'static Mutex<CabinDSPState> {
    STATE.get_or_init(|| Mutex::new(CabinDSPState::new()))
}

fn live() -> &'static Mutex<LiveConfig> {
    LIVE.get_or_init(|| {
        Mutex::new(LiveConfig {
            settings: CabinSettings::default(),
            rot: 0.0,
            cabin_out: 0.0,
            wnd_left: 0.0,
            wnd_right: 0.0,
            generation: u32::MAX,
        })
    })
}

/// Update the live config (called from the game-update thread with fresh
/// values read from FMOD/studio params + shared bus).
pub fn set_live(settings: CabinSettings, rot: f32, cabin_out: f32, wnd_left: f32, wnd_right: f32, generation: u32) {
    if let Ok(mut l) = live().lock() {
        l.settings = settings;
        l.rot = rot;
        l.cabin_out = cabin_out;
        l.wnd_left = wnd_left;
        l.wnd_right = wnd_right;
        l.generation = generation;
    }
    // Recompute spatial targets for the mixer thread.
    let targets: SpatialTargets = compute_spatial_targets(&settings, rot, cabin_out, wnd_left, wnd_right);
    if let Ok(mut st) = state().lock() {
        st.set_target(targets);
        st.set_crossfeed(settings.crossfeed);
    }
}

/// FMOD DSP read callback. Processes one interleaved block in place.
///
/// # Safety
/// Called by FMOD's mixer thread with valid buffers per the DSP contract.
pub unsafe extern "C" fn cabin_read(
    _dsp_state: *mut c_void,
    inbuffer: *mut f32,
    outbuffer: *mut f32,
    length: c_uint,
    inchannels: c_int,
    outchannels: *mut c_int,
) -> FMOD_RESULT {
    if !outchannels.is_null() {
        *outchannels = inchannels;
    }
    if inbuffer.is_null() || inchannels < 1 || length == 0 {
        return FMOD_OK;
    }
    // Mono: pass through unchanged.
    if inchannels < 2 {
        if !outbuffer.is_null() && outbuffer != inbuffer {
            std::ptr::copy_nonoverlapping(inbuffer, outbuffer, length as usize);
        }
        return FMOD_OK;
    }

    let frames = length as usize;
    let ch = inchannels as usize;
    let dst = if outbuffer.is_null() { inbuffer } else { outbuffer };

    // If out != in, copy the interleaved input across first (so channels >2 and
    // the L/R we overwrite are present).
    if dst != inbuffer {
        std::ptr::copy_nonoverlapping(inbuffer, dst, frames * ch);
    }

    // Process frame-by-frame, in place on `dst`.
    if let Ok(mut st) = state().lock() {
        let mut tmp = [0.0f32; 2];
        for i in 0..frames {
            let base = i * ch;
            tmp[0] = *dst.add(base);
            tmp[1] = *dst.add(base + 1);
            st.process_interleaved(&mut tmp, 1, 2);
            *dst.add(base) = tmp[0];
            *dst.add(base + 1) = tmp[1];
            // channels >= 3 are left untouched (already copied above).
        }
    }
    FMOD_OK
}
