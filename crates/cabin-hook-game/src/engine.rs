//! FMOD attach + update engine. Mirrors `try_install()`, `update_spatial_state()`,
//! `configure_eq()`, `configure_compressor()` and `read_settings()` from
//! `LiveCabinDSP.c`, adapted to Rust and the shared bus.

#![cfg(windows)]

use cabin_dsp::CabinSettings;
use cabin_shared::BusReader;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::sync::Mutex;

use crate::cabin_log;
use crate::dsp;
use crate::fmod::*;
use crate::log::load_symbol;

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

/// Resolve a symbol and transmute it to function-pointer type `F`.
unsafe fn sym<F: Copy>(name: &str) -> Option<F> {
    let p = load_symbol(name);
    if p.is_null() {
        None
    } else {
        debug_assert_eq!(std::mem::size_of::<F>(), std::mem::size_of::<*mut c_void>());
        Some(std::mem::transmute_copy(&p))
    }
}

struct Engine {
    api: CabinApi,
    installed: bool,
    disabled: bool,
    radio_bus: *mut FMOD_STUDIO_BUS,
    radio_group: *mut FMOD_CHANNELGROUP,
    bus_locked: bool,
    eq: *mut FMOD_DSP,
    spatial: *mut FMOD_DSP,
    compressor: *mut FMOD_DSP,
    settings: CabinSettings,
    retry: u32,
    reader: Option<BusReader>,
    last_rot: f32,
    last_out: f32,
    last_wl: f32,
    last_wr: f32,
    turn_logged: bool,
}

unsafe impl Send for Engine {}

impl Engine {
    fn new() -> Engine {
        Engine {
            api: CabinApi::default(),
            installed: false,
            disabled: false,
            radio_bus: std::ptr::null_mut(),
            radio_group: std::ptr::null_mut(),
            bus_locked: false,
            eq: std::ptr::null_mut(),
            spatial: std::ptr::null_mut(),
            compressor: std::ptr::null_mut(),
            settings: CabinSettings::default(),
            retry: 0,
            reader: BusReader::open(),
            last_rot: 999.0,
            last_out: 999.0,
            last_wl: 999.0,
            last_wr: 999.0,
            turn_logged: false,
        }
    }

    fn resolve_symbols(&mut self) -> bool {
        unsafe {
            self.api = CabinApi {
                get_bus: sym("FMOD_Studio_System_GetBus"),
                get_core: sym("FMOD_Studio_System_GetCoreSystem"),
                flush: sym("FMOD_Studio_System_FlushCommands"),
                get_param: sym("FMOD_Studio_System_GetParameterByName"),
                lock_bus: sym("FMOD_Studio_Bus_LockChannelGroup"),
                get_group: sym("FMOD_Studio_Bus_GetChannelGroup"),
                create_dsp_by_type: sym("FMOD_System_CreateDSPByType"),
                create_dsp: sym("FMOD_System_CreateDSP"),
                add_dsp: sym("FMOD_ChannelGroup_AddDSP"),
                set_float: sym("FMOD_DSP_SetParameterFloat"),
                set_int: sym("FMOD_DSP_SetParameterInt"),
                release_dsp: sym("FMOD_DSP_Release"),
                get_version: sym("FMOD_System_GetVersion"),
            };
        }
        self.api.get_bus.is_some()
            && self.api.get_core.is_some()
            && self.api.flush.is_some()
            && self.api.lock_bus.is_some()
            && self.api.get_group.is_some()
            && self.api.create_dsp_by_type.is_some()
            && self.api.create_dsp.is_some()
            && self.api.add_dsp.is_some()
            && self.api.set_float.is_some()
            && self.api.set_int.is_some()
            && self.api.release_dsp.is_some()
    }

    fn read_settings(&mut self) -> CabinSettings {
        // Refresh the shared-bus reader lazily (launcher may start after us).
        if self.reader.is_none() {
            self.reader = BusReader::open();
        }
        if let Some(reader) = &self.reader {
            if let Some(cfg) = reader.read() {
                if cfg.enabled != 0 {
                    return cfg.settings;
                }
            }
        }
        CabinSettings::default()
    }

    unsafe fn create_effect_by_type(&self, core: *mut FMOD_SYSTEM, ty: c_int, name: &str) -> *mut FMOD_DSP {
        let mut dsp: *mut FMOD_DSP = std::ptr::null_mut();
        let Some(create) = self.api.create_dsp_by_type else {
            return std::ptr::null_mut();
        };
        let r = create(core, ty, &mut dsp);
        if r != FMOD_OK || dsp.is_null() {
            cabin_log!("Could not create {name} DSP (FMOD result {r})");
            return std::ptr::null_mut();
        }
        dsp
    }

    unsafe fn create_spatial(&self, core: *mut FMOD_SYSTEM) -> *mut FMOD_DSP {
        let Some(create) = self.api.create_dsp else {
            return std::ptr::null_mut();
        };
        let mut desc = FMOD_DSP_DESCRIPTION::default();
        desc.pluginsdkversion = 0x0001_0000;
        let name = b"ETS2 3D Cabin Spatializer\0";
        for (i, &b) in name.iter().enumerate() {
            desc.name[i] = b as c_char;
        }
        desc.version = 0x0001_0200;
        desc.numinputbuffers = 1;
        desc.numoutputbuffers = 1;
        desc.read = Some(dsp::cabin_read);

        let mut dsp: *mut FMOD_DSP = std::ptr::null_mut();
        let r = create(core, &desc, &mut dsp);
        if r != FMOD_OK || dsp.is_null() {
            cabin_log!("Could not create 3D Cabin Spatializer DSP (FMOD result {r})");
            return std::ptr::null_mut();
        }
        dsp
    }

    unsafe fn attach_effect(&self, group: *mut FMOD_CHANNELGROUP, effect: *mut FMOD_DSP, name: &str) -> bool {
        let Some(add) = self.api.add_dsp else {
            return false;
        };
        let r = add(group, FMOD_CHANNELCONTROL_DSP_TAIL, effect);
        if r != FMOD_OK {
            cabin_log!("Could not attach {name} DSP (FMOD result {r})");
            if let Some(release) = self.api.release_dsp {
                release(effect);
            }
            return false;
        }
        cabin_log!("Attached {name} DSP");
        true
    }

    unsafe fn configure_eq(&self, effect: *mut FMOD_DSP, s: CabinSettings) {
        if let (Some(sf), Some(si)) = (self.api.set_float, self.api.set_int) {
            sf(effect, EQ_LOWGAIN, s.low_gain);
            sf(effect, EQ_MIDGAIN, s.mid_gain);
            sf(effect, EQ_HIGHGAIN, s.high_gain);
            sf(effect, EQ_LOWCROSSOVER, s.low_crossover);
            sf(effect, EQ_HIGHCROSSOVER, s.high_crossover);
            si(effect, EQ_CROSSOVERSLOPE, 1);
        }
    }

    unsafe fn configure_compressor(&self, effect: *mut FMOD_DSP, s: CabinSettings) {
        if let (Some(sf), Some(si)) = (self.api.set_float, self.api.set_int) {
            sf(effect, COMPRESSOR_THRESHOLD, s.compressor_threshold);
            sf(effect, COMPRESSOR_RATIO, s.compressor_ratio);
            sf(effect, COMPRESSOR_ATTACK, 20.0);
            sf(effect, COMPRESSOR_RELEASE, 220.0);
            sf(effect, COMPRESSOR_GAINMAKEUP, 0.6);
            si(effect, COMPRESSOR_LINKED, 1);
        }
    }

    unsafe fn try_install(&mut self, studio: *mut FMOD_STUDIO_SYSTEM) -> bool {
        if !self.resolve_symbols() {
            self.disabled = true;
            cabin_log!("Required FMOD symbols are unavailable; live processing disabled safely.");
            return false;
        }
        let api = self.api;

        if self.radio_bus.is_null() {
            let mut bus: *mut FMOD_STUDIO_BUS = std::ptr::null_mut();
            let r = (api.get_bus.unwrap())(studio, b"bus:/radio\0".as_ptr() as *const c_char, &mut bus);
            if r != FMOD_OK || bus.is_null() {
                if self.retry == 30 {
                    cabin_log!("Waiting for bus:/radio (last FMOD result {r})...");
                }
                return false;
            }
            self.radio_bus = bus;
            cabin_log!("Found bus:/radio.");
        }

        if self.radio_group.is_null() {
            let mut group: *mut FMOD_CHANNELGROUP = std::ptr::null_mut();
            let mut r = (api.get_group.unwrap())(self.radio_bus, &mut group);
            if r != FMOD_OK || group.is_null() {
                if !self.bus_locked {
                    let lr = (api.lock_bus.unwrap())(self.radio_bus);
                    if lr == FMOD_OK || lr == 78 {
                        self.bus_locked = true;
                        if lr == FMOD_OK {
                            if let Some(flush) = api.flush {
                                flush(studio);
                            }
                        }
                    } else {
                        cabin_log!("Found radio bus but could not lock it (FMOD result {lr})");
                        return false;
                    }
                }
                r = (api.get_group.unwrap())(self.radio_bus, &mut group);
                if r != FMOD_OK || group.is_null() {
                    if self.retry == 30 {
                        cabin_log!("Radio bus channel group not ready yet (FMOD result {r})");
                    }
                    return false;
                }
            }
            self.radio_group = group;
        }

        let mut core: *mut FMOD_SYSTEM = std::ptr::null_mut();
        let r = (api.get_core.unwrap())(studio, &mut core);
        if r != FMOD_OK || core.is_null() {
            cabin_log!("Could not access FMOD core system (FMOD result {r})");
            return false;
        }
        if let Some(get_version) = api.get_version {
            let mut version: c_uint = 0;
            let mut build: c_uint = 0;
            if get_version(core, &mut version, &mut build) == FMOD_OK {
                cabin_log!("FMOD runtime version: 0x{version:08x} (build {build})");
            }
        }

        self.settings = self.read_settings();
        dsp::set_live(self.settings, 0.0, 0.0, 0.0, 0.0, 0);
        let mut attached = 0;

        let eq = self.create_effect_by_type(core, FMOD_DSP_TYPE_THREE_EQ, "three-band cabin EQ");
        if !eq.is_null() {
            self.configure_eq(eq, self.settings);
            if self.attach_effect(self.radio_group, eq, "three-band cabin EQ") {
                self.eq = eq;
                attached += 1;
            }
        }

        let spatial = self.create_spatial(core);
        if !spatial.is_null() && self.attach_effect(self.radio_group, spatial, "3D 4.1 multi-speaker cabin spatializer") {
            self.spatial = spatial;
            attached += 1;
        }

        let compressor = self.create_effect_by_type(core, FMOD_DSP_TYPE_COMPRESSOR, "speaker compressor");
        if !compressor.is_null() {
            self.configure_compressor(compressor, self.settings);
            if self.attach_effect(self.radio_group, compressor, "speaker compressor") {
                self.compressor = compressor;
                attached += 1;
            }
        }

        if attached > 0 {
            cabin_log!("Live 4.1 cabin processing active on bus:/radio ({attached} stages).");
            if let Some(get_param) = api.get_param {
                let mut v: f32 = 0.0;
                let mut f: f32 = 0.0;
                if get_param(studio, b"cabin_rot\0".as_ptr() as *const c_char, &mut v, &mut f) == FMOD_OK {
                    cabin_log!("Camera head-tracking active (cabin_rot={f:.2}).");
                    self.update_spatial_state(studio);
                }
            }
            return true;
        }
        cabin_log!("No effects could be attached; original audio remains unchanged.");
        false
    }

    unsafe fn read_param(&self, studio: *mut FMOD_STUDIO_SYSTEM, name: &str, fallback: f32) -> f32 {
        let Some(get_param) = self.api.get_param else {
            return fallback;
        };
        let mut cname: Vec<u8> = name.as_bytes().to_vec();
        cname.push(0);
        let mut value = fallback;
        let mut final_value = fallback;
        if get_param(studio, cname.as_ptr() as *const c_char, &mut value, &mut final_value) == FMOD_OK
            && final_value.is_finite()
        {
            final_value
        } else {
            fallback
        }
    }

    unsafe fn update_spatial_state(&mut self, studio: *mut FMOD_STUDIO_SYSTEM) {
        self.settings = self.read_settings();

        let raw_rot = self.read_param(studio, "cabin_rot", 0.0);
        let cabin_out = clamp(self.read_param(studio, "cabin_out", 0.0), 0.0, 1.0);
        let wnd_left = clamp(self.read_param(studio, "wnd_left", 0.0), 0.0, 1.0);
        let wnd_right = clamp(self.read_param(studio, "wnd_right", 0.0), 0.0, 1.0);
        let window_open = 0.5 * (wnd_left + wnd_right);

        // Accept radians [-pi,pi] or degrees [-180,180] defensively.
        let rot_rad = if raw_rot.abs() > 3.25 { raw_rot * 0.017453_292_5 } else { raw_rot };

        if (rot_rad - self.last_rot).abs() < 0.0015
            && (cabin_out - self.last_out).abs() < 0.005
            && (wnd_left - self.last_wl).abs() < 0.005
            && (wnd_right - self.last_wr).abs() < 0.005
        {
            return;
        }
        self.last_rot = rot_rad;
        self.last_out = cabin_out;
        self.last_wl = wnd_left;
        self.last_wr = wnd_right;

        dsp::set_live(self.settings, rot_rad, cabin_out, wnd_left, wnd_right, 0);

        // Dynamic EQ tilt when the window opens / driver leans out.
        if !self.eq.is_null() {
            if let Some(sf) = self.api.set_float {
                let open_air = clamp(cabin_out + 0.45 * window_open, 0.0, 1.0);
                let low_gain = self.settings.low_gain * (1.0 - 0.45 * open_air) - (2.2 * cabin_out);
                let mid_gain = self.settings.mid_gain - (1.5 * cabin_out);
                let high_gain = self.settings.high_gain - (3.2 * cabin_out);
                sf(self.eq, EQ_LOWGAIN, low_gain);
                sf(self.eq, EQ_MIDGAIN, mid_gain);
                sf(self.eq, EQ_HIGHGAIN, high_gain);
            }
        }

        if !self.turn_logged && rot_rad.abs() > 0.25 {
            self.turn_logged = true;
            cabin_log!("360-degree 4.1 multi-speaker head-tracking confirmed (cabin_rot={rot_rad:.2} rad).");
        }
    }

    /// Called after every FMOD Studio update.
    fn on_update(&mut self, studio: *mut FMOD_STUDIO_SYSTEM) {
        if studio.is_null() {
            return;
        }
        if self.installed {
            unsafe { self.update_spatial_state(studio) };
            return;
        }
        if self.disabled {
            return;
        }
        let tick = self.retry;
        self.retry = self.retry.wrapping_add(1);
        if tick < 3 {
            return;
        }
        let interval = if tick < 35 { 1 } else { 120 };
        if tick % interval != 0 {
            return;
        }
        let installed = unsafe { self.try_install(studio) };
        self.installed = installed;
    }
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Entry point called by the hook shim after the real FMOD update returns.
pub fn on_update(studio: *mut FMOD_STUDIO_SYSTEM) {
    if let Ok(mut guard) = ENGINE.lock() {
        let engine = guard.get_or_insert_with(Engine::new);
        engine.on_update(studio);
    }
}

/// Reset the engine (used by tests / a future detach path).
pub fn reset() {
    if let Ok(mut guard) = ENGINE.lock() {
        *guard = None;
    }
}
