//! DSP instance pool: one CabinDSPState per audio stream, plus settings from
//! the shared bus.

#![cfg(windows)]

use cabin_dsp::state::CabinDSPState;
use cabin_dsp::CabinSettings;
use cabin_shared::BusReader;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

static STATE: OnceLock<Mutex<CabinDSPState>> = OnceLock::new();
static READER: OnceLock<Mutex<Option<BusReader>>> = OnceLock::new();
static LAST_GENERATION: AtomicU64 = AtomicU64::new(0);
static BUS_LOGGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SAMPLE_RATE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(48000);
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn state() -> &'static Mutex<CabinDSPState> {
    STATE.get_or_init(|| Mutex::new(CabinDSPState::new()))
}

fn reader() -> &'static Mutex<Option<BusReader>> {
    READER.get_or_init(|| Mutex::new(BusReader::open()))
}

/// Report the player's render rate (called from the Initialize hook).
pub fn set_sample_rate(rate: usize) {
    SAMPLE_RATE.store(rate, std::sync::atomic::Ordering::Relaxed);
    // Retune DSP + targets: try_lock — the audio thread owns state() during
    // render; blocking here froze the player.
    if let Ok(mut st) = state().try_lock() {
        st.set_sample_rate(rate);
        let s = CabinSettings::default();
        let t = cabin_dsp::spatial::compute_spatial_targets_fs(&s, 0.0, 0.0, 0.0, 0.0, rate);
        st.set_target(t);
    }
}

pub fn sample_rate() -> usize {
    SAMPLE_RATE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Latest settings from the launcher's shared bus (or defaults).
pub fn current_settings() -> CabinSettings {
    let mut guard = match reader().lock() {
        Ok(g) => g,
        Err(_) => return CabinSettings::default(),
    };
    if guard.is_none() {
        *guard = BusReader::open();
        if !BUS_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            crate::wlog!(
                "shared bus open: {}",
                guard.is_some()
            );
        }
    }
    if let Some(r) = guard.as_ref() {
        if let Some(cfg) = r.read() {
            if cfg.generation as u64 != LAST_GENERATION.load(Ordering::Relaxed) {
                LAST_GENERATION.store(cfg.generation as u64, Ordering::Relaxed);

                // Skip no-op retunes: a slider drag fires dozens of
                // generations with identical payloads; retuning per drag
                // event clicks. Compare a compact fingerprint.
                let fp = fingerprint(&cfg.settings);
                let changed = {
                    let mut last = match LAST_APPLIED.lock() {
                        Ok(l) => l,
                        Err(_) => return cfg.settings,
                    };
                    let differs = !matches!(&*last, Some((g, f)) if *g == fp.0 && *f == fp.1);
                    if differs {
                        *last = Some(fp);
                    }
                    differs
                };

                if changed {
                    let rate = SAMPLE_RATE.load(std::sync::atomic::Ordering::Relaxed);
                    let targets = cabin_dsp::spatial::compute_spatial_targets_fs(
                        &cfg.settings, 0.0, 0.0, 0.0, 0.0, rate,
                    );
                    // try_lock only: if the audio thread holds state(), SKIP
                    // the update — the next poll will retry. Blocking here
                    // deadlocks the render thread.
                    if let Ok(mut st) = state().try_lock() {
                        st.set_sample_rate(rate);
                        st.set_crossfeed(cfg.settings.crossfeed);
                        st.set_target(targets);
                    }
                }
            }
            return cfg.settings;
        }
    }
    CabinSettings::default()
}

/// Compact settings fingerprint for the poller's no-op filter.
fn fingerprint(s: &CabinSettings) -> (u32, [u8; 64]) {
    let mut buf = [0u8; 64];
    let vals = [
        s.amount, s.rear_level, s.position, s.low_gain, s.mid_gain,
        s.high_gain, s.front_gain, s.rear_gain, s.sub_gain,
        s.reflection_gain, s.crossfeed, s.compressor_threshold,
        s.compressor_ratio,
    ];
    for (i, v) in vals.iter().take(16).enumerate() {
        buf[i * 4..i * 4 + 4].copy_from_slice(&v.to_bits().to_le_bytes());
    }
    (vals.iter().fold(0u32, |a, v| a.wrapping_add(v.to_bits())), buf)
}

/// Feed one interleaved stereo block through the DSP.
pub fn process_stereo(data: &mut [f32]) {
    process(data);
}

/// Multichannel: process first stereo pair, pass the rest through untouched.
pub fn process_multichannel(data: &mut [f32], channels: usize) {
    if channels < 2 {
        return;
    }
    let frames = data.len() / channels;
    for s in data.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
        }
    }
    if let Ok(mut st) = state().lock() {
        let mut tmp = [0.0f32; 2];
        for i in 0..frames {
            let base = i * channels;
            tmp[0] = data[base];
            tmp[1] = data[base + 1];
            st.process_interleaved(&mut tmp, 1, 2);
            data[base] = tmp[0];
            data[base + 1] = tmp[1];
        }
    }
}

/// Feed one interleaved stereo block through the DSP.
///
/// DEADLOCK RULE (audio thread): NEVER call current_settings() here — it can
/// take state().lock() (generation change), and process_stereo() takes it
/// again below. One lock acquisition per call site, in a fixed order:
/// settings first (without touching state), then state.
///
/// INPUT SANITIZATION: the recursive one-pole filters have infinite impulse
/// response — a single NaN/Inf sample poisons rear_lp/spk_lp/sub_lp states
/// forever, and every later block outputs noise (the crackle). Zero any
/// non-finite input, and reset the whole filter state if it went NaN anyway.
pub fn process(data: &mut [f32]) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let mut bad = 0usize;
    for s in data.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
            bad += 1;
        }
    }
    if let Ok(mut st) = state().lock() {
        if bad > 0 {
            // Poisoned input can leave the recursive filters NaN even after
            // we zero this block — reset state to recover cleanly.
            st.reset();
            if POISON_LOG.swap(false, Ordering::Relaxed) {
                crate::wlog!("dsp: {} non-finite input samples; filter state reset", bad);
            }
            return; // skip this block; next one starts clean
        }
        st.process_stereo(data);
        // Post-check: if the state somehow went NaN, reset and zero output.
        if st.has_nan() {
            st.reset();
            for s in data.iter_mut() {
                *s = 0.0;
            }
            if POISON_LOG.swap(false, Ordering::Relaxed) {
                crate::wlog!("dsp: state went NaN — reset, block silenced");
            }
        }
    }
}

/// One-shot log latch so poisoned input isn't spammed per-block.
pub static POISON_LOG: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

/// Last applied settings (bit-compare) so the poller skips no-op retunes.
static LAST_APPLIED: Mutex<Option<(u32, [u8; 64])>> = Mutex::new(None);

pub fn disable() {
    ENABLED.store(false, Ordering::Relaxed);
}

pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Log file next to the game hook's log (%LOCALAPPDATA%\Cabin Radio V2).
pub fn log(msg: &str) {
    use std::fs::OpenOptions;
    use std::io::Write;
    let base = match std::env::var_os("LOCALAPPDATA") {
        Some(b) => std::path::PathBuf::from(b),
        None => return,
    };
    let dir = base.join("Cabin Radio V2");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("wasapi-hook.log"))
    {
        let _ = writeln!(f, "[{}] {}", std::process::id(), msg);
    }
}

#[macro_export]
macro_rules! wlog {
    ($($arg:tt)*) => { $crate::dsp_pool::log(&format!($($arg)*)) };
}
