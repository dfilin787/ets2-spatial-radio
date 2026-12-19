//! Spatial target computation — mirror of `compute_spatial_targets()` from
//! `LiveCabinDSP.c`. Produces the per-speaker delays and binaural gains that
//! the mixer thread smooths towards sample-by-sample.

use crate::settings::CabinSettings;

/// Target acoustic state updated on the game thread and smoothed sample-by-sample
/// on the mixer thread for click-free 360-degree head rotation.
/// Mirror of the `SpatialTargets` struct from `LiveCabinDSP.c`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialTargets {
    pub delay_l: [f32; 4],
    pub delay_r: [f32; 4],
    pub low_gain_l: [f32; 4],
    pub low_gain_r: [f32; 4],
    pub high_gain_l: [f32; 4],
    pub high_gain_r: [f32; 4],
    pub sub_gain: f32,
    pub refl_gain_l: f32,
    pub refl_gain_r: f32,
    pub dry_blend: f32,
}

impl SpatialTargets {
    pub const ZERO: SpatialTargets = SpatialTargets {
        delay_l: [0.0; 4],
        delay_r: [0.0; 4],
        low_gain_l: [0.0; 4],
        low_gain_r: [0.0; 4],
        high_gain_l: [0.0; 4],
        high_gain_r: [0.0; 4],
        sub_gain: 0.0,
        refl_gain_l: 0.0,
        refl_gain_r: 0.0,
        dry_blend: 0.0,
    };
}

#[inline]
fn clamp_float(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// Compute the target spatial state for the given game inputs.
///
/// * `rot_rad`   – cabin head rotation in radians (`cabin_rot`)
/// * `cabin_out` – 0..1 how far the head leans out of the cab (`cabin_out`)
/// * `wnd_left`  – 0..1 left window open amount (`wnd_left`)
/// * `wnd_right` – 0..1 right window open amount (`wnd_right`)
pub fn compute_spatial_targets(
    settings: &CabinSettings,
    rot_rad: f32,
    cabin_out: f32,
    wnd_left: f32,
    wnd_right: f32,
) -> SpatialTargets {
    compute_spatial_targets_fs(settings, rot_rad, cabin_out, wnd_left, wnd_right, 48000)
}

/// Rate-aware variant: delays are specified in samples at the given rate.
pub fn compute_spatial_targets_fs(
    settings: &CabinSettings,
    rot_rad: f32,
    cabin_out: f32,
    wnd_left: f32,
    wnd_right: f32,
    sample_rate: usize,
) -> SpatialTargets {
    let rate_k = 48000.0 / sample_rate.max(1) as f32;
    let s = *settings;
    let pos = s.position;
    let window_open = 0.5 * (wnd_left + wnd_right);
    let exterior_atten = 1.0 - 0.55 * cabin_out;

    // Physical speaker azimuths (radians) around the driver's seat in cabin coords:
    //   0: Front Left  (FL) — driver door / A-pillar (-33 deg)
    //   1: Front Right (FR) — passenger dash / door (+50 deg, further across cab)
    //   2: Rear Left   (RL) — sleeper / rear B-pillar behind driver (-136 deg)
    //   3: Rear Right  (RR) — sleeper / rear B-pillar behind passenger (+140 deg)
    let spk_angles = [
        -0.58 + (0.28 * pos),
        0.87 + (0.28 * pos),
        -2.37 + (0.14 * pos),
        2.44 + (0.14 * pos),
    ];

    // Base acoustic propagation delays in samples at 48 kHz (1 ms = 48 samples):
    //   FL ~0.95 ms, FR ~2.35 ms across the dash, RL ~3.55 ms, RR ~4.85 ms.
    let base_delays = [
        (46.0 + (28.0 * pos)) * rate_k,
        (113.0 - (28.0 * pos)) * rate_k,
        (170.0 + (14.0 * pos)) * rate_k,
        (232.0 - (14.0 * pos)) * rate_k,
    ];

    let base_gains = [
        s.front_gain * (1.02 - 0.10 * pos) * exterior_atten,
        s.front_gain * (0.92 + 0.10 * pos) * exterior_atten,
        s.rear_gain * (0.98 - 0.06 * pos) * exterior_atten,
        s.rear_gain * (0.90 + 0.06 * pos) * exterior_atten,
    ];

    let mut next = SpatialTargets::ZERO;

    for k in 0..4 {
        // Angle of speaker k relative to driver's nose.
        let rel_angle = spk_angles[k] - rot_rad;
        let az = rel_angle.sin(); // -1 = directly left ear, +1 = directly right ear
        let front_cos = rel_angle.cos(); // +1 = directly in front, -1 = behind

        // Binaural ITD: +/- 15 samples at 48k (~0.62 ms interaural span).
        let itd = 15.0 * rate_k * az;
        next.delay_l[k] = base_delays[k] + itd;
        next.delay_r[k] = base_delays[k] - itd;

        // Pinna front/back directivity.
        let front_factor = 0.5 * (1.0 + front_cos); // 0 behind head, 1 in front of face
        let pinna_high = 0.56 + 0.44 * front_factor;
        let pinna_low = 0.86 + 0.14 * front_factor;

        // Binaural head-shadowing (ILD).
        let pan_strength = 0.55 + 0.35 * s.amount;
        let low_ild_l = clamp_float(1.0 - (0.34 * pan_strength * az), 0.45, 1.35);
        let low_ild_r = clamp_float(1.0 + (0.34 * pan_strength * az), 0.45, 1.35);
        let high_ild_l = clamp_float(1.0 - (0.78 * pan_strength * az), 0.16, 1.55);
        let high_ild_r = clamp_float(1.0 + (0.78 * pan_strength * az), 0.16, 1.55);

        next.low_gain_l[k] = base_gains[k] * pinna_low * low_ild_l;
        next.low_gain_r[k] = base_gains[k] * pinna_low * low_ild_r;
        next.high_gain_l[k] = base_gains[k] * pinna_high * high_ild_l;
        next.high_gain_r[k] = base_gains[k] * pinna_high * high_ild_r;
    }

    // Under-seat subwoofer loses cabin pressure when windows or doors/camera open.
    let cabin_seal = clamp_float(1.0 - 0.45 * window_open - 0.65 * cabin_out, 0.15, 1.0);
    next.sub_gain = s.sub_gain * cabin_seal;

    // Asymmetric side-glass reflections.
    let refl_seal_l = clamp_float(1.0 - 0.55 * wnd_left - 0.70 * cabin_out, 0.10, 1.0);
    let refl_seal_r = clamp_float(1.0 - 0.55 * wnd_right - 0.70 * cabin_out, 0.10, 1.0);
    next.refl_gain_l = s.reflection_gain * refl_seal_l;
    next.refl_gain_r = s.reflection_gain * refl_seal_r;

    // Dry blend only when user lowers Cabin Effect below ~25%.
    next.dry_blend = clamp_float(1.0 - (s.amount * 1.15), 0.0, 0.80);

    next
}
