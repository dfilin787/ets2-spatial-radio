//! WASAPI hook: attach to the player's own COM audio objects.
//!
//! Verified findings (probe_test on this machine):
//!  - CoCreateInstance(MMDeviceEnumerator) from our own code fails with
//!    E_NOINTERFACE even with correct GUIDs, correct apartment, audio stack
//!    forced live, and even via DllGetClassObject+CreateInstance+QI.
//!  - The player itself successfully enumerates devices on startup.
//!
//! Therefore: never create our own audio COM objects. Instead:
//!  1. Wait for AudioSes.dll + mmdevapi.dll to be loaded (player audio live).
//!  2. IAT-hook ole32!CoCreateInstance in every non-system module.
//!  3. When the player requests CLSID_MMDeviceEnumerator, remember the
//!     returned pointer (its objects work!).
//!  4. IMMDevice::Activate is patched on that device object chain; when the
//!     player activates IID_IAudioClient, we patch the returned client's
//!     GetService (vtable slot 14) so IID_IAudioRenderClient results get the
//!     GetBuffer hook (slot 3), routing audio through the cabin DSP.
//! For streams created before we attached: the player recreates its audio
//! graph on device change (or user toggles our switch which restarts the
//! player anyway via launch_with_injection).

#![cfg(windows)]

use crate::dsp_pool;
use crate::wlog;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub const BUILD_TAG: &str = "2026-12-21-settings-poller-1";

static STARTED: AtomicBool = AtomicBool::new(false);
static GETBUFFER_CALLS: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_RELEASE_BUFFER: AtomicUsize = AtomicUsize::new(0);
static GB_CALLS: AtomicUsize = AtomicUsize::new(0);
// Raw COM pointers are process-global addresses; store them as usize to keep
// the static Send-safe. The Mutex guards the Vec itself.
#[allow(clippy::type_complexity)]
static PENDING: Mutex<Vec<(usize, usize, u32, usize)>> = Mutex::new(Vec::new());
static GETBUFFER_FRAMES: AtomicUsize = AtomicUsize::new(0);
static NEXT_LOG_AT: AtomicUsize = AtomicUsize::new(2048);
static SEEN_VTABLES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static CHANNELS: AtomicUsize = AtomicUsize::new(2);
static ORIGINAL_COCREATE: AtomicUsize = AtomicUsize::new(0);
static SAMPLE_RATE: AtomicUsize = AtomicUsize::new(48000);
/// Per-client channel counts learned at Initialize (client key -> ch).
static CLIENT_CHANNELS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
/// Channel count of the most recent REAL player stream Initialize (rate-sane).
#[allow(dead_code)]
static PLAYER_CHANNELS: AtomicUsize = AtomicUsize::new(2);
/// DEVICE MIX channels — the true geometry of every shared-mode GetBuffer.
static DEVICE_MIX_CHANNELS: AtomicUsize = AtomicUsize::new(2);
/// DEVICE MIX sample rate.
static DEVICE_MIX_RATE: AtomicUsize = AtomicUsize::new(48000);

const CLSID_MMDEVICEENUMERATOR: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
const IID_IMMDEVICEENUMERATOR: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xa95664d2_9614_4f35_a716_d00000000000);
const IID_IAUDIOCLIENT: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
const IID_IAUDIORENDERCLIENT: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xf294acfc_3146_4483_a7bf_addca7c260e2);

pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    dsp_pool::enable();
    wlog!("cabin WASAPI hook loaded, pid {} (build {})", std::process::id(), BUILD_TAG);
    let _ = std::thread::Builder::new()
        .name("cabin-wasapi".into())
        .stack_size(128 * 1024)
        .spawn(|| unsafe { worker() });
}

unsafe fn worker() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
    use windows_sys::Win32::System::Threading::Sleep;

    // Wait until the player brings its audio stack up.
    let mut waited = 0;
    loop {
        let ses = GetModuleHandleA(c"AudioSes.dll".as_ptr() as *const u8);
        let mm = GetModuleHandleA(c"mmdevapi.dll".as_ptr() as *const u8);
        if !ses.is_null() && !mm.is_null() {
            wlog!("audio stack live (AudioSes+mmdevapi loaded after {waited} ms)");
            break;
        }
        if waited > 120_000 {
            wlog!("no audio stack after 120 s — player may use ASIO/exclusive; standing down");
            return;
        }
        Sleep(500);
        waited += 500;
    }

    // IAT-hook CoCreateInstance in all modules; capture the player's
    // enumerator creation and patch device Activate.
    install_cocreate_iat_hook();
    wlog!("CoCreateInstance IAT hooks installed; waiting for player COM activity");

    // Settings poller: the audio thread never reads the bus (deadlock rule),
    // so a background thread periodically pulls launcher settings and retunes
    // the DSP via try_lock (never blocks the render thread).
    std::thread::Builder::new()
        .name("cabin-settings".into())
        .spawn(|| unsafe { settings_poller() })
        .ok();

    // AUTO-CHAIN: if the player already cached its device (common), the
    // hooked GetDefaultAudioEndpoint will never fire on its own. Drive the
    // chain ourselves once the hooks are in place: patch the enumerator the
    // player created (captured by hooked_cocreate), call the ORIGINAL
    // GetDefaultAudioEndpoint directly to obtain a live device, patch its
    // Activate, create our own client via ORIGINAL Activate, hook its
    // GetService, and fetch a render client to land the class-wide GetBuffer
    // patch. After that every player stream (old and new) is processed.
    for attempt in 0..30 {
        let en = CAPTURED_ENUMERATOR.load(Ordering::Acquire);
        if en != 0 {
            unsafe { drive_chain(en as *mut c_void) };
            return;
        }
        windows_sys::Win32::System::Threading::Sleep(500);
    }
    wlog!("player never created an enumerator we could attach to");
}

/// Background settings refresh — the launcher writes the shared bus; we read
/// it here (never on the audio thread) and retune the DSP with try_lock.
unsafe fn settings_poller() {
    use windows_sys::Win32::System::Threading::Sleep;
    loop {
        // current_settings() refreshes targets on generation change (try_lock).
        let _ = crate::dsp_pool::current_settings();
        Sleep(200);
    }
}

/// Original GetDefaultAudioEndpoint (stored when we patch the enumerator).
static ORIGINAL_GET_DEFAULT: AtomicUsize = AtomicUsize::new(0);
/// Original IAudioClient::Initialize (stored per client patch).
static ORIGINAL_INITIALIZE: AtomicUsize = AtomicUsize::new(0);
/// Original IAudioClient::GetBufferSize (slot 4) for frame-rate derivation.
static ORIGINAL_GET_BUFFER_SIZE: AtomicUsize = AtomicUsize::new(0);
/// Original IMMDevice::Activate (stored when we patch a device).
static ORIGINAL_ACTIVATE: AtomicUsize = AtomicUsize::new(0);
/// Original IMMDeviceEnumerator::EnumAudioEndpoints.
static ORIGINAL_ENUM_ENDPOINTS: AtomicUsize = AtomicUsize::new(0);
/// Original IMMDeviceCollection::GetItem.
static ORIGINAL_GET_ITEM: AtomicUsize = AtomicUsize::new(0);
static COLLECTION_GET_ITEM_PATCHED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

unsafe extern "system" fn hooked_enum_audio_endpoints(
    this: *mut c_void,
    data_flow: i32,
    role: u32,
    out: *mut *mut c_void,
) -> i32 {
    let orig = ORIGINAL_ENUM_ENDPOINTS.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(orig);
    let hr = f(this, data_flow, role, out);
    if hr == 0 && !(*out).is_null() {
        patch_collection_get_item(*out);
    }
    hr
}

/// IMMDeviceCollection vtable: [3]=GetCount, [4]=GetItem
unsafe fn patch_collection_get_item(collection: *mut c_void) {
    {
        let seen = COLLECTION_GET_ITEM_PATCHED.lock().unwrap();
        if seen.contains(&(collection as usize)) {
            return;
        }
    }
    let vtbl = *(collection as *mut *mut usize);
    let slot = vtbl.add(4) as *mut usize;
    let mut old = 0u32;
    let page = ((slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    ) == 0
    {
        return;
    }
    let orig = slot.read();
    slot.write(hooked_get_item as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
    ORIGINAL_GET_ITEM.store(orig, Ordering::Release);
    COLLECTION_GET_ITEM_PATCHED.lock().unwrap().push(collection as usize);
    wlog!("IMMDeviceCollection::GetItem hooked @ {collection:p}");
}

unsafe extern "system" fn hooked_get_item(
    this: *mut c_void,
    index: u32,
    out: *mut *mut c_void,
) -> i32 {
    let orig = ORIGINAL_GET_ITEM.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(orig);
    let hr = f(this, index, out);
    if hr == 0 && !(*out).is_null() {
        patch_device_activate(*out);
    }
    hr
}

/// Drive the full hook chain on a live enumerator object.
unsafe fn drive_chain(enumerator: *mut c_void) {
    wlog!("auto-chain: using player's enumerator @ {enumerator:p}");

    // 1. Patch GetDefaultAudioEndpoint (slot 4) so FUTURE calls are covered.
    patch_enumerator_device_path(enumerator);

    // Wait for the original to be recorded by the patch step.
    for _ in 0..20 {
        if ORIGINAL_GET_DEFAULT.load(Ordering::Acquire) != 0 {
            break;
        }
        windows_sys::Win32::System::Threading::Sleep(50);
    }
    let orig_gdae = ORIGINAL_GET_DEFAULT.load(Ordering::Acquire);
    if orig_gdae == 0 {
        wlog!("auto-chain: original GetDefaultAudioEndpoint missing");
        return;
    }

    // 2. Call the ORIGINAL to obtain a live device object.
    type GdaeFn = unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32;
    let gdae: GdaeFn = std::mem::transmute(orig_gdae);
    let mut device: *mut c_void = std::ptr::null_mut();
    let hr = gdae(enumerator, 0, 0, &mut device); // eRender=0, eConsole=0
    if hr != 0 || device.is_null() {
        wlog!("auto-chain: GetDefaultAudioEndpoint -> 0x{hr:08x}");
        return;
    }
    wlog!("auto-chain: live device @ {device:p}");

    // 3. Patch Activate on this device and call the original for a client.
    patch_device_activate(device);
    for _ in 0..20 {
        if ORIGINAL_ACTIVATE.load(Ordering::Acquire) != 0 {
            break;
        }
        windows_sys::Win32::System::Threading::Sleep(50);
    }
    let orig_act = ORIGINAL_ACTIVATE.load(Ordering::Acquire);
    if orig_act == 0 {
        wlog!("auto-chain: original Activate missing");
        return;
    }
    type ActivateFn = unsafe extern "system" fn(
        *mut c_void,
        *const windows_sys::core::GUID,
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32;
    let activate: ActivateFn = std::mem::transmute(orig_act);

    let mut client: *mut c_void = std::ptr::null_mut();
    let hr = activate(device, &IID_IAUDIOCLIENT, 1 /*inproc*/, std::ptr::null_mut(), &mut client);
    if hr != 0 || client.is_null() {
        wlog!("auto-chain: Activate(IAudioClient) -> 0x{hr:08x}");
        return;
    }
    wlog!("auto-chain: probe client @ {client:p}");

    // 4. Class-wide client hooks + probe render client.
    // A brief Initialize on the probe (10 ms buffer, SAME mix format as the
    // device) does not reconfigure the audio engine — identical parameters —
    // so the player's stream is untouched. It exists purely to obtain an
    // IAudioRenderClient whose CLASS vtable we patch: after that, the
    // player's existing render client is hooked too (all instances share the
    // vtable), and the next ReleaseBuffer lands in our DSP.
    read_mix_format_channels(client);
    patch_audio_client_get_service(client);

    type InitializeFn = unsafe extern "system" fn(
        *mut c_void, i32, u32, i64, i64, *mut c_void, *const c_void,
    ) -> i32;
    let vtbl = *(client as *mut *mut usize);
    let init_fn: InitializeFn = std::mem::transmute(*vtbl.add(3));
    type GetMixFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
    let get_mix: GetMixFn = std::mem::transmute(*vtbl.add(8));
    let mut fmt: *mut c_void = std::ptr::null_mut();
    if get_mix(client, &mut fmt) != 0 || fmt.is_null() {
        wlog!("auto-chain: GetMixFormat failed");
        return;
    }
    // 10 ms in 100-ns units = 100_000. Tiny, same format => no reconfigure.
    let hr = init_fn(client, 0, 0, 100_000, 0, fmt, std::ptr::null());
    crate::com::CoTaskMemFree(fmt);
    if hr != 0 {
        wlog!("auto-chain: probe Initialize(10ms) -> 0x{hr:08x}");
        return;
    }

    type GetServiceFn = unsafe extern "system" fn(
        *mut c_void,
        *const windows_sys::core::GUID,
        *mut *mut c_void,
    ) -> i32;
    let get_service: GetServiceFn = std::mem::transmute(*vtbl.add(14));
    let mut render: *mut c_void = std::ptr::null_mut();
    let hr = get_service(client, &IID_IAUDIORENDERCLIENT, &mut render);
    if hr != 0 || render.is_null() {
        wlog!("auto-chain: probe GetService(IAudioRenderClient) -> 0x{hr:08x}");
        return;
    }
    // Landing the class-wide GetBuffer/ReleaseBuffer patch from our probe
    // render client covers ALL clients — including the player's existing one.
    patch_render_get_buffer(render);
    wlog!("auto-chain: render vtable patched via probe; player's existing client is now hooked");
}

// ---------------------------------------------------------------------------
// IAT patching of ole32!CoCreateInstance
// ---------------------------------------------------------------------------

unsafe fn install_cocreate_iat_hook() {
    let ole32 = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(
        c"ole32.dll".as_ptr() as *const u8,
    );
    let Some(orig) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
        ole32,
        c"CoCreateInstance".as_ptr() as *const u8,
    ) else {
        wlog!("ole32!CoCreateInstance not found");
        return;
    };
    ORIGINAL_COCREATE.store(orig as usize, Ordering::Release);

    let mut total = 0;
    for_each_module(|module| {
        total += patch_module_iat(module, orig as usize, hooked_cocreate as usize);
    });
    wlog!("patched {total} CoCreateInstance IAT slot(s)");
}

/// Iterate all modules in this process.
unsafe fn for_each_module(mut f: impl FnMut(*mut c_void)) {
    use windows_sys::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let process = GetCurrentProcess();
    let mut modules: [*mut c_void; 512] = [std::ptr::null_mut(); 512];
    let mut needed = 0u32;
    if EnumProcessModules(
        process,
        modules.as_mut_ptr() as _,
        std::mem::size_of_val(&modules) as u32,
        &mut needed,
    ) == 0
    {
        return;
    }
    let count = ((needed as usize) / std::mem::size_of::<*mut c_void>()).min(512);
    for m in modules.iter().take(count) {
        if m.is_null() {
            break;
        }
        let mut info: MODULEINFO = std::mem::zeroed();
        if GetModuleInformation(process, *m as _, &mut info, std::mem::size_of::<MODULEINFO>() as u32) != 0 {
            f(*m);
        }
    }
}

/// Patch CoCreateInstance entries in a module's import address table.
unsafe fn patch_module_iat(module: *mut c_void, orig: usize, replacement: usize) -> i32 {
    if module.is_null() {
        return 0;
    }
    let base = module as *const u8;
    if u16::from_le_bytes([*base, *base.add(1)]) != 0x5A4D {
        return 0;
    }
    let e_lfanew = i32::from_le_bytes([*base.add(0x3C), *base.add(0x3D), *base.add(0x3E), *base.add(0x3F)]) as usize;
    let nt = base.add(e_lfanew);
    if u32::from_le_bytes([*nt, *nt.add(1), *nt.add(2), *nt.add(3)]) != 0x0000_4550 {
        return 0;
    }
    let opt = nt.add(4 + 20);
    let magic = u16::from_le_bytes([*opt, *opt.add(1)]);
    let dir_off = if magic == 0x20B { 0x78 } else { 0x68 };
    let import_rva = u32::from_le_bytes([
        *opt.add(dir_off),
        *opt.add(dir_off + 1),
        *opt.add(dir_off + 2),
        *opt.add(dir_off + 3),
    ]) as usize;
    if import_rva == 0 {
        return 0;
    }

    let mut patched = 0i32;
    let mut desc = base.add(import_rva) as *const u8;
    loop {
        let original_first_thunk = u32::from_le_bytes([*desc, *desc.add(1), *desc.add(2), *desc.add(3)]);
        let name_rva = u32::from_le_bytes([*desc.add(12), *desc.add(13), *desc.add(14), *desc.add(15)]);
        let first_thunk = u32::from_le_bytes([*desc.add(16), *desc.add(17), *desc.add(18), *desc.add(19)]);
        if name_rva == 0 {
            break;
        }
        // Only patch ole32 imports.
        let dll_name = base.add(name_rva as usize);
        if starts_with_ci(dll_name, "ole32") {
            let mut iat = base.add(first_thunk as usize) as *mut usize;
            let mut oft = if original_first_thunk != 0 {
                base.add(original_first_thunk as usize) as *const u8
            } else {
                std::ptr::null()
            };
            loop {
                let cur = (iat as *const usize).read_unaligned();
                if cur == 0 {
                    break;
                }
                // Match by name import of CoCreateInstance, or by current value.
                let mut is_target = cur == orig;
                if !is_target && !oft.is_null() {
                    let oft_val = u64::from_le_bytes([
                        *oft, *oft.add(1), *oft.add(2), *oft.add(3),
                        *oft.add(4), *oft.add(5), *oft.add(6), *oft.add(7),
                    ]);
                    if (oft_val & 0x8000_0000_0000_0000) == 0 && oft_val != 0 {
                        let ibn = base.add(oft_val as usize);
                        // IMAGE_IMPORT_BY_NAME: [hint u16][name...]
                        let fname = ibn.add(2);
                        if eq_ci(fname, "CoCreateInstance") {
                            is_target = true;
                        }
                    }
                }
                if is_target && cur != replacement {
                    let mut old = 0u32;
                    let page = ((iat as usize) & !0xFFF) as *const c_void;
                    if windows_sys::Win32::System::Memory::VirtualProtect(
                        page, 4096,
                        windows_sys::Win32::System::Memory::PAGE_READWRITE,
                        &mut old,
                    ) != 0
                    {
                        iat.write_unaligned(replacement);
                        windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
                        patched += 1;
                    }
                }
                iat = iat.add(1);
                if !oft.is_null() {
                    oft = oft.add(8);
                }
            }
        }
        desc = desc.add(20);
    }
    patched
}

fn starts_with_ci(p: *const u8, prefix: &str) -> bool {
    let pb = prefix.as_bytes();
    for (i, &c) in pb.iter().enumerate() {
        let ac = unsafe { *p.add(i) };
        if ac == 0 || ac.to_ascii_lowercase() != c.to_ascii_lowercase() {
            return false;
        }
    }
    true
}

fn eq_ci(p: *const u8, s: &str) -> bool {
    let sb = s.as_bytes();
    for (i, &c) in sb.iter().enumerate() {
        let ac = unsafe { *p.add(i) };
        if ac == 0 || ac.to_ascii_lowercase() != c.to_ascii_lowercase() {
            return false;
        }
    }
    unsafe { *p.add(sb.len()) == 0 }
}

// ---------------------------------------------------------------------------
// Hooked CoCreateInstance
// ---------------------------------------------------------------------------

static DEVICE_ACTIVATE_PATCHED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static CAPTURED_ENUMERATOR: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn hooked_cocreate(
    clsid: *const windows_sys::core::GUID,
    outer: *mut c_void,
    ctx: u32,
    iid: *const windows_sys::core::GUID,
    out: *mut *mut c_void,
) -> i32 {
    let orig = ORIGINAL_COCREATE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(
        *const windows_sys::core::GUID,
        *mut c_void,
        u32,
        *const windows_sys::core::GUID,
        *mut *mut c_void,
    ) -> i32 = std::mem::transmute(orig);
    let hr = f(clsid, outer, ctx, iid, out);

    // After the player successfully creates its enumerator, patch the device
    // objects it will get. We can't see the device from here directly, but we
    // can piggyback: patch Activate on the enumerator's GetDefaultAudioEndpoint
    // result lazily via a background scan once out receives a valid object for
    // IID_IMMDEVICEENUMERATOR.
    if hr == 0 && !(*out).is_null() && !iid.is_null() {
        if (*iid).data1 == IID_IMMDEVICEENUMERATOR.data1
            && (*iid).data2 == IID_IMMDEVICEENUMERATOR.data2
        {
            wlog!("player created MMDeviceEnumerator @ {:p}", *out);
            CAPTURED_ENUMERATOR.store(*out as usize, Ordering::Release);
        }
    }
    hr
}

/// Walk the enumerator: patch GetDefaultAudioEndpoint (vtable slot 4) so the
/// device it returns gets Activate patched; when the player activates
/// IAudioClient, hook GetService so IAudioRenderClient results carry our
/// GetBuffer hook.
unsafe fn patch_enumerator_device_path(enumerator: *mut c_void) {
    let vtbl = *(enumerator as *mut *mut usize);

    // EnumAudioEndpoints (slot 3): foobar2000 and friends build their device
    // list here and Activate() the user-selected device — this is the main
    // path for "WASAPI Shared" output. Route its devices through
    // patch_device_activate as well, via a hooked IMMDeviceCollection::GetItem.
    let enum_slot = vtbl.add(3) as *mut usize;
    let mut old_e = 0u32;
    let page_e = ((enum_slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page_e, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old_e,
    ) != 0
    {
        let orig_enum = enum_slot.read();
        enum_slot.write(hooked_enum_audio_endpoints as usize);
        windows_sys::Win32::System::Memory::VirtualProtect(page_e, 4096, old_e, &mut old_e);
        ORIGINAL_ENUM_ENDPOINTS.store(orig_enum, Ordering::Release);
        wlog!("EnumAudioEndpoints hooked (orig {orig_enum:#x})");
    }

    // GetDefaultAudioEndpoint (slot 4)
    let slot = vtbl.add(4) as *mut usize;
    let mut old = 0u32;
    let page = ((slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    ) == 0
    {
        wlog!("VirtualProtect(GetDefaultAudioEndpoint) failed");
        return;
    }
    let orig = slot.read();
    slot.write(hooked_get_default_endpoint as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
    ORIGINAL_GET_DEFAULT.store(orig, Ordering::Release);
    wlog!("GetDefaultAudioEndpoint hooked (orig {:p})", orig as *mut c_void);
}

unsafe extern "system" fn hooked_get_default_endpoint(
    this: *mut c_void,
    data_flow: i32,
    role: u32,
    out: *mut *mut c_void,
) -> i32 {
    // Resolve original from our own vtable read: the slot now contains the
    // hook; we need the original. Store on first call instead: simplest is to
    // re-derive — but vtable was overwritten. Keep a static.
    let orig = ORIGINAL_GET_DEFAULT.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32 =
        std::mem::transmute(orig);
    let hr = f(this, data_flow, role, out);
    if hr == 0 && !(*out).is_null() {
        patch_device_activate(*out);
    }
    hr
}

unsafe fn patch_device_activate(device: *mut c_void) {
    {
        let seen = DEVICE_ACTIVATE_PATCHED.lock().unwrap();
        if seen.contains(&(device as usize)) {
            return;
        }
    }
    let vtbl = *(device as *mut *mut usize);
    // IMMDevice: [3] Activate
    let slot = vtbl.add(3) as *mut usize;
    let mut old = 0u32;
    let page = ((slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    ) == 0
    {
        return;
    }
    let orig = slot.read();
    slot.write(hooked_activate as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
    ORIGINAL_ACTIVATE.store(orig, Ordering::Release);
    DEVICE_ACTIVATE_PATCHED.lock().unwrap().push(device as usize);
    wlog!("IMMDevice::Activate hooked @ {device:p}");
}

unsafe extern "system" fn hooked_activate(
    this: *mut c_void,
    iid: *const windows_sys::core::GUID,
    ctx: u32,
    params: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let orig = ORIGINAL_ACTIVATE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const windows_sys::core::GUID,
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32 = std::mem::transmute(orig);
    let hr = f(this, iid, ctx, params, out);

    if hr == 0 && !(*out).is_null() && !iid.is_null() && (*iid).data1 == IID_IAUDIOCLIENT.data1 {
        let cvt = *( (*out) as *mut *mut usize) as usize;
        wlog!("IAudioClient activated @ {:p} (vtable {cvt:#x})", *out);
        patch_audio_client_get_service(*out);
        // NOTE: do NOT read_mix_format_channels here. For clients initialized
        // with AUTOCONVERT + an explicit format, GetMixFormat can return the
        // REQUESTED format (8ch) instead of the device mix — that poisoned
        // DEVICE_MIX_CHANNELS (8) between captures and produced 8-wide slices
        // over 2-wide buffers. The device mix is read exactly once, on our own
        // probe client in drive_chain.
    }
    hr
}

static ORIGINAL_GET_SERVICE: AtomicUsize = AtomicUsize::new(0);
/// The class vtable (shared by every IAudioClient instance) once patched.
static CLIENT_CLASS_VTABLE: AtomicUsize = AtomicUsize::new(0);

unsafe fn patch_audio_client_get_service(client: *mut c_void) {
    let vtbl = *(client as *mut *mut usize) as usize;
    // All IAudioClient instances in the process share ONE COM vtable; patch
    // it once. Instance-guarded patching misses clients created before us
    // through other paths — exactly what happened with foobar2000.
    if CLIENT_CLASS_VTABLE.load(Ordering::SeqCst) == vtbl {
        return;
    }
    CLIENT_CLASS_VTABLE.store(vtbl, Ordering::SeqCst);
    let vtbl = vtbl as *mut usize;
    // IAudioClient: [3] Initialize — capture the player's actual format.
    let init_slot = vtbl.add(3) as *mut usize;
    let mut old0 = 0u32;
    let page0 = ((init_slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page0, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old0,
    ) != 0
    {
        let orig_init = init_slot.read();
        init_slot.write(hooked_initialize as usize);
        windows_sys::Win32::System::Memory::VirtualProtect(page0, 4096, old0, &mut old0);
        ORIGINAL_INITIALIZE.store(orig_init, Ordering::Release);
        wlog!("IAudioClient::Initialize hooked (format capture)");
    }
    // IAudioClient: [14] GetService
    let slot = vtbl.add(14) as *mut usize;
    let mut old = 0u32;
    let page = ((slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    ) == 0
    {
        return;
    }
    let orig = slot.read();
    slot.write(hooked_get_service as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
    ORIGINAL_GET_SERVICE.store(orig, Ordering::Release);
    wlog!("IAudioClient::GetService hooked class-wide (vtable {:p})", vtbl as *mut usize);
}

unsafe extern "system" fn hooked_get_service(
    this: *mut c_void,
    iid: *const windows_sys::core::GUID,
    out: *mut *mut c_void,
) -> i32 {
    let orig = ORIGINAL_GET_SERVICE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const windows_sys::core::GUID,
        *mut *mut c_void,
    ) -> i32 = std::mem::transmute(orig);
    let hr = f(this, iid, out);

    if hr == 0 && !(*out).is_null() && !iid.is_null() && (*iid).data1 == IID_IAUDIORENDERCLIENT.data1 {
        wlog!("render client obtained @ {:p} — patching GetBuffer (class + instance)", *out);
        patch_render_get_buffer(*out);
    }
    hr
}

const GET_BUFFER_SLOT: usize = 3;
static ORIGINAL_GET_BUFFER: AtomicUsize = AtomicUsize::new(0);
static RENDER_VTABLE_PATCHED: AtomicUsize = AtomicUsize::new(0);

unsafe fn patch_render_get_buffer(render_client: *mut c_void) {
    let vtable = *(render_client as *mut *mut usize) as usize;
    if RENDER_VTABLE_PATCHED.load(Ordering::SeqCst) == vtable {
        return; // class-wide vtable already hooked
    }
    let slot = (vtable + GET_BUFFER_SLOT * 8) as *mut usize;
    let mut old = 0u32;
    let page = ((slot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        page, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    ) == 0
    {
        return;
    }
    let orig = slot.read();
    slot.write(hooked_get_buffer as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(page, 4096, old, &mut old);
    ORIGINAL_GET_BUFFER.store(orig, Ordering::Release);

    // ReleaseBuffer (slot 4) — the moment the player has FINISHED writing its
    // samples into the buffer. THAT is where the DSP must run. GetBuffer only
    // captures the pointer/size for later.
    let rslot = (vtable + 4 * 8) as *mut usize;
    let mut rold = 0u32;
    let rpage = ((rslot as usize) & !0xFFF) as *const c_void;
    if windows_sys::Win32::System::Memory::VirtualProtect(
        rpage, 4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut rold,
    ) != 0
    {
        let rorig = rslot.read();
        rslot.write(hooked_release_buffer as usize);
        windows_sys::Win32::System::Memory::VirtualProtect(rpage, 4096, rold, &mut rold);
        ORIGINAL_RELEASE_BUFFER.store(rorig, Ordering::Release);
    }

    RENDER_VTABLE_PATCHED.store(vtable, Ordering::SeqCst);
    wlog!("GetBuffer+ReleaseBuffer hooked; cabin DSP is LIVE on player audio");
}

unsafe extern "system" fn hooked_get_buffer(
    this: *mut c_void,
    frames: u32,
    data: *mut *mut u8,
) -> i32 {
    let orig = ORIGINAL_GET_BUFFER.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 =
        std::mem::transmute(orig);
    let hr = f(this, frames, data);
    // CAPTURE ONLY: the buffer is EMPTY here; the player writes into it
    // between GetBuffer and ReleaseBuffer. Actual DSP runs in ReleaseBuffer.
    if hr == 0 && !data.is_null() && !(*data).is_null() && frames > 0 {
        // WASAPI SHARED MODE GEOMETRY RULE: every GetBuffer buffer is in the
        // DEVICE MIX format — the engine converts. Per-client Initialize
        // formats describe the source stream, not the buffer. Trusting them
        // built 8ch slices over 2ch buffers (the crackle). Use device mix.
        let ch = DEVICE_MIX_CHANNELS.load(Ordering::Relaxed).clamp(2, 8);
        let key = this as usize;
        // Push-time diagnostic for the first blocks: proves exactly what value
        // enters PENDING and for which client — pairs with the rb# log.
        GB_CALLS.fetch_add(1, Ordering::Relaxed);
        let gb_n = GB_CALLS.load(Ordering::Relaxed);
        if gb_n <= 5 || gb_n % 2048 == 0 {
            wlog!(
                "gb#{gb_n}: client={:#x} frames={frames} pushed_ch={ch} devmix_now={}",
                key,
                DEVICE_MIX_CHANNELS.load(Ordering::Relaxed)
            );
        }
        // try_lock: if contested, drop this capture — ReleaseBuffer will find
        // no entry and skip DSP for the block (better than blocking audio).
        if let Ok(mut pending) = PENDING.try_lock() {
            // Queue per client: a player can pipeline multiple GetBuffer calls
            // before the matching ReleaseBuffer. FIFO keeps pairs aligned.
            pending.push((key, *data as usize, frames, ch));
            if pending.len() > 64 {
                pending.remove(0); // safety cap
            }
        }
    }
    hr
}

/// IAudioRenderClient::ReleaseBuffer(UINT32 framesWritten, DWORD flags).
/// The player has finished writing its samples — process them NOW, then
/// forward the ORIGINAL argument order (frames first!).
unsafe extern "system" fn hooked_release_buffer(this: *mut c_void, frames_written: u32, flags: u32) -> i32 {
    // AUDCLNT_BUFFERFLAGS_SILENT = 0x1 — buffer content is undefined silence.
    let is_silent = (flags & 0x1) != 0;

    // Pop the matching capture FIRST and drop the lock before any heavy work.
    // CRITICAL: the queue is keyed by client (`this`). The process hosts
    // SEVERAL render clients (the player's and our own probe); their buffers
    // have different sizes — pairing across clients corrupts the heap.
    let entry: Option<(usize, u32, usize)> = {
        let key = this as usize;
        // try_lock only: blocking the render thread froze the player once.
        match PENDING.try_lock() {
            Ok(mut pending) => pending
                .iter()
                .position(|(t, _, _, _)| *t == key)
                .map(|pos| {
                    // Tuple is (key, ptr, frames, ch): channels live in slot 4.
                    let (_, d, _, captured_ch) = pending.remove(pos);
                    (d, frames_written, captured_ch)
                }),
            Err(_) => None,
        }
    };

    if let Some((data_ptr, captured_frames, ch)) = entry {
        let data = data_ptr as *mut u8;
        // Hard safety bound: never read beyond what GetBuffer actually
        // allocated. frames_written must be <= captured_frames; clamp anyway.
        let frames = frames_written.min(captured_frames);
        // ch==0 (unknown client) → pass through untouched. Clamp the rest.
        let ch = ch.clamp(2, 8);
        if !is_silent && ch >= 2 && frames > 0 && !data.is_null() && captured_frames > 0 {
            // Actual frames to process must ALSO fit the true allocation:
            // allocation = captured_frames * REAL_ch*4. We only know real_ch
            // == ch (learned from Initialize). If frames_written exceeds the
            // capture, clamp (already done). Safety: process at most
            // captured_frames.
            let frames = frames.min(captured_frames);
            let len = frames as usize * ch as usize;
            let slice = std::slice::from_raw_parts_mut(data as *mut f32, len);
            // Instrumentation: flush a step marker BEFORE the DSP so a silent
            // crash pinpoints itself (log shows exactly how far we got).
            let calls = GETBUFFER_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
            GETBUFFER_FRAMES.fetch_add(frames as usize, Ordering::Relaxed);
            let want_log = calls == 1 || calls <= 5 || calls >= NEXT_LOG_AT.load(Ordering::Relaxed);
            if want_log {
                NEXT_LOG_AT.store(calls + 2048, Ordering::Relaxed);
                let total = GETBUFFER_FRAMES.load(Ordering::Relaxed);
                let pre0 = slice[0];
                let pre1 = slice[1.min(slice.len() - 1)];
                wlog!(
                    "rb#{calls}: client={:#x} frames={frames} ch={ch} devmix={} pre=[{pre0:.4},{pre1:.4}] total={total}",
                    this as usize,
                    DEVICE_MIX_CHANNELS.load(Ordering::Relaxed)
                );
            }
            let process_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if ch == 2 {
                    dsp_pool::process_stereo(slice);
                } else {
                    dsp_pool::process_multichannel(slice, ch as usize);
                }
            }));
            if process_result.is_err() {
                wlog!("rb#{calls}: DSP PANIC — block passed through");
            } else {
                // NaN/Inf guard: a single bad sample can kill the device
                // stream downstream. Sanitize in place.
                let mut fixed = 0usize;
                for s in slice.iter_mut() {
                    if !s.is_finite() {
                        *s = 0.0;
                        fixed += 1;
                    }
                }
                if fixed > 0 && want_log {
                    wlog!("rb#{calls}: sanitized {fixed} non-finite samples");
                }
                if want_log {
                    let f0 = slice[0];
                    let f1 = slice[1.min(slice.len() - 1)];
                    wlog!("rb#{calls}: post-DSP [{f0:.4},{f1:.4}]");
                }
            }
        }
    }
    let orig = ORIGINAL_RELEASE_BUFFER.load(Ordering::Acquire);
    if orig == 0 {
        // Not hooked (shouldn't happen); emulate correct passthrough.
        return 0;
    }
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 = std::mem::transmute(orig);
    f(this, frames_written, flags)
}

#[inline]
fn current_settings_hot() -> cabin_dsp::CabinSettings {
    dsp_pool::current_settings()
}

/// Capture the player's actual render format (sample rate!) at Initialize time.
unsafe extern "system" fn hooked_initialize(
    this: *mut c_void,
    share_mode: i32,
    flags: u32,
    buffer_duration: i64,
    periodicity: i64,
    format: *mut c_void,
    session_guid: *const c_void,
) -> i32 {
    let orig = ORIGINAL_INITIALIZE.load(Ordering::Acquire);
    let f: unsafe extern "system" fn(
        *mut c_void, i32, u32, i64, i64, *mut c_void, *const c_void,
    ) -> i32 = std::mem::transmute(orig);
    let hr = f(this, share_mode, flags, buffer_duration, periodicity, format, session_guid);
    if hr == 0 && !format.is_null() {
        // Informational only: the DSP geometry is pinned to the device mix
        // (read in drive_chain). A client's requested format says nothing
        // about the GetBuffer buffer layout in shared mode.
        let ch = *(format as *const u16).add(1) as usize;
        let rate = *(format as *const u32).add(1);
        wlog!("client Initialize: {ch} ch @ {rate} Hz (informational)");
    }
    hr
}

/// IAudioClient::GetMixFormat is slot 8; safe pre-Initialize.
unsafe fn read_mix_format_channels(client: *mut c_void) {
    type GetMixFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
    let vtbl = *(client as *mut *mut usize);
    let get_mix: GetMixFn = std::mem::transmute(*vtbl.add(8));
    let mut fmt: *mut c_void = std::ptr::null_mut();
    if get_mix(client, &mut fmt) == 0 && !fmt.is_null() {
        let ch = *(fmt as *const u16).add(1);
        let rate = *(fmt as *const u32).add(1);
        CHANNELS.store(ch as usize, Ordering::Relaxed);
        // This is THE buffer geometry for shared-mode GetBuffer everywhere.
        DEVICE_MIX_CHANNELS.store(ch as usize, Ordering::Relaxed);
        DEVICE_MIX_RATE.store(rate as usize, Ordering::Relaxed);
        crate::dsp_pool::set_sample_rate(rate as usize);
        wlog!("device mix format: {ch} ch @ {rate} Hz (all shared buffers use this)");
        crate::com::CoTaskMemFree(fmt);
    }
}
