//! Real-time 48 kHz 3D multi-speaker cabin DSP.
//!
//! Mirror of the `cabin_spatial_dsp_read()` callback and `CabinDSPState`
//! struct from `LiveCabinDSP.c`. Processes interleaved f32 frames in place.

use crate::spatial::SpatialTargets;
use crate::{CABIN_DELAY_MASK, CABIN_DELAY_SIZE};

// Filter coefficients at 48 kHz (identical to the C original):
//   rear_alpha  (~3.2 kHz): warm rear sleeper/B-pillar cone roll-off
//   split_alpha (~850 Hz):  separates diffracting low/body from directional highs
//   sub_alpha   (~115 Hz):  under-seat / sleeper subwoofer crossover
//   refl_alpha  (~2.5 kHz): cabin upholstery / glass reflection damping
const REAR_ALPHA: f32 = 0.34;
const SPLIT_ALPHA: f32 = 0.105;
const SUB_ALPHA: f32 = 0.015;
const REFL_ALPHA: f32 = 0.28;
const SMOOTH: f32 = 0.0025;

/// Persistent per-stream DSP state.
pub struct CabinDSPState {
    front_l: [f32; CABIN_DELAY_SIZE],
    front_r: [f32; CABIN_DELAY_SIZE],
    rear_l: [f32; CABIN_DELAY_SIZE],
    rear_r: [f32; CABIN_DELAY_SIZE],
    sub_buf: [f32; CABIN_DELAY_SIZE],
    write_pos: u32,

    // One-pole filter states.
    rear_lp_l: f32,
    rear_lp_r: f32,
    spk_lp: [f32; 4],
    sub_lp1: f32,
    sub_lp2: f32,
    refl_lp_l: f32,
    refl_lp_r: f32,

    // Smoothed per-sample parameters, steered towards `target`.
    current: SpatialTargets,
    target: SpatialTargets,
    crossfeed: f32,
    initialized: bool,
}

#[inline]
fn read_delay_frac(buf: &[f32; CABIN_DELAY_SIZE], write_pos: u32, mut delay_samples: f32) -> f32 {
    if delay_samples < 1.0 {
        delay_samples = 1.0;
    }
    let max = (CABIN_DELAY_SIZE - 4) as f32;
    if delay_samples > max {
        delay_samples = max;
    }
    let d_int = delay_samples as i32;
    let frac = delay_samples - d_int as f32;
    let idx0 = (write_pos as i32 - d_int) as u32 & CABIN_DELAY_MASK;
    let idx1 = (idx0 as i32 - 1) as u32 & CABIN_DELAY_MASK;
    let a = buf[idx0 as usize];
    let b = buf[idx1 as usize];
    a + frac * (b - a)
}

impl Default for CabinDSPState {
    fn default() -> Self {
        Self::new()
    }
}

impl CabinDSPState {
    pub fn new() -> Self {
        CabinDSPState {
            front_l: [0.0; CABIN_DELAY_SIZE],
            front_r: [0.0; CABIN_DELAY_SIZE],
            rear_l: [0.0; CABIN_DELAY_SIZE],
            rear_r: [0.0; CABIN_DELAY_SIZE],
            sub_buf: [0.0; CABIN_DELAY_SIZE],
            write_pos: 0,
            rear_lp_l: 0.0,
            rear_lp_r: 0.0,
            spk_lp: [0.0; 4],
            sub_lp1: 0.0,
            sub_lp2: 0.0,
            refl_lp_l: 0.0,
            refl_lp_r: 0.0,
            current: SpatialTargets::ZERO,
            target: SpatialTargets::ZERO,
            crossfeed: 0.0,
            initialized: false,
        }
    }

    /// Set the target spatial state (computed on the control thread).
    pub fn set_target(&mut self, target: SpatialTargets) {
        self.target = target;
    }

    /// Set the crossfeed amount (from `CabinSettings::crossfeed`).
    pub fn set_crossfeed(&mut self, crossfeed: f32) {
        self.crossfeed = crossfeed;
    }

    /// Enable/disable and reset filter state cleanly (e.g. when re-attaching).
    pub fn reset(&mut self) {
        *self = CabinDSPState::new();
    }

    #[inline]
    pub fn write_pos(&self) -> u32 {
        self.write_pos
    }

    /// Process one stereo frame; returns the modified (L, R).
    #[inline]
    fn process_frame(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let tgt = self.target;
        if !self.initialized {
            self.current = tgt;
            self.initialized = true;
        }

        // Smoothly interpolate spatial targets sample-by-sample (click-free head turns).
        for s in 0..4 {
            self.current.delay_l[s] += SMOOTH * (tgt.delay_l[s] - self.current.delay_l[s]);
            self.current.delay_r[s] += SMOOTH * (tgt.delay_r[s] - self.current.delay_r[s]);
            self.current.low_gain_l[s] += SMOOTH * (tgt.low_gain_l[s] - self.current.low_gain_l[s]);
            self.current.low_gain_r[s] += SMOOTH * (tgt.low_gain_r[s] - self.current.low_gain_r[s]);
            self.current.high_gain_l[s] += SMOOTH * (tgt.high_gain_l[s] - self.current.high_gain_l[s]);
            self.current.high_gain_r[s] += SMOOTH * (tgt.high_gain_r[s] - self.current.high_gain_r[s]);
        }
        self.current.sub_gain += SMOOTH * (tgt.sub_gain - self.current.sub_gain);
        self.current.refl_gain_l += SMOOTH * (tgt.refl_gain_l - self.current.refl_gain_l);
        self.current.refl_gain_r += SMOOTH * (tgt.refl_gain_r - self.current.refl_gain_r);
        self.current.dry_blend += SMOOTH * (tgt.dry_blend - self.current.dry_blend);

        let wp = self.write_pos;
        let cross = self.crossfeed;

        // 1. Feed Front Left & Front Right speaker buffers.
        self.front_l[wp as usize] = in_l;
        self.front_r[wp as usize] = in_r;

        // 2. Rear speakers: warm contour + acoustic cross-blend.
        let rear_src_l = in_l * (1.0 - cross) + in_r * cross;
        let rear_src_r = in_r * (1.0 - cross) + in_l * cross;
        self.rear_lp_l += REAR_ALPHA * (rear_src_l - self.rear_lp_l);
        self.rear_lp_r += REAR_ALPHA * (rear_src_r - self.rear_lp_r);
        self.rear_l[wp as usize] = self.rear_lp_l + 0.55 * (rear_src_l - self.rear_lp_l);
        self.rear_r[wp as usize] = self.rear_lp_r + 0.55 * (rear_src_r - self.rear_lp_r);

        // 3. Under-seat / bunk subwoofer (2nd-order 115 Hz low-pass).
        let mono = 0.5 * (in_l + in_r);
        self.sub_lp1 += SUB_ALPHA * (mono - self.sub_lp1);
        self.sub_lp2 += SUB_ALPHA * (self.sub_lp1 - self.sub_lp2);
        self.sub_buf[wp as usize] = self.sub_lp2;

        // 4. Render all 4 physical speakers with Binaural ITD & 2-band ILD.
        let mut ear_l = 0.0f32;
        let mut ear_r = 0.0f32;

        for s in 0..4 {
            let (sample_l, sample_r) = {
                let buf = match s {
                    0 => &self.front_l,
                    1 => &self.front_r,
                    2 => &self.rear_l,
                    _ => &self.rear_r,
                };
                (
                    read_delay_frac(buf, wp, self.current.delay_l[s]),
                    read_delay_frac(buf, wp, self.current.delay_r[s]),
                )
            };

            // Speaker low/body crossover (~850 Hz).
            let avg_s = 0.5 * (sample_l + sample_r);
            self.spk_lp[s] += SPLIT_ALPHA * (avg_s - self.spk_lp[s]);
            let low_s = self.spk_lp[s];
            let high_l = sample_l - low_s;
            let high_r = sample_r - low_s;

            ear_l += low_s * self.current.low_gain_l[s] + high_l * self.current.high_gain_l[s];
            ear_r += low_s * self.current.low_gain_r[s] + high_r * self.current.high_gain_r[s];
        }

        // 5. Under-seat subwoofer (~2.8 ms propagation delay = 134 samples).
        let sub_sig = self.sub_buf[((wp.wrapping_sub(134)) & CABIN_DELAY_MASK) as usize] * self.current.sub_gain;
        ear_l += sub_sig;
        ear_r += sub_sig;

        // 6. 4-tap cabin early reflections.
        let tap1_l = self.front_l[((wp.wrapping_sub(552)) & CABIN_DELAY_MASK) as usize];
        let tap1_r = self.front_r[((wp.wrapping_sub(576)) & CABIN_DELAY_MASK) as usize];
        let tap2_l = self.front_r[((wp.wrapping_sub(902)) & CABIN_DELAY_MASK) as usize];
        let tap2_r = self.front_l[((wp.wrapping_sub(936)) & CABIN_DELAY_MASK) as usize];
        let tap3_l = self.rear_l[((wp.wrapping_sub(1348)) & CABIN_DELAY_MASK) as usize];
        let tap3_r = self.rear_r[((wp.wrapping_sub(1392)) & CABIN_DELAY_MASK) as usize];
        let tap4_l = self.rear_r[((wp.wrapping_sub(1940)) & CABIN_DELAY_MASK) as usize];
        let tap4_r = self.rear_l[((wp.wrapping_sub(1996)) & CABIN_DELAY_MASK) as usize];

        let raw_refl_l = 0.40 * tap1_l + 0.30 * tap2_l + 0.20 * tap3_l + 0.14 * tap4_l;
        let raw_refl_r = 0.40 * tap1_r + 0.30 * tap2_r + 0.20 * tap3_r + 0.14 * tap4_r;
        self.refl_lp_l += REFL_ALPHA * (raw_refl_l - self.refl_lp_l);
        self.refl_lp_r += REFL_ALPHA * (raw_refl_r - self.refl_lp_r);

        ear_l += self.refl_lp_l * self.current.refl_gain_l;
        ear_r += self.refl_lp_r * self.current.refl_gain_r;

        // Blend with dry signal when Cabin Effect slider is lowered toward 0.
        let dry = self.current.dry_blend;
        let wet = 1.0 - dry;
        let out_l = dry * in_l + wet * ear_l;
        let out_r = dry * in_r + wet * ear_r;

        self.write_pos = (wp + 1) & CABIN_DELAY_MASK;
        (out_l, out_r)
    }

    /// Process an interleaved f32 block in place.
    ///
    /// * `data`     – interleaved samples, `frames * channels` long
    /// * `frames`   – number of frames
    /// * `channels` – interleave width
    ///
    /// Mono streams are passed through unchanged; channels beyond the first
    /// two are copied through untouched (matches the C callback).
    pub fn process_interleaved(&mut self, data: &mut [f32], frames: usize, channels: usize) {
        if channels < 2 || frames == 0 {
            return;
        }
        for i in 0..frames {
            let base = i * channels;
            let (l, r) = self.process_frame(data[base], data[base + 1]);
            data[base] = l;
            data[base + 1] = r;
        }
    }

    /// Process a stereo (2-channel) f32 block in place.
    pub fn process_stereo(&mut self, data: &mut [f32]) {
        let frames = data.len() / 2;
        self.process_interleaved(data, frames, 2);
    }
}
