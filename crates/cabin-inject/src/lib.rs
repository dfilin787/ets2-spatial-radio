//! DLL injection and ETS2 process discovery.
//!
//! Mirror of the injection paths from `windows_main.c`:
//!  * `find_running_process` — Toolhelp32 snapshot scan for `eurotrucks2.exe`
//!  * `inject_dll` — VirtualAllocEx + WriteProcessMemory + CreateRemoteThread
//!    on kernel32!LoadLibraryW (the W variant keeps Unicode paths intact)
//!  * `locate_game_exe` — Steam library folder discovery + registry fallback

#![allow(unsafe_op_in_unsafe_fn)]

pub mod error;
pub mod inject;
pub mod locate;

pub use error::InjectError;
pub use inject::{inject_dll, is_module_loaded};
pub use locate::{find_running_pid, locate_game_exe, GAME_EXES};
