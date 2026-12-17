//! Music player discovery + launch-with-injection.

use crate::error::InjectError;
use std::path::PathBuf;

/// Supported players: display name + all possible exe names.
pub struct PlayerDef {
    pub label: &'static str,
    pub exe_names: &'static [&'static str],
}

pub const PLAYERS: &[PlayerDef] = &[
    PlayerDef { label: "foobar2000", exe_names: &["foobar2000.exe"] },
    PlayerDef { label: "Spotify", exe_names: &["spotify.exe"] },
    PlayerDef {
        label: "Yandex Music",
        exe_names: &["yandexmusic.exe", "\u{42f}\u{43d}\u{434}\u{435}\u{43a}\u{441} \u{41c}\u{443}\u{437}\u{44b}\u{43a}\u{430}.exe"],
    },
];

pub fn def_by_index(i: usize) -> &'static PlayerDef {
    &PLAYERS[i.min(PLAYERS.len() - 1)]
}

pub fn display_name(exe: &str) -> &'static str {
    for p in PLAYERS {
        for e in p.exe_names {
            if exe.eq_ignore_ascii_case(e) {
                return p.label;
            }
        }
    }
    "player"
}

/// Locate a player executable: running process image first, then known paths
/// **specific to that player** (candidates are selected by exe name!).
#[cfg(windows)]
pub fn find_player_path(exe_name: &str) -> Option<PathBuf> {
    // 1. Running process → full image path.
    if let Some(pid) = crate::find_running_pid(exe_name) {
        if let Some(p) = process_image_path(pid) {
            return Some(p);
        }
    }
    // 2. Known install locations, per-player.
    let mut candidates: Vec<PathBuf> = Vec::new();
    match exe_name.to_ascii_lowercase().as_str() {
        "spotify.exe" => {
            if let Some(appdata) = std::env::var_os("APPDATA") {
                candidates.push(PathBuf::from(&appdata).join("Spotify").join("Spotify.exe"));
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                candidates.push(PathBuf::from(&local).join("Spotify").join("Spotify.exe"));
            }
        }
        "yandexmusic.exe" | "\u{44f}\u{43d}\u{434}\u{435}\u{43a}\u{441} \u{43c}\u{443}\u{437}\u{44b}\u{43a}\u{430}.exe" => {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let local = PathBuf::from(&local);
                for dir in ["YandexMusic", "Yandex Music", "Yandex\\YandexMusic"] {
                    for exe in ["YandexMusic.exe", "\u{42f}\u{43d}\u{434}\u{435}\u{43a}\u{441} \u{41c}\u{443}\u{437}\u{44b}\u{43a}\u{430}.exe"] {
                        candidates.push(local.join("Programs").join(dir).join(exe));
                        candidates.push(local.join("Yandex").join(dir).join(exe));
                    }
                }
            }
            if let Some(pf) = std::env::var_os("ProgramFiles") {
                let pf = PathBuf::from(&pf);
                candidates.push(pf.join("Yandex Music").join("YandexMusic.exe"));
                candidates.push(pf.join("YandexMusic").join("YandexMusic.exe"));
            }
        }
        // foobar2000 and any future additions.
        _ => {
            if let Some(pf) = std::env::var_os("ProgramFiles") {
                candidates.push(PathBuf::from(&pf).join("foobar2000").join("foobar2000.exe"));
            }
            if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
                candidates.push(PathBuf::from(&pf86).join("foobar2000").join("foobar2000.exe"));
            }
            // Scoop/chocolatey-style portable installs.
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                candidates.push(PathBuf::from(&local).join("foobar2000").join("foobar2000.exe"));
            }
        }
    }
    candidates.into_iter().find(|p| p.exists())
}

/// Full image path of a running process (QueryFullProcessImageNameW).
#[cfg(windows)]
pub fn process_image_path(pid: u32) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    unsafe {
        let proc: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(proc);
        if ok == 0 {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
    }
}

#[cfg(not(windows))]
pub fn find_player_path(_exe: &str) -> Option<PathBuf> {
    None
}

/// Kill a running player by exe name (all instances). Returns count killed.
#[cfg(windows)]
pub fn kill_player(exe_name: &str) -> u32 {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let wants: Vec<String> = PLAYERS
        .iter()
        .find(|p| p.exe_names.iter().any(|e| e.eq_ignore_ascii_case(exe_name)))
        .map(|p| p.exe_names.iter().map(|e| e.to_ascii_lowercase()).collect())
        .unwrap_or_else(|| vec![exe_name.to_ascii_lowercase()]);
    let mut pids = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let lower = name.to_ascii_lowercase();
                if wants.iter().any(|w| lower == *w) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);

        let mut killed = 0;
        for pid in pids {
            let proc = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !proc.is_null() {
                if TerminateProcess(proc, 0) != 0 {
                    killed += 1;
                }
                CloseHandle(proc);
            }
        }
        killed
    }
}

#[cfg(not(windows))]
pub fn kill_player(_exe: &str) -> u32 {
    0
}

/// Launch `exe` suspended, inject `dll`, then resume. The reliable way to make
/// the player start *with* our DSP already inside.
#[cfg(windows)]
pub fn launch_with_injection(
    exe_path: &std::path::Path,
    dll_path: &std::path::Path,
) -> Result<u32, InjectError> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, ResumeThread, CREATE_SUSPENDED, PROCESS_INFORMATION, STARTUPINFOW,
    };

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let mut cmd: Vec<u16> = wide(exe_path.as_os_str());
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();

        let ok = CreateProcessW(
            std::ptr::null(),
            cmd.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_SUSPENDED,
            std::ptr::null(),
            std::ptr::null(),
            &si,
            &mut pi,
        );
        if ok == 0 {
            return Err(InjectError::Win32("CreateProcessW", GetLastError_safe()));
        }

        let pid = pi.dwProcessId;
        let dll_str = dll_path.to_string_lossy().to_string();
        let inject_result = crate::inject::inject_dll(pid, &dll_str);

        // Always resume, even if injection failed — don't leave a zombie.
        ResumeThread(pi.hThread);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);

        inject_result.map(|_| pid)
    }
}

#[cfg(windows)]
fn GetLastError_safe() -> u32 {
    unsafe { windows_sys::Win32::Foundation::GetLastError() }
}

#[cfg(not(windows))]
pub fn launch_with_injection(
    _exe: &std::path::Path,
    _dll: &std::path::Path,
) -> Result<u32, InjectError> {
    Err(InjectError::NotFound("Windows-only".into()))
}

/// Launch a player normally (no injection).
#[cfg(windows)]
pub fn launch_plain(exe_path: &std::path::Path) -> Result<u32, InjectError> {
    std::process::Command::new(exe_path)
        .spawn()
        .map(|c| c.id())
        .map_err(|_| InjectError::Win32("SpawnProcess", 2))
}

#[cfg(not(windows))]
pub fn launch_plain(_exe: &std::path::Path) -> Result<u32, InjectError> {
    Err(InjectError::NotFound("Windows-only".into()))
}
