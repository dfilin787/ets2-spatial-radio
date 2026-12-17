//! Classic remote-thread DLL injection (Windows only).

#[cfg(windows)]
mod imp {
    use crate::error::InjectError;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::{
        CreateRemoteThread, OpenProcess, WaitForSingleObject, INFINITE, PROCESS_CREATE_THREAD,
        PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_error() -> u32 {
        unsafe { GetLastError() }
    }

    /// True if `module_name` (e.g. "ETS2CabinDSP.dll") is already loaded in `pid`.
    pub fn is_module_loaded(pid: u32, module_name: &str) -> bool {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
            if snap == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut entry: MODULEENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
            let target = module_name.to_ascii_lowercase();
            let mut found = false;
            if Module32FirstW(snap, &mut entry) != 0 {
                loop {
                    let end = entry
                        .szModule
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szModule.len());
                    let name = String::from_utf16_lossy(&entry.szModule[..end]);
                    if name.to_ascii_lowercase() == target {
                        found = true;
                        break;
                    }
                    if Module32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
            found
        }
    }

    /// Inject `dll_path` into process `pid` via CreateRemoteThread+LoadLibraryW.
    pub fn inject(pid: u32, dll_path: &str) -> Result<(), InjectError> {
        // Skip if already present.
        if is_module_loaded(pid, "ETS2CabinDSP.dll") {
            return Ok(());
        }

        unsafe {
            let proc: *mut core::ffi::c_void = OpenProcess(
                PROCESS_CREATE_THREAD
                    | PROCESS_QUERY_INFORMATION
                    | PROCESS_VM_OPERATION
                    | PROCESS_VM_WRITE
                    | PROCESS_VM_READ,
                0,
                pid,
            );
            if proc.is_null() {
                return Err(InjectError::Win32("OpenProcess", last_error()));
            }

            let path_wide = wide(dll_path);
            let byte_len = path_wide.len() * std::mem::size_of::<u16>();

            let remote_mem = VirtualAllocEx(
                proc,
                std::ptr::null(),
                byte_len,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if remote_mem.is_null() {
                let e = last_error();
                CloseHandle(proc);
                return Err(InjectError::Win32("VirtualAllocEx", e));
            }

            let mut written = 0usize;
            let ok = WriteProcessMemory(
                proc,
                remote_mem,
                path_wide.as_ptr() as *const _,
                byte_len,
                &mut written,
            );
            if ok == 0 {
                let e = last_error();
                VirtualFreeEx(proc, remote_mem, 0, MEM_RELEASE);
                CloseHandle(proc);
                return Err(InjectError::Win32("WriteProcessMemory", e));
            }

            let kernel32 = GetModuleHandleA(c"kernel32.dll".as_ptr() as *const u8);
            if kernel32.is_null() {
                let e = last_error();
                VirtualFreeEx(proc, remote_mem, 0, MEM_RELEASE);
                CloseHandle(proc);
                return Err(InjectError::Win32("GetModuleHandleA(kernel32)", e));
            }
            let load_lib_raw = GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8);
            let Some(load_lib) = load_lib_raw else {
                VirtualFreeEx(proc, remote_mem, 0, MEM_RELEASE);
                CloseHandle(proc);
                return Err(InjectError::Win32(
                    "GetProcAddress(LoadLibraryW)",
                    last_error(),
                ));
            };

            let start: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 =
                std::mem::transmute::<
                    unsafe extern "system" fn() -> isize,
                    unsafe extern "system" fn(*mut core::ffi::c_void) -> u32,
                >(load_lib);
            let thread = CreateRemoteThread(
                proc,
                std::ptr::null(),
                0,
                Some(start),
                remote_mem,
                0,
                std::ptr::null_mut(),
            );
            if thread.is_null() {
                let e = last_error();
                VirtualFreeEx(proc, remote_mem, 0, MEM_RELEASE);
                CloseHandle(proc);
                return Err(InjectError::Win32("CreateRemoteThread", e));
            }

            WaitForSingleObject(thread, INFINITE);
            CloseHandle(thread);
            VirtualFreeEx(proc, remote_mem, 0, MEM_RELEASE);
            CloseHandle(proc);
            Ok(())
        }
    }
}

#[cfg(windows)]
pub use imp::{inject as inject_dll, is_module_loaded};

#[cfg(not(windows))]
pub fn inject_dll(_pid: u32, _dll_path: &str) -> Result<(), InjectError> {
    Err(InjectError::NotFound("injection is Windows-only".into()))
}

#[cfg(not(windows))]
pub fn is_module_loaded(_pid: u32, _module_name: &str) -> bool {
    false
}
