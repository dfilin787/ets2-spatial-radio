//! Minimal COM plumbing for the WASAPI wrapper chain.

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

// GUIDs (manually declared to avoid extra deps).
pub const IID_IUNKNOWN: Guid = Guid(0x00000000, 0x0000, 0x0000, [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46]);
pub const CLSID_MMDEVICEENUMERATOR: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
pub const IID_IMMDEVICEENUMERATOR: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x16, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x00]);
pub const IID_IMMDEVICE: Guid = Guid(0xD666063F, 0x1587, 0x4E43, [0x81, 0xF0, 0xB9, 0x15, 0x17, 0x8A, 0xD3, 0xC3]);
pub const IID_IAUDIOCLIENT: Guid = Guid(0x1CB9AD4C, 0xDBFA, 0x4c32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
pub const IID_IAUDIORENDERCLIENT: Guid = Guid(0xF294ACFC, 0x3146, 0x4483, [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2]);

#[derive(Clone, Copy, PartialEq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

impl Guid {
    pub fn as_ptr(self) -> *const c_void {
        unsafe { std::mem::transmute::<&Guid, *const c_void>(&self) }
    }
}

/// HRESULT.
pub type Hr = i32;
pub const S_OK: Hr = 0;
pub const E_NOINTERFACE: Hr = -2147467262; // 0x80004002

/// Read a COM vtable function pointer at `index`.
pub unsafe fn vtable_fn(obj: *mut c_void, index: usize) -> usize {
    let vtable = *(obj as *mut *mut usize);
    *vtable.add(index)
}

/// Atomically swap a vtable slot; returns the original.
pub unsafe fn patch_vtable_slot(obj: *mut c_void, index: usize, new_fn: usize) -> usize {
    let vtable = *(obj as *mut *mut usize) as *mut usize;
    let slot = vtable.add(index);
    let mut old = 0u32;
    let page_addr = (slot as usize & !0xFFF) as *const c_void;
    // Page is already RW most of the time; VirtualProtect to be safe.
    windows_sys::Win32::System::Memory::VirtualProtect(
        page_addr,
        4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    );
    let orig = slot.read();
    slot.write(new_fn);
    windows_sys::Win32::System::Memory::VirtualProtect(page_addr, 4096, old, &mut old);
    orig
}

/// Global registry of original GetBuffer functions keyed by object pointer.
static PATCHED: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());

pub fn remember_original(obj: usize, orig_get_buffer: usize) {
    if let Ok(mut v) = PATCHED.lock() {
        if !v.iter().any(|(o, _)| *o == obj) {
            v.push((obj, orig_get_buffer));
        }
    }
}

pub fn original_get_buffer(obj: usize) -> Option<usize> {
    PATCHED
        .lock()
        .ok()?
        .iter()
        .find(|(o, _)| *o == obj)
        .map(|(_, f)| *f)
}

pub fn forget_object(obj: usize) {
    if let Ok(mut v) = PATCHED.lock() {
        v.retain(|(o, _)| *o != obj);
    }
}

/// Counts of live patched clients (for logging).
pub static LIVE_CLIENTS: AtomicUsize = AtomicUsize::new(0);

/// Free a WASAPI-allocated WAVEFORMATEX.
pub unsafe fn CoTaskMemFree(p: *mut c_void) {
    let ole32 = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(
        c"ole32.dll".as_ptr() as *const u8,
    );
    if !ole32.is_null() {
        if let Some(f) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
            ole32,
            c"CoTaskMemFree".as_ptr() as *const u8,
        ) {
            let free: unsafe extern "system" fn(*mut c_void) = std::mem::transmute(f);
            free(p);
        }
    }
}

impl Guid {
    /// Build a windows-sys GUID from our layout.
    pub fn to_sys(self) -> windows_sys::core::GUID {
        windows_sys::core::GUID {
            data1: self.0,
            data2: self.1,
            data3: self.2,
            data4: self.3,
        }
    }
}

/// Pre-built raw GUIDs for hot paths.
pub fn iid_immdeviceenumerator_raw() -> windows_sys::core::GUID {
    IID_IMMDEVICEENUMERATOR.to_sys()
}
