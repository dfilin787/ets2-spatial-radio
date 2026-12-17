//! Minimal FMOD Studio + FMOD core FFI needed to attach the cabin DSP.
//! Mirrors the typedefs and enums in `LiveCabinDSP.c`.

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_uint, c_void};

pub type FMOD_RESULT = c_int;
pub const FMOD_OK: FMOD_RESULT = 0;

pub enum FMOD_STUDIO_SYSTEM {}
pub enum FMOD_STUDIO_BUS {}
pub enum FMOD_SYSTEM {}
pub enum FMOD_CHANNELGROUP {}
pub enum FMOD_DSP {}

pub const FMOD_DSP_TYPE_COMPRESSOR: c_int = 16;
pub const FMOD_DSP_TYPE_THREE_EQ: c_int = 25;
pub const FMOD_CHANNELCONTROL_DSP_TAIL: c_int = -3;

// Three-EQ parameter indices.
pub const EQ_LOWGAIN: c_int = 0;
pub const EQ_MIDGAIN: c_int = 1;
pub const EQ_HIGHGAIN: c_int = 2;
pub const EQ_LOWCROSSOVER: c_int = 3;
pub const EQ_HIGHCROSSOVER: c_int = 4;
pub const EQ_CROSSOVERSLOPE: c_int = 5;

// Compressor parameter indices.
pub const COMPRESSOR_THRESHOLD: c_int = 0;
pub const COMPRESSOR_RATIO: c_int = 1;
pub const COMPRESSOR_ATTACK: c_int = 2;
pub const COMPRESSOR_RELEASE: c_int = 3;
pub const COMPRESSOR_GAINMAKEUP: c_int = 4;
pub const COMPRESSOR_LINKED: c_int = 6;

pub type FMOD_DSP_READ_CALLBACK = unsafe extern "C" fn(
    dsp_state: *mut c_void,
    inbuffer: *mut f32,
    outbuffer: *mut f32,
    length: c_uint,
    inchannels: c_int,
    outchannels: *mut c_int,
) -> FMOD_RESULT;

/// FMOD_DSP_DESCRIPTION — must match the C struct layout exactly.
#[repr(C)]
pub struct FMOD_DSP_DESCRIPTION {
    pub pluginsdkversion: c_uint,
    pub name: [c_char; 32],
    pub version: c_uint,
    pub numinputbuffers: c_int,
    pub numoutputbuffers: c_int,
    pub create: *mut c_void,
    pub release: *mut c_void,
    pub reset: *mut c_void,
    pub read: Option<FMOD_DSP_READ_CALLBACK>,
    pub process: *mut c_void,
    pub setposition: *mut c_void,
    pub numparameters: c_int,
    pub paramdesc: *mut c_void,
    pub setparameterfloat: *mut c_void,
    pub setparameterint: *mut c_void,
    pub setparameterbool: *mut c_void,
    pub setparameterdata: *mut c_void,
    pub getparameterfloat: *mut c_void,
    pub getparameterint: *mut c_void,
    pub getparameterbool: *mut c_void,
    pub getparameterdata: *mut c_void,
    pub shouldiprocess: *mut c_void,
    pub userdata: *mut c_void,
    pub sys_register: *mut c_void,
    pub sys_deregister: *mut c_void,
    pub sys_mix: *mut c_void,
}

impl Default for FMOD_DSP_DESCRIPTION {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

// Function-pointer typedefs.
pub type StudioUpdateFn = unsafe extern "C" fn(*mut FMOD_STUDIO_SYSTEM) -> FMOD_RESULT;
pub type StudioGetBusFn =
    unsafe extern "C" fn(*mut FMOD_STUDIO_SYSTEM, *const c_char, *mut *mut FMOD_STUDIO_BUS) -> FMOD_RESULT;
pub type StudioGetCoreFn =
    unsafe extern "C" fn(*mut FMOD_STUDIO_SYSTEM, *mut *mut FMOD_SYSTEM) -> FMOD_RESULT;
pub type StudioFlushFn = unsafe extern "C" fn(*mut FMOD_STUDIO_SYSTEM) -> FMOD_RESULT;
pub type StudioGetParamFn = unsafe extern "C" fn(
    *mut FMOD_STUDIO_SYSTEM,
    *const c_char,
    *mut f32,
    *mut f32,
) -> FMOD_RESULT;
pub type BusLockFn = unsafe extern "C" fn(*mut FMOD_STUDIO_BUS) -> FMOD_RESULT;
pub type BusGetGroupFn =
    unsafe extern "C" fn(*mut FMOD_STUDIO_BUS, *mut *mut FMOD_CHANNELGROUP) -> FMOD_RESULT;
pub type CreateDSPByTypeFn =
    unsafe extern "C" fn(*mut FMOD_SYSTEM, c_int, *mut *mut FMOD_DSP) -> FMOD_RESULT;
pub type CreateDSPFn =
    unsafe extern "C" fn(*mut FMOD_SYSTEM, *const FMOD_DSP_DESCRIPTION, *mut *mut FMOD_DSP) -> FMOD_RESULT;
pub type AddDSPFn =
    unsafe extern "C" fn(*mut FMOD_CHANNELGROUP, c_int, *mut FMOD_DSP) -> FMOD_RESULT;
pub type SetFloatFn = unsafe extern "C" fn(*mut FMOD_DSP, c_int, f32) -> FMOD_RESULT;
pub type SetIntFn = unsafe extern "C" fn(*mut FMOD_DSP, c_int, c_int) -> FMOD_RESULT;
pub type ReleaseDSPFn = unsafe extern "C" fn(*mut FMOD_DSP) -> FMOD_RESULT;
pub type GetVersionFn =
    unsafe extern "C" fn(*mut FMOD_SYSTEM, *mut c_uint, *mut c_uint) -> FMOD_RESULT;

/// Resolved FMOD function table (all called through the game's own DLLs).
#[derive(Default, Clone, Copy)]
pub struct CabinApi {
    pub get_bus: Option<StudioGetBusFn>,
    pub get_core: Option<StudioGetCoreFn>,
    pub flush: Option<StudioFlushFn>,
    pub get_param: Option<StudioGetParamFn>,
    pub lock_bus: Option<BusLockFn>,
    pub get_group: Option<BusGetGroupFn>,
    pub create_dsp_by_type: Option<CreateDSPByTypeFn>,
    pub create_dsp: Option<CreateDSPFn>,
    pub add_dsp: Option<AddDSPFn>,
    pub set_float: Option<SetFloatFn>,
    pub set_int: Option<SetIntFn>,
    pub release_dsp: Option<ReleaseDSPFn>,
    pub get_version: Option<GetVersionFn>,
}
