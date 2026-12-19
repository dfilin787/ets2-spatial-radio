//! Cabin acoustic settings and presets.
//!
//! Exact mirror of `build_settings()` from `LiveCabinDSP.c`.

/// Named sound presets, mirrors `kPresets[]` from `windows_main.c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Premium,
    Warm,
    Stock,
    Spatial,
}

impl Preset {
    pub fn all() -> [Preset; 4] {
        [Preset::Premium, Preset::Warm, Preset::Stock, Preset::Spatial]
    }

    pub fn key(self) -> &'static str {
        match self {
            Preset::Premium => "premium",
            Preset::Warm => "warm",
            Preset::Stock => "stock",
            Preset::Spatial => "spatial",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Preset::Premium => "Premium",
            Preset::Warm => "Warm",
            Preset::Stock => "Stock Radio",
            Preset::Spatial => "Spatial",
        }
    }

    pub fn from_key(key: &str) -> Preset {
        match key {
            "warm" => Preset::Warm,
            "stock" => Preset::Stock,
            "spatial" => Preset::Spatial,
            _ => Preset::Premium,
        }
    }
}

/// All runtime-tweakable cabin DSP parameters.
/// Mirror of the `CabinSettings` struct from `LiveCabinDSP.c`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct CabinSettings {
    /// Master effect intensity.
    pub amount: f32,
    /// Rear speaker level.
    pub rear_level: f32,
    /// Driver seating position, -1..=1 (left/right).
    pub position: f32,
    // EQ (three-band)
    pub low_gain: f32,
    pub mid_gain: f32,
    pub high_gain: f32,
    pub low_crossover: f32,
    pub high_crossover: f32,
    // Speaker levels
    pub front_gain: f32,
    pub rear_gain: f32,
    pub sub_gain: f32,
    // Effects
    pub reflection_gain: f32,
    pub crossfeed: f32,
    // Compressor
    pub compressor_threshold: f32,
    pub compressor_ratio: f32,
}

impl CabinSettings {
    pub fn from_preset(preset: Preset, amount: f32, rear_level: f32, position: f32) -> CabinSettings {
        let amount = amount.clamp(0.0, 1.0);
        let rear_level = rear_level.clamp(0.0, 1.0);
        let position = position.clamp(-1.0, 1.0);

        let mut s = CabinSettings {
            amount,
            rear_level,
            position,
            low_gain: 1.6 * amount,
            mid_gain: -0.6 * amount,
            high_gain: -0.8 * amount,
            low_crossover: 220.0,
            high_crossover: 5000.0,
            front_gain: 0.56,
            rear_gain: (0.28 + 0.34 * amount) * rear_level,
            sub_gain: 0.24 * amount,
            reflection_gain: 0.22 * amount,
            crossfeed: 0.16 + 0.12 * amount,
            compressor_threshold: -10.0 - (5.0 * amount),
            compressor_ratio: 1.25 + (1.1 * amount),
        };

        match preset {
            Preset::Premium => {}
            Preset::Warm => {
                s.low_gain = 2.6 * amount;
                s.mid_gain = -0.4 * amount;
                s.high_gain = -1.8 * amount;
                s.front_gain = 0.52;
                s.rear_gain = (0.34 + 0.38 * amount) * rear_level;
                s.sub_gain = 0.32 * amount;
                s.reflection_gain = 0.25 * amount;
            }
            Preset::Stock => {
                s.low_gain = 2.8 * amount;
                s.mid_gain = -1.5 * amount;
                s.high_gain = -2.8 * amount;
                s.front_gain = 0.62;
                s.rear_gain = (0.18 + 0.24 * amount) * rear_level;
                s.sub_gain = 0.14 * amount;
                s.reflection_gain = 0.28 * amount;
                s.compressor_ratio = 1.5 + (1.4 * amount);
            }
            Preset::Spatial => {
                s.low_gain = 1.5 * amount;
                s.mid_gain = -0.8 * amount;
                s.high_gain = -0.6 * amount;
                s.front_gain = 0.50;
                s.rear_gain = (0.38 + 0.44 * amount) * rear_level;
                s.sub_gain = 0.28 * amount;
                s.reflection_gain = 0.31 * amount;
                s.crossfeed = 0.22 + 0.14 * amount;
            }
        }

        s
    }
}

impl Default for CabinSettings {
    fn default() -> Self {
        CabinSettings::from_preset(Preset::Premium, 0.72, 0.75, 0.12)
    }
}
