//! WASAPI hook implementation: vtable patch of IAudioRenderClient::GetBuffer.
//!
//! Approach: create our own IAudioClient in-process via the official COM API,
//! get an IAudioRenderClient from it, and patch the **shared COM vtable** slot
//! 3 (GetBuffer). Every render client in the process (including the player's
//! existing ones) shares this vtable, so one patch covers all streams. After
//! the original GetBuffer fills the buffer, we run samples through the cabin
//! DSP in place.
//!
//! Format handling: WASAPI shared mode always renders 32-bit float with the
//! channel count of the device mix format. We discover channels/rate from our
//! own client and support 2-channel directly; for >2 channels we process the
//! first two (front pair) and leave the rest — the same approach the closed
//! fork used as a first pass ("front L/R + rear + sub" synthesis from stereo).

#![cfg(windows)]

use crate::dsp_pool;
use crate::wlog;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static STARTED: AtomicBool = AtomicBool::new(false);
static PATCHED_VTABLE: AtomicUsize = AtomicUsize::new(0);
static CHANNELS: AtomicUsize = AtomicUsize::new(2);

/// IAudioRenderClient vtable layout: [0]=QI [1]=AddRef [2]=Release [3]=GetBuffer.
const GET_BUFFER_SLOT: usize = 3;

pub fn start() {
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    dsp_pool::enable();
    wlog!("cabin WASAPI hook loaded, pid {}", std::process::id());
    let _ = std::thread::Builder::new()
        .name("cabin-wasapi".into())
        .stack_size(128 * 1024)
        .spawn(|| unsafe { worker() });
}

unsafe fn worker() {
    use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL};

    // COM init on this thread (COINITBASE_MULTITHREADED = 0).
    let hr = CoInitializeEx(std::ptr::null(), 0);
    if hr < 0 {
        wlog!("CoInitializeEx failed: 0x{hr:08x}");
        return;
    }

    // Small wait: let the player finish booting its audio graph first.
    std::thread::sleep(std::time::Duration::from_millis(1500));

    // Create the device enumerator and activate our own audio client.
    let mut enumerator: *mut c_void = std::ptr::null_mut();
    let hr = CoCreateInstance(
        &windows_sys::Win32::Media::Audio::MMDeviceEnumerator,
        std::ptr::null_mut(),
        CLSCTX_ALL,
        &crate::com::iid_immdeviceenumerator_raw(),
        &mut enumerator,
    );
    if hr < 0 || enumerator.is_null() {
        wlog!("CoCreateInstance(MMDeviceEnumerator) failed: 0x{hr:08x}");
        return;
    }

    // vtable of IMMDeviceEnumerator: [0..2] IUnknown, [3]=EnumAudioEndpoints,
    // [4]=GetDefaultAudioEndpoint
    let get_default = read_vtable(enumerator as *mut c_void, 4);
    type GetDefaultFn = unsafe extern "system" fn(
        *mut c_void,
        i32,
        u32,
        *mut *mut c_void,
    ) -> i32;
    let get_default_fn: GetDefaultFn = std::mem::transmute(get_default);

    // eRender = 0, eConsole = 0
    let mut device: *mut core::ffi::c_void = std::ptr::null_mut();
    let hr = get_default_fn(enumerator, 0, 0, &mut device);
    if hr < 0 || device.is_null() {
        wlog!("GetDefaultAudioEndpoint failed: 0x{hr:08x}");
        return;
    }

    // IMMDevice vtable: [0..2] IUnknown, [3]=Activate
    type ActivateFn = unsafe extern "system" fn(
        this: *mut c_void,
        iid: *const c_void,
        clsctx: u32,
        params: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    let activate = read_vtable(device, 3);
    let activate_fn: ActivateFn = std::mem::transmute(activate);

    let mut audio_client: *mut c_void = std::ptr::null_mut();
    let hr = activate_fn(
        device,
        &crate::com::IID_IAUDIOCLIENT as *const _ as *const c_void,
        CLSCTX_ALL,
        std::ptr::null_mut(),
        &mut audio_client,
    );
    if hr < 0 || audio_client.is_null() {
        wlog!("IMMDevice::Activate(IAudioClient) failed: 0x{hr:08x}");
        return;
    }
    wlog!("probe IAudioClient created @ {audio_client:p}");

    // IAudioClient vtable: [0..2] IUnknown, [3]=Initialize, [4]=GetBufferSize,
    // [5]=GetStreamLatency, [6]=GetCurrentPadding, [7]=IsFormatSupported,
    // [8]=GetMixFormat, ...
    let get_mix = read_vtable(audio_client, 8);
    type GetMixFn =
        unsafe extern "system" fn(this: *mut c_void, out: *mut *mut c_void) -> i32;
    let get_mix_fn: GetMixFn = std::mem::transmute(get_mix);
    let mut mix_format: *mut c_void = std::ptr::null_mut();
    let hr = get_mix_fn(audio_client, &mut mix_format);
    if hr == 0 && !mix_format.is_null() {
        // WAVEFORMATEX: wFormatTag(2) nChannels(2) nSamplesPerSec(4) ...
        let ch = *(mix_format as *const u16).add(1);
        CHANNELS.store(ch as usize, Ordering::Relaxed);
        wlog!("device mix format: {ch} channels");
        crate::com::CoTaskMemFree(mix_format);
    }

    // IAudioClient::GetService is slot 12: [9]=GetDevicePeriod [10]=Start
    // [11]=Stop [12]=Reset? — actual order: Initialize(3) GetBufferSize(4)
    // GetStreamLatency(5) GetCurrentPadding(6) IsFormatSupported(7)
    // GetMixFormat(8) GetDevicePeriod(9) Start(10) Stop(11) Reset(12)
    // SetEventHandle(13) GetService(14)
    let get_service = read_vtable(audio_client, 14);
    type GetServiceFn = unsafe extern "system" fn(
        this: *mut c_void,
        iid: *const c_void,
        out: *mut *mut c_void,
    ) -> i32;
    let get_service_fn: GetServiceFn = std::mem::transmute(get_service);

    let mut render_client: *mut c_void = std::ptr::null_mut();
    let hr = get_service_fn(
        audio_client,
        &crate::com::IID_IAUDIORENDERCLIENT as *const _ as *const c_void,
        &mut render_client,
    );
    if hr < 0 || render_client.is_null() {
        wlog!("GetService(IAudioRenderClient) failed: 0x{hr:08x}");
        return;
    }
    wlog!("probe IAudioRenderClient @ {render_client:p}");

    // Patch the shared vtable slot of IAudioRenderClient.
    patch_render_vtable(render_client);
    wlog!("GetBuffer hooked process-wide; cabin DSP active on player audio");
}

unsafe fn read_vtable(obj: *mut c_void, index: usize) -> usize {
    let vtable = *(obj as *mut *mut usize);
    *vtable.add(index)
}

unsafe fn patch_render_vtable(render_client: *mut c_void) {
    let vtable = *(render_client as *mut *mut usize) as *mut usize;
    let slot = vtable.add(GET_BUFFER_SLOT);

    // Guard against double-patching.
    if PATCHED_VTABLE.load(Ordering::SeqCst) == vtable as usize {
        return;
    }

    let mut old = 0u32;
    let ok = windows_sys::Win32::System::Memory::VirtualProtect(
        (slot as usize & !0xFFF) as *const c_void,
        4096,
        windows_sys::Win32::System::Memory::PAGE_READWRITE,
        &mut old,
    );
    if ok == 0 {
        wlog!("VirtualProtect failed");
        return;
    }
    let orig = slot.read();
    slot.write(hooked_get_buffer as usize);
    windows_sys::Win32::System::Memory::VirtualProtect(
        (slot as usize & !0xFFF) as *const c_void,
        4096,
        old,
        &mut old,
    );

    PATCHED_VTABLE.store(vtable as usize, Ordering::SeqCst);
    ORIGINAL_GET_BUFFER.store(orig, Ordering::Release);
    wlog!("vtable @ {vtable:p} slot {GET_BUFFER_SLOT}: {} -> {}", orig, hooked_get_buffer as usize);
}

static ORIGINAL_GET_BUFFER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn hooked_get_buffer(
    this: *mut c_void,
    frames: u32,
    data: *mut *mut u8,
) -> i32 {
    let orig = ORIGINAL_GET_BUFFER.load(Ordering::Acquire);
    if orig == 0 {
        return -2147467261; // E_POINTER-ish failure; hook not ready
    }
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 =
        std::mem::transmute(orig);
    let hr = f(this, frames, data);

    if hr == 0 && !data.is_null() && !(*data).is_null() && frames > 0 {
        let ch = CHANNELS.load(Ordering::Relaxed).max(2);
        // Shared-mode WASAPI renders f32 interleaved.
        let len = frames as usize * ch;
        let slice = std::slice::from_raw_parts_mut(*data as *mut f32, len);
        if ch == 2 {
            dsp_pool::process_stereo(slice);
        } else {
            dsp_pool::process_multichannel(slice, ch);
        }
    }
    hr
}
