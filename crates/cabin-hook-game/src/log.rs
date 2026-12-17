//! Minimal thread-safe file logger for the injected DLL.
//!
//! Writes to `%LOCALAPPDATA%\Cabin Radio V2\live-dsp.log`, mirroring the
//! upstream location convention. Never panics; failures are silent.

#![cfg(windows)]

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_FILE: OnceLock<Mutex<Option<File>>> = OnceLock::new();

fn log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Temp"));
    let dir = base.join("Cabin Radio V2");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("live-dsp.log")
}

fn file_mutex() -> &'static Mutex<Option<File>> {
    LOG_FILE.get_or_init(|| {
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path())
            .ok();
        Mutex::new(f)
    })
}

pub fn log(msg: &str) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut guard) = file_mutex().lock() {
        if let Some(f) = guard.as_mut() {
            let _ = writeln!(f, "[{ts}] {msg}");
            let _ = f.flush();
        }
    }
}

/// A log line from a variadic-style call site.
#[macro_export]
macro_rules! cabin_log {
    ($($arg:tt)*) => {
        $crate::log::log(&format!($($arg)*))
    };
}

/// Load `name` from the first of the FMOD modules currently loaded in-process.
pub fn load_symbol(name: &str) -> *mut c_void {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    let modules = ["fmodstudio.dll\0", "fmodstudioL.dll\0", "fmod.dll\0", "fmodL.dll\0"];
    for m in modules {
        unsafe {
            let h = GetModuleHandleA(m.as_ptr());
            if !h.is_null() {
                let p = GetProcAddress(h, name.as_ptr());
                if let Some(p) = p {
                    return p as *mut c_void;
                }
            }
        }
    }
    log(&format!("Missing symbol {name} in FMOD DLLs"));
    std::ptr::null_mut()
}
