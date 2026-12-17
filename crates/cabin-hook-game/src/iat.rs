//! Windows PE Import Address Table patching — mirrors `patch_module_iat()`
//! from `LiveCabinDSP.c`. Finds the `fmodstudio*.dll` import descriptor in the
//! game module and redirects the `FMOD_Studio_System_Update` entry to our shim.
//!
//! PE headers are parsed by hand (offsets) so we don't depend on a specific
//! windows-sys structure layout.

#![cfg(windows)]

use std::ffi::c_void;
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};

const IMAGE_DIRECTORY_ENTRY_IMPORT: usize = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct ImportDescriptor {
    original_first_thunk: u32,
    time_date_stamp: u32,
    forwarder_chain: u32,
    name: u32,
    first_thunk: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ImportByName {
    hint: u16,
    // name follows, NUL-terminated
}

const ORDINAL_FLAG64: u64 = 0x8000_0000_0000_0000;

/// Names of the two update entry points we hook (C and C++ ABI).
pub const SYM_C_UPDATE: &str = "FMOD_Studio_System_Update";
pub const SYM_CPP_UPDATE: &str = "?update@System@Studio@FMOD@@QEAA?AW4FMOD_RESULT@@XZ";

unsafe fn read_u16(p: *const u8) -> u16 {
    u16::from_le_bytes([*p, *p.add(1)])
}
unsafe fn read_i32(p: *const u8) -> i32 {
    i32::from_le_bytes([*p, *p.add(1), *p.add(2), *p.add(3)])
}
unsafe fn read_u32(p: *const u8) -> u32 {
    u32::from_le_bytes([*p, *p.add(1), *p.add(2), *p.add(3)])
}
unsafe fn read_u64(p: *const u8) -> u64 {
    u64::from_le_bytes([
        *p, *p.add(1), *p.add(2), *p.add(3), *p.add(4), *p.add(5), *p.add(6), *p.add(7),
    ])
}

unsafe fn cstr_at(base: *const u8, off: u32) -> Option<*const u8> {
    if off == 0 {
        None
    } else {
        Some(base.add(off as usize))
    }
}

fn eq_ascii_ci(a: *const u8, b: &str) -> bool {
    let bb = b.as_bytes();
    for (i, &c) in bb.iter().enumerate() {
        let ac = unsafe { *a.add(i) };
        if ac == 0 {
            return false;
        }
        if ac.to_ascii_lowercase() != c.to_ascii_lowercase() {
            return false;
        }
    }
    true
}

unsafe fn cstr_starts_with_ci(p: *const u8, prefix: &str) -> bool {
    eq_ascii_ci(p, prefix)
}

/// Patch the module's IAT. Returns number of slots patched.
///
/// `replacement_c` / `replacement_cpp` are our shim function addresses.
/// `orig_c_slot` / `orig_cpp_slot` receive the original targets (for tail-call).
pub unsafe fn patch_module_iat(
    module: *mut c_void,
    replacement_c: *const c_void,
    replacement_cpp: *const c_void,
    orig_c_slot: &mut usize,
    orig_cpp_slot: &mut usize,
) -> i32 {
    if module.is_null() {
        return 0;
    }
    let base = module as *const u8;

    // DOS header: e_magic 'MZ', e_lfanew at 0x3C.
    if read_u16(base) != 0x5A4D {
        return 0;
    }
    let e_lfanew = read_i32(base.add(0x3C)) as usize;
    let nt = base.add(e_lfanew);
    if read_u32(nt) != 0x0000_4550 {
        return 0;
    } // 'PE\0\0'

    // Optional header starts after signature (4) + file header (20).
    let opt = nt.add(4 + 20);
    // PE32+ magic = 0x20b; import data dir is at offset 0x78 in optional header.
    let magic = read_u16(opt);
    let dir_off = if magic == 0x20B { 0x78 } else { 0x68 };
    let import_rva = read_u32(opt.add(dir_off)) as usize;
    if import_rva == 0 {
        return 0;
    }
    let _ = IMAGE_DIRECTORY_ENTRY_IMPORT;

    let mut patched = 0i32;
    let mut desc = base.add(import_rva) as *const ImportDescriptor;
    loop {
        let d = *desc;
        if d.name == 0 {
            break;
        }
        let dll_name = match cstr_at(base, d.name) {
            Some(p) => p,
            None => {
                desc = desc.add(1);
                continue;
            }
        };
        if !cstr_starts_with_ci(dll_name, "fmodstudio") {
            desc = desc.add(1);
            continue;
        }

        let mut oft = if d.original_first_thunk != 0 {
            base.add(d.original_first_thunk as usize) as *const u8
        } else {
            std::ptr::null()
        };
        let mut iat = base.add(d.first_thunk as usize) as *mut u8;

        loop {
            let cur = read_u64(iat);
            if cur == 0 {
                break;
            }
            let mut sym_name: *const u8 = std::ptr::null();
            if !oft.is_null() {
                let oft_val = read_u64(oft);
                if (oft_val & ORDINAL_FLAG64) == 0 {
                    let ibn = base.add(oft_val as usize) as *const ImportByName;
                    sym_name = (ibn as *const u8).add(2); // skip Hint
                }
            }

            let cur_fn = cur as usize;
            let mut replacement: usize = 0;
            if (!sym_name.is_null() && eq_ascii_ci(sym_name, SYM_CPP_UPDATE))
                || (*orig_cpp_slot != 0 && cur_fn == *orig_cpp_slot)
            {
                if *orig_cpp_slot == 0 {
                    *orig_cpp_slot = cur_fn;
                }
                replacement = replacement_cpp as usize;
            } else if (!sym_name.is_null() && eq_ascii_ci(sym_name, SYM_C_UPDATE))
                || (*orig_c_slot != 0 && cur_fn == *orig_c_slot)
            {
                if *orig_c_slot == 0 {
                    *orig_c_slot = cur_fn;
                }
                replacement = replacement_c as usize;
            }

            if replacement != 0 && cur_fn != replacement {
                let mut old = 0u32;
                if VirtualProtect(
                    iat as *const c_void,
                    std::mem::size_of::<u64>(),
                    PAGE_READWRITE,
                    &mut old,
                ) != 0
                {
                    (iat as *mut u64).write_unaligned(replacement as u64);
                    VirtualProtect(iat as *const c_void, std::mem::size_of::<u64>(), old, &mut old);
                    patched += 1;
                }
            }

            iat = iat.add(8);
            if !oft.is_null() {
                oft = oft.add(8);
            }
        }

        desc = desc.add(1);
    }
    patched
}
