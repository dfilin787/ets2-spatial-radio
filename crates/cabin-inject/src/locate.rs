//! Locate the game executable and running process.
//!
//! Parity with `locate_ets2_executable()` / `find_running_ets2_pid()` in the
//! original `windows_main.c`, extended to also discover ATS and to parse
//! `libraryfolders.vdf` for non-default Steam libraries.

use crate::error::InjectError;
use std::path::PathBuf;
/// Supported game executable names.
pub const GAME_EXES: &[&str] = &["eurotrucks2.exe", "amtrucks.exe"];

/// Return the running process id for `exe_name` (case-insensitive), if any.
#[cfg(windows)]
pub fn find_running_pid(exe_name: &str) -> Option<u32> {
    imp::find_running_pid(exe_name)
}

#[cfg(not(windows))]
pub fn find_running_pid(_exe_name: &str) -> Option<u32> {
    None
}

/// Search common locations + Steam libraries + registry for `exe_name`.
#[cfg(windows)]
pub fn locate_game_exe(exe_name: &str) -> Option<PathBuf> {
    imp::locate_game_exe(exe_name)
}

#[cfg(not(windows))]
pub fn locate_game_exe(_exe_name: &str) -> Option<PathBuf> {
    None
}

/// Path to the SCS plugins dir (`bin/win_x64/plugins`) for a given exe.
pub fn plugins_dir_for(game_exe: &std::path::Path) -> Option<PathBuf> {
    let dir = game_exe.parent()?.join("plugins");
    Some(dir)
}

pub type LocateResult = Result<PathBuf, InjectError>;

#[cfg(windows)]
mod imp {
    use super::GAME_EXES;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};

    fn wide_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    pub fn find_running_pid(exe_name: &str) -> Option<u32> {
        let want = exe_name.to_ascii_lowercase();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut found = None;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let name = wide_to_string(&entry.szExeFile);
                    if name.to_ascii_lowercase() == want {
                        found = Some(entry.th32ProcessID);
                        break;
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            found
        }
    }

    /// Read `libraryfolders.vdf` and yield `common/<game>` candidates.
    fn steam_library_roots() -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();

        // Candidate Steam install roots.
        let mut steam_roots: Vec<PathBuf> = Vec::new();
        for p in [
            r"C:\Program Files (x86)\Steam",
            r"C:\Program Files\Steam",
        ] {
            let pb = PathBuf::from(p);
            if pb.join("steam.exe").exists() || pb.join("steamapps").exists() {
                steam_roots.push(pb);
            }
        }
        if let Some(from_reg) = steam_root_from_registry() {
            if !steam_roots.contains(&from_reg) {
                steam_roots.push(from_reg);
            }
        }

        for root in &steam_roots {
            roots.push(root.clone());
            let vdf = root.join("steamapps").join("libraryfolders.vdf");
            if let Ok(text) = std::fs::read_to_string(&vdf) {
                for line in text.lines() {
                    // Match `"path"		"D:\\Steam"`
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("\"path\"") {
                        if let Some(first) = rest.find('"') {
                            if let Some(last) = rest[first + 1..].find('"') {
                                let path = &rest[first + 1..first + 1 + last];
                                let unescaped = path.replace("\\\\", "\\");
                                roots.push(PathBuf::from(unescaped));
                            }
                        }
                    }
                }
            }
        }
        roots
    }

    fn steam_root_from_registry() -> Option<PathBuf> {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegQueryValueExW, RegOpenKeyExW, HKEY_CURRENT_USER, KEY_READ, HKEY,
        };
        let subkey: Vec<u16> = "Software\\Valve\\Steam\0".encode_utf16().collect();
        let value: Vec<u16> = "SteamPath\0".encode_utf16().collect();
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            let rc = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key);
            if rc != 0 {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = (buf.len() * 2) as u32;
            let mut ty = 0u32;
            let rc = RegQueryValueExW(
                key,
                value.as_ptr(),
                std::ptr::null(),
                &mut ty,
                buf.as_mut_ptr() as *mut u8,
                &mut len,
            );
            RegCloseKey(key);
            if rc != 0 {
                return None;
            }
            let chars = len as usize / 2;
            let os = OsString::from_wide(&buf[..chars]);
            // SteamPath may use forward slashes; normalise.
            let s = os.to_string_lossy().replace('/', "\\");
            Some(PathBuf::from(s))
        }
    }

    fn candidate(exe_name: &str, root: &Path) -> Option<PathBuf> {
        let game = match exe_name.to_ascii_lowercase().as_str() {
            "amtrucks.exe" => "American Truck Simulator",
            _ => "Euro Truck Simulator 2",
        };
        let p = root
            .join("steamapps")
            .join("common")
            .join(game)
            .join("bin")
            .join("win_x64")
            .join(exe_name);
        if p.exists() {
            Some(p)
        } else {
            None
        }
    }

    pub fn locate_game_exe(exe_name: &str) -> Option<PathBuf> {
        for root in steam_library_roots() {
            if let Some(p) = candidate(exe_name, &root) {
                return Some(p);
            }
        }
        // Last resort: is it running? derive from process path is not trivial
        // without QueryFullProcessImageName; leave to the GUI file picker.
        let _ = GAME_EXES;
        None
    }
}
