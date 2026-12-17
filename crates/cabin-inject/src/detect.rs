//! Automatic detection of music player processes (foobar2000, Spotify, Yandex Music).

#[cfg(windows)]
pub const PLAYERS: &[(&str, &str)] = &[
    ("foobar2000.exe", "foobar2000"),
    ("spotify.exe", "Spotify"),
    ("YandexMusic.exe", "Yandex Music"),
];

/// Find running player processes: returns (pid, label) pairs.
#[cfg(windows)]
pub fn find_players() -> Vec<(u32, &'static str)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return found;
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
                for (exe, label) in PLAYERS {
                    if lower == *exe {
                        found.push((entry.th32ProcessID, *label));
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    found
}

#[cfg(not(windows))]
pub fn find_players() -> Vec<(u32, &'static str)> {
    Vec::new()
}
