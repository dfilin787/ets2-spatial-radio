//! Behavior tests for the DSP state machine (smoothing, delay lines, stability).

use cabin_dsp::spatial::compute_spatial_targets;
use cabin_dsp::{CabinSettings, CabinDSPState, Preset};

fn setup_state(amount: f32, rear: f32, position: f32) -> (CabinSettings, CabinDSPState) {
    let settings = CabinSettings::from_preset(Preset::Premium, amount, rear, position);
    let targets = compute_spatial_targets(&settings, 0.0, 0.0, 0.0, 0.0);
    let mut state = CabinDSPState::new();
    state.set_target(targets);
    state.set_crossfeed(settings.crossfeed);
    (settings, state)
}

#[test]
fn stereo_process_runs_and_stays_finite() {
    let (_, mut state) = setup_state(0.72, 0.75, 0.12);
    // 10 seconds of audio at 48 kHz
    let frames = 480_000;
    let mut data = vec![0.0f32; frames * 2];
    for (i, x) in data.iter_mut().enumerate() {
        // Sine sweep-ish input
        let t = i as f32 / 480_000.0;
        let phase = i as f32 * 0.05;
        *x = 0.8 * (2.0 * std::f32::consts::PI * t * 220.0 + phase).sin();
    }
    state.process_stereo(&mut data);
    for &x in &data {
        assert!(x.is_finite(), "output contains non-finite sample: {x}");
    }
}

#[test]
fn mono_passthrough() {
    let (_, mut state) = setup_state(0.72, 0.75, 0.12);
    let input = vec![0.5f32; 480];
    let mut data = input.clone();
    state.process_interleaved(&mut data, 480, 1);
    assert_eq!(data, input, "mono input must pass through unchanged");
}

#[test]
fn zero_amount_yields_dry_signal() {
    // amount=0 → dry_blend = 1.0 → output == input (after smoothing warms up)
    let (settings, mut state) = setup_state(0.0, 0.0, 0.0);
    assert!((settings.amount - 0.0).abs() < 1e-6);
    let targets = compute_spatial_targets(&settings, 0.0, 0.0, 0.0, 0.0);
    state.set_target(targets);
    let mut data = vec![0.3f32; 4800 * 2];
    state.process_stereo(&mut data);
    // dry_blend starts at 0 in current, smoothed toward 1.0 with SMOOTH=0.0025;
    // after 4800 frames the smoothed value must be very close to 1.
    let out = data[4799 * 2];
    assert!(out > 0.29 && out < 0.31, "zero amount should converge to dry, got {out}");
}

#[test]
fn head_rotation_changes_stereo_balance() {
    let (settings, _state) = setup_state(0.9, 0.75, 0.12);
    // Feed a tone, rotate head fully left vs fully right, compare L/R energy.
    let run = |rot: f32| -> (f64, f64) {
        let targets = compute_spatial_targets(&settings, rot, 0.0, 0.0, 0.0);
        let mut st = CabinDSPState::new();
        st.set_target(targets);
        st.set_crossfeed(settings.crossfeed);
        let frames = 96_000; // 2 s
        let mut data = vec![0.0f32; frames * 2];
        for i in 0..frames {
            let x = (i as f32 * 0.05).sin() * 0.5;
            data[i * 2] = x;
            data[i * 2 + 1] = x;
        }
        st.process_stereo(&mut data);
        let l: f64 = data.iter().step_by(2).map(|&x| (x as f64) * (x as f64)).sum();
        let r: f64 = data.iter().skip(1).step_by(2).map(|&x| (x as f64) * (x as f64)).sum();
        (l, r)
    };
    let (l_left, r_left) = run(-1.2);
    let (l_right, r_right) = run(1.2);
    // Turning head left should favor the left ear and vice versa.
    assert!(l_left > r_left, "rot<0: expected L>R, got {l_left} vs {r_left}");
    assert!(l_right < r_right, "rot>0: expected L<R, got {l_left} vs {r_right}");
}

#[test]
fn state_is_deterministic() {
    let make = || {
        let (_s, mut st) = setup_state(0.72, 0.75, 0.12);
        let mut data = vec![0.0f32; 4800 * 2];
        for i in 0..4800 {
            let x = (i as f32 * 0.03).sin();
            data[i * 2] = x;
            data[i * 2 + 1] = -x;
        }
        st.process_stereo(&mut data);
        data
    };
    let a = make();
    let b = make();
    assert_eq!(a, b, "identical inputs must produce identical outputs");
}

#[test]
fn smoothing_is_click_free_on_target_jump() {
    // A jump in rotation target must not produce an instantaneous output jump.
    let (settings, mut state) = setup_state(0.9, 0.75, 0.0);
    let mut data = vec![0.0f32; 4800 * 2];
    for i in 0..4800 {
        let x = (i as f32 * 0.02).sin();
        data[i * 2] = x;
        data[i * 2 + 1] = x;
    }
    state.process_stereo(&mut data);
    // Swap to an extreme rotation.
    let t2 = compute_spatial_targets(&settings, 3.0, 0.0, 1.0, 1.0);
    state.set_target(t2);
    let prev_l = data[4799 * 2];
    let mut data2 = vec![0.0f32; 64 * 2];
    for i in 0..64 {
        let x = ((4799 + i) as f32 * 0.02).sin();
        data2[i * 2] = x;
        data2[i * 2 + 1] = x;
    }
    state.process_stereo(&mut data2);
    for i in 0..64 {
        let delta = (data2[i * 2] - prev_l).abs();
        assert!(
            delta < 0.5,
            "click-free smoothing violated: jump {delta} at frame {i}"
        );
    }
}

#[test]
fn write_pos_wraps_at_mask() {
    let (_, mut state) = setup_state(0.72, 0.75, 0.12);
    let mut data = vec![0.0f32; 5000 * 2];
    state.process_stereo(&mut data);
    assert!(state.write_pos() < 4096);
}
