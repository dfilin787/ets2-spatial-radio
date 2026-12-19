//! Shared-memory "cabin bus" between the launcher, the in-game hook and the
//! music-app hooks.
//!
//! A single fixed-size, `#[repr(C)]` region is mapped under a well-known name.
//! The launcher writes [`CabinConfig`] (preset/intensity/rear/position, derived
//! gains, ducking) and the in-game/music DLLs read it every mixer callback.
//! A generation counter lets readers cheaply detect changes.
//!
//! On non-Windows targets the API is present but returns `None` — the DSP core
//! and its tests build everywhere; only the transport is Windows-specific.

#![allow(unsafe_op_in_unsafe_fn)]

use cabin_dsp::CabinSettings;

/// Well-known mapping name (also used by the hook DLLs in later milestones).
pub const MAPPING_NAME: &str = "Local\\CabinRadioV2.Bus";
/// Magic + layout version so stale mappings are rejected.
pub const BUS_MAGIC: u32 = 0x4342_5232; // "CBR2"
pub const BUS_VERSION: u32 = 1;

/// Serialisable config block written by the launcher.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct CabinConfig {
    pub magic: u32,
    pub version: u32,
    pub generation: u32,
    pub _pad: u32,
    pub settings: CabinSettings,
    /// 0..1 ducking applied to the in-game radio while external music plays.
    pub duck: f32,
    /// Non-zero when the user has enabled cabin processing.
    pub enabled: u32,
}

impl CabinConfig {
    pub fn new(settings: CabinSettings) -> Self {
        CabinConfig {
            magic: BUS_MAGIC,
            version: BUS_VERSION,
            generation: 1,
            _pad: 0,
            settings,
            duck: 0.0,
            enabled: 1,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.magic == BUS_MAGIC && self.version == BUS_VERSION
    }
}

impl Default for CabinConfig {
    fn default() -> Self {
        CabinConfig::new(CabinSettings::default())
    }
}

// -- Platform implementations ------------------------------------------------

#[cfg(windows)]
mod win {
    use super::CabinConfig;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
        FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn is_bad_view(v: MEMORY_MAPPED_VIEW_ADDRESS) -> bool {
        // MapViewOfFile returns { Value: null } on failure.
        v.Value.is_null()
    }

    /// Owner side (launcher): create-or-open the shared mapping and return a
    /// writable view.
    pub struct BusWriter {
        handle: HANDLE,
        view: *mut u8,
    }

    // The mapping is process-shared; the pointer is stable for our lifetime.
    unsafe impl Send for BusWriter {}

    impl BusWriter {
        pub fn create() -> Option<Self> {
            let name = wide(super::MAPPING_NAME);
            let size = std::mem::size_of::<CabinConfig>();
            unsafe {
                let handle = CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    std::ptr::null(),
                    PAGE_READWRITE,
                    0,
                    size as u32,
                    name.as_ptr(),
                );
                if handle.is_null() {
                    return None;
                }
                let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size);
                if is_bad_view(view) {
                    CloseHandle(handle);
                    return None;
                }
                Some(BusWriter {
                    handle,
                    view: view.Value as *mut u8,
                })
            }
        }

        pub fn write(&mut self, cfg: &CabinConfig) {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    cfg as *const CabinConfig as *const u8,
                    self.view,
                    std::mem::size_of::<CabinConfig>(),
                );
            }
        }
    }

    impl Drop for BusWriter {
        fn drop(&mut self) {
            unsafe {
                let v = MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view as *mut _,
                };
                UnmapViewOfFile(v);
                CloseHandle(self.handle);
            }
        }
    }

    /// Reader side (hook DLL): open an existing mapping shared by the launcher.
    pub struct BusReader {
        _handle: HANDLE,
        view: *const u8,
    }

    unsafe impl Send for BusReader {}
    unsafe impl Sync for BusReader {}

    impl BusReader {
        pub fn open() -> Option<Self> {
            let name = wide(super::MAPPING_NAME);
            let size = std::mem::size_of::<CabinConfig>();
            unsafe {
                let handle = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
                if handle.is_null() {
                    return None;
                }
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, size);
                if is_bad_view(view) {
                    CloseHandle(handle);
                    return None;
                }
                Some(BusReader {
                    _handle: handle,
                    view: view.Value as *const u8,
                })
            }
        }

        pub fn read(&self) -> Option<CabinConfig> {
            let mut cfg = CabinConfig::default();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    self.view as *const u8,
                    &mut cfg as *mut CabinConfig as *mut u8,
                    std::mem::size_of::<CabinConfig>(),
                );
            }
            if cfg.is_valid() {
                Some(cfg)
            } else {
                None
            }
        }
    }
}

#[cfg(windows)]
pub use win::{BusReader, BusWriter};

/// Returns true when a mapping already existed (i.e. another owner is running).
#[cfg(windows)]
pub fn mapping_exists() -> bool {
    // A light probe: try to open a read view without creating one.
    BusReader::open().is_some()
}

#[cfg(not(windows))]
pub struct BusWriter;
#[cfg(not(windows))]
pub struct BusReader;

#[cfg(not(windows))]
impl BusWriter {
    pub fn create() -> Option<Self> {
        None
    }
    pub fn write(&mut self, _cfg: &CabinConfig) {}
}

#[cfg(not(windows))]
impl BusReader {
    pub fn open() -> Option<Self> {
        None
    }
    pub fn read(&self) -> Option<CabinConfig> {
        None
    }
}

#[cfg(not(windows))]
pub fn mapping_exists() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_size_is_fixed() {
        // Layout stability: config must be a flat POD block.
        assert_eq!(std::mem::size_of::<CabinConfig>() % 4, 0);
        let c = CabinConfig::default();
        assert!(c.is_valid());
    }

    #[test]
    fn invalid_magic_rejected() {
        let mut c = CabinConfig::default();
        c.magic = 0;
        assert!(!c.is_valid());
    }
}
