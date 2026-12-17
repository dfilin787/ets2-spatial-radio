//! Golden tests for `CabinSettings::from_preset` against the exact values
//! computed by `build_settings()` in the original `LiveCabinDSP.c`.

use cabin_dsp::{CabinSettings, Preset};

fn assert_close(a: f32, b: f32, name: &str) {
    assert!((a - b).abs() < 1e-6, "{name}: expected {b}, got {a}");
}

#[test]
fn premium_defaults_match_c_original() {
    // Default launcher values: intensity=0.72, rear=0.75, position=0.12
    let s = CabinSettings::from_preset(Preset::Premium, 0.72, 0.75, 0.12);
    assert_close(s.amount, 0.72, "amount");
    assert_close(s.low_gain, 1.6 * 0.72, "low_gain");
    assert_close(s.mid_gain, -0.6 * 0.72, "mid_gain");
    assert_close(s.high_gain, -0.8 * 0.72, "high_gain");
    assert_close(s.low_crossover, 220.0, "low_crossover");
    assert_close(s.high_crossover, 5000.0, "high_crossover");
    assert_close(s.front_gain, 0.56, "front_gain");
    assert_close(s.rear_gain, (0.28 + 0.34 * 0.72) * 0.75, "rear_gain");
    assert_close(s.sub_gain, 0.24 * 0.72, "sub_gain");
    assert_close(s.reflection_gain, 0.22 * 0.72, "reflection_gain");
    assert_close(s.crossfeed, 0.16 + 0.12 * 0.72, "crossfeed");
    assert_close(s.compressor_threshold, -10.0 - 5.0 * 0.72, "comp_threshold");
    assert_close(s.compressor_ratio, 1.25 + 1.1 * 0.72, "comp_ratio");
}

#[test]
fn warm_preset_matches_c_original() {
    let s = CabinSettings::from_preset(Preset::Warm, 0.72, 0.75, 0.12);
    assert_close(s.low_gain, 2.6 * 0.72, "low_gain");
    assert_close(s.mid_gain, -0.4 * 0.72, "mid_gain");
    assert_close(s.high_gain, -1.8 * 0.72, "high_gain");
    assert_close(s.front_gain, 0.52, "front_gain");
    assert_close(s.rear_gain, (0.34 + 0.38 * 0.72) * 0.75, "rear_gain");
    assert_close(s.sub_gain, 0.32 * 0.72, "sub_gain");
    assert_close(s.reflection_gain, 0.25 * 0.72, "reflection_gain");
    // Warm does not override crossfeed from the base values.
    assert_close(s.crossfeed, 0.16 + 0.12 * 0.72, "crossfeed");
}

#[test]
fn stock_preset_matches_c_original() {
    let s = CabinSettings::from_preset(Preset::Stock, 0.72, 0.75, 0.12);
    assert_close(s.low_gain, 2.8 * 0.72, "low_gain");
    assert_close(s.mid_gain, -1.5 * 0.72, "mid_gain");
    assert_close(s.high_gain, -2.8 * 0.72, "high_gain");
    assert_close(s.front_gain, 0.62, "front_gain");
    assert_close(s.rear_gain, (0.18 + 0.24 * 0.72) * 0.75, "rear_gain");
    assert_close(s.sub_gain, 0.14 * 0.72, "sub_gain");
    assert_close(s.reflection_gain, 0.28 * 0.72, "reflection_gain");
    assert_close(s.compressor_ratio, 1.5 + 1.4 * 0.72, "comp_ratio");
}

#[test]
fn spatial_preset_matches_c_original() {
    let s = CabinSettings::from_preset(Preset::Spatial, 0.72, 0.75, 0.12);
    assert_close(s.low_gain, 1.5 * 0.72, "low_gain");
    assert_close(s.mid_gain, -0.8 * 0.72, "mid_gain");
    assert_close(s.high_gain, -0.6 * 0.72, "high_gain");
    assert_close(s.front_gain, 0.50, "front_gain");
    assert_close(s.rear_gain, (0.38 + 0.44 * 0.72) * 0.75, "rear_gain");
    assert_close(s.sub_gain, 0.28 * 0.72, "sub_gain");
    assert_close(s.reflection_gain, 0.31 * 0.72, "reflection_gain");
    assert_close(s.crossfeed, 0.22 + 0.14 * 0.72, "crossfeed");
}

#[test]
fn clamping_is_applied() {
    let s = CabinSettings::from_preset(Preset::Premium, 5.0, -1.0, 2.0);
    assert_close(s.amount, 1.0, "amount clamp");
    assert_close(s.rear_level, 0.0, "rear clamp");
    assert_close(s.position, 1.0, "position clamp");
}
