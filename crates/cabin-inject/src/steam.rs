//! Launch the game through Steam, and SCS plugin (auto-load) management.

use crate::error::InjectError;
use std::path::PathBuf;

/// Steam app ids.
pub const APPID_ETS2: &str = "227300";
pub const APPID_ATS: &str = "270880";

/// Map a game exe name to its Steam app id.
pub fn appid_for(exe_name: &str) -> &'static str {
    if exe_name.eq_ignore_ascii_case("amtrucks.exe") {
        APPID_ATS
    } else {
        APPID_ETS2
    }
}

/// Find the Steam executable (registry `SteamExe`, or default folders).
#[cfg(windows)]
pub fn find_steam_exe() -> Option<PathBuf> {
    imp::find_steam_exe()
}

#[cfg(not(windows))]
pub fn find_steam_exe() -> Option<PathBuf> {
    None
}

/// Ask Steam to launch the game (fires `steam.exe -applaunch <id>`).
#[cfg(windows)]
pub fn launch_via_steam(exe_name: &str) -> Result<(), InjectError> {
    imp::launch_via_steam(exe_name)
}

#[cfg(not(windows))]
pub fn launch_via_steam(_exe_name: &str) -> Result<(), InjectError> {
    Err(InjectError::NotFound("Steam launch is Windows-only".into()))
}

/// Copy `dll_src` into `<game>/bin/win_x64/plugins/` as the auto-load plugin.
pub fn install_plugin(game_exe: &std::path::Path, dll_src: &std::path::Path) -> std::io::Result<PathBuf> {
    let dir = game_exe
        .parent()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "game parent"))?
        .join("plugins");
    std::fs::create_dir_all(&dir)?;
    let dst = dir.join("CabinRadioDSP.dll");
    std::fs::copy(dll_src, &dst)?;
    Ok(dst)
}

/// Remove the auto-load plugin, restoring nothing else.
pub fn remove_plugin(game_exe: &std::path::Path) -> std::io::Result<bool> {
    let dir = game_exe
        .parent()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "game parent"))?
        .join("plugins");
    let dst = dir.join("CabinRadioDSP.dll");
    if dst.exists() {
        std::fs::remove_file(dst)?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// True if the auto-load plugin is present.
pub fn plugin_installed(game_exe: &std::path::Path) -> bool {
    game_exe
        .parent()
        .map(|p| p.join("plugins").join("CabinRadioDSP.dll").exists())
        .unwrap_or(false)
}

#[cfg(windows)]
mod imp {
    use super::{appid_for, find_steam_exe as _find};
    use crate::error::InjectError;
    use std::path::PathBuf;
    use std::process::Command;

    fn steam_root() -> Option<PathBuf> {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
        };
        // Also check common fallback paths directly so registry is never a single point of failure.
        for common in [
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files\Steam\steam.exe",
            r"D:\Steam\steam.exe",
        ] {
            let p = PathBuf::from(common);
            if p.exists() {
                return Some(p);
            }
        }

        let read = |value: &str| -> Option<String> {
            let subkey: Vec<u16> = "Software\\Valve\\Steam\0".encode_utf16().collect();
            let v: Vec<u16> = format!("{value}\0").encode_utf16().collect();
            unsafe {
                let mut key = std::ptr::null_mut();
                if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key) != 0 {
                    return None;
                }
                let mut buf = [0u16; 1024];
                let mut len = (buf.len() * 2) as u32;
                let mut ty = 0u32;
                let rc = RegQueryValueExW(
                    key,
                    v.as_ptr(),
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
                Some(OsString::from_wide(&buf[..chars]).to_string_lossy().replace('/', "\\"))
            }
        };
        if let Some(exe) = read("SteamExe") {
            let pb = PathBuf::from(&exe);
            if pb.exists() {
                return Some(pb);
            }
        }
        if let Some(root) = read("SteamPath") {
            let exe = PathBuf::from(root).join("steam.exe");
            if exe.exists() {
                return Some(exe);
            }
        }
        None
    }

    pub fn find_steam_exe() -> Option<PathBuf> {
        steam_root()
    }

    pub fn launch_via_steam(exe_name: &str) -> Result<(), InjectError> {
        let steam = _find().ok_or_else(|| InjectError::NotFound("Steam executable".into()))?;
        let appid = appid_for(exe_name);
        Command::new(&steam)
            .arg("-applaunch")
            .arg(appid)
            .spawn()
            .map_err(|_| InjectError::NotFound("failed to start steam.exe".into()))?;
        Ok(())
    }
}
