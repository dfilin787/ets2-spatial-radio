//! Hook installation: IAT patch of `FMOD_Studio_System_Update`, the shim that
//! chains to the original then runs the cabin engine, and `DllMain`.
//!
//! Mirrors `cabin_win_c_update` / `cabin_hook_worker` / `DllMain` from
//! `LiveCabinDSP.c`.

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

use crate::cabin_log;
use crate::engine;
use crate::fmod::{FMOD_RESULT, FMOD_STUDIO_SYSTEM, FMOD_OK, StudioUpdateFn};
use crate::iat;

static HOOK_STARTED: AtomicI32 = AtomicI32::new(0);

// Original FMOD update entry points, stored as usize (0 = not yet resolved).
static ORIG_C: AtomicUsize = AtomicUsize::new(0);
static ORIG_CPP: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn call_orig(slot: &AtomicUsize, studio: *mut FMOD_STUDIO_SYSTEM) -> FMOD_RESULT {
    let ptr = slot.load(Ordering::Acquire);
    if ptr == 0 {
        return FMOD_OK;
    }
    let f: StudioUpdateFn = unsafe { std::mem::transmute::<usize, StudioUpdateFn>(ptr) };
    unsafe { f(studio) }
}

unsafe extern "C" fn cabin_win_c_update(studio: *mut FMOD_STUDIO_SYSTEM) -> FMOD_RESULT {
    let result = call_orig(&ORIG_C, studio);
    engine::on_update(studio);
    result
}

unsafe extern "C" fn cabin_win_cpp_update(studio: *mut FMOD_STUDIO_SYSTEM) -> FMOD_RESULT {
    let result = call_orig(&ORIG_CPP, studio);
    engine::on_update(studio);
    result
}

unsafe extern "system" fn hook_worker(_param: *mut c_void) -> u32 {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Threading::Sleep;

    for _attempt in 0..300 {
        let fmod_studio = {
            let a = GetModuleHandleA(c"fmodstudio.dll".as_ptr() as *const u8);
            if !a.is_null() {
                a
            } else {
                GetModuleHandleA(c"fmodstudioL.dll".as_ptr() as *const u8)
            }
        };
        if !fmod_studio.is_null() {
            // Resolve originals so the shim can chain to them.
            let cpp = GetProcAddress(
                fmod_studio,
                c"?update@System@Studio@FMOD@@QEAA?AW4FMOD_RESULT@@XZ".as_ptr() as *const u8,
            );
            let c = GetProcAddress(fmod_studio, c"FMOD_Studio_System_Update".as_ptr() as *const u8);
            if let Some(p) = cpp {
                ORIG_CPP.store(p as usize, Ordering::Release);
            }
            if let Some(p) = c {
                ORIG_C.store(p as usize, Ordering::Release);
            }

            let mut orig_c_slot = 0usize;
            let mut orig_cpp_slot = 0usize;
            let module = GetModuleHandleA(std::ptr::null());
            let patched = iat::patch_module_iat(
                module as *mut c_void,
                cabin_win_c_update as *const c_void,
                cabin_win_cpp_update as *const c_void,
                &mut orig_c_slot,
                &mut orig_cpp_slot,
            );
            if patched > 0 {
                // If IAT gave us a different original than GetProcAddress, prefer it.
                if orig_c_slot != 0 {
                    ORIG_C.store(orig_c_slot, Ordering::Release);
                }
                if orig_cpp_slot != 0 {
                    ORIG_CPP.store(orig_cpp_slot, Ordering::Release);
                }
                cabin_log!("Hooked FMOD Studio update via Windows PE IAT ({patched} slot(s)).");
                return 0;
            }
        }
        Sleep(100);
    }
    cabin_log!("Timed out waiting for fmodstudio.dll IAT in process.");
    0
}

/// Start the hook worker exactly once.
pub fn start_once(source: &str) {
    if HOOK_STARTED.swap(1, Ordering::SeqCst) != 0 {
        return;
    }
    cabin_log!(
        "Cabin Radio V2 live DSP loaded on Windows ({source}, pid {}).",
        std::process::id()
    );
    use windows_sys::Win32::System::Threading::CreateThread;
    unsafe {
        let mut tid = 0u32;
        let h = CreateThread(
            std::ptr::null(),
            0,
            Some(hook_worker),
            std::ptr::null_mut(),
            0,
            &mut tid,
        );
        if !h.is_null() {
            // Detach; the worker self-terminates.
            windows_sys::Win32::Foundation::CloseHandle(h);
        } else {
            cabin_log!("Failed to spawn hook worker thread.");
        }
    }
}

/// Runs when the DLL is mapped into the game process (injection or SCS plugin
/// load). The PE entry point is the CRT startup, which never calls our exported
/// `DllMain`, so a constructor is the reliable hook point.
#[ctor::ctor]
fn cabin_dll_load() {
    start_once("load");
}

// ---- Exported entry points ----

#[no_mangle]
pub extern "system" fn DllMain(instance: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        unsafe {
            windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls(instance as _);
        }
        start_once("DllMain");
    }
    1
}

/// SCS Telemetry SDK plugin entry point (allows auto-load from
/// `bin/win_x64/plugins/` without a launcher).
#[no_mangle]
pub extern "C" fn scs_telemetry_init(_version: i32, _params: *const c_void) -> i32 {
    start_once("SCS Plugin");
    0
}

#[no_mangle]
pub extern "C" fn scs_telemetry_shutdown() {
    cabin_log!("SCS plugin shutdown notification received.");
}
