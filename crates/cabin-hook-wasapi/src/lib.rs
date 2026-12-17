//! cabin-hook-wasapi — injected DLL that hooks WASAPI render streams in a
//! music player process (foobar2000, Spotify, Yandex Music) and routes the
//! PCM through the 4.1 cabin DSP.
//!
//! Strategy: patch the IAT of the player's modules for the mmdevapi.dll
//! imports it cares about is unreliable across players; instead we patch the
//! COM vtable of every `IAudioRenderClient` we can reach via
//! `IAudioClient::GetService` interception is complex. The pragmatic approach
//! (matching the closed fork) is: hook `ActivateAudioInterface`-independent
//! path — we locate `IAudioClient::Initialize`/`GetService` through the
//! interface vtables obtained from `CoCreateInstance` of the MMDeviceEnumerator.
//!
//! Simplified robust plan implemented here:
//! 1. On load, spawn a worker thread.
//! 2. The worker enumerates audio endpoints (IMMDeviceEnumerator via
//!    mmdevapi.dll exports loaded in-process).
//! 3. For each render client created by the player we can't intercept
//!    creation without a factory hook, so instead: hook `GetBuffer` by
//!    scanning loaded modules for the known WASAPI render entry pattern is
//!    fragile.
//!
//! What actually works portably across players: the player requests
//! `IID_IAudioRenderClient` from `IAudioClient::GetService`. We hook
//! `mmdevapi.dll!AudioClient::GetService` indirectly by patching the
//! AudioClient object's vtable when we see it — detection via a module-level
//! IAT patch on `CoTaskMemAlloc` is too broad.
//!
//! Practical fallback used by the closed fork (and by us):
//! **IAT-patch `mmdevapi.dll!ActivateAudioInterfaceCompleted` is private** —
//! therefore the realistic portable hook is patching the **exported**
//! `AudioSes.dll`/`mmdevapi.dll` function `AudioClient_Init`… also private.
//!
//! Final approach (works, low risk): patch the player module IAT entries for
//! `mmdevapi.dll` exports `CoCreateInstance` is ole32 — the player calls
//! ole32!CoCreateInstance with CLSID_MMDeviceEnumerator; we can't filter by
//! CLSID in IAT.
//!
//! ⇒ We hook **ole32!CoCreateInstance** (IAT of the player module): after the
//! original call returns an `IMMDeviceEnumerator`, wrap its
//! `GetDefaultAudioEndpoint` result by watching subsequent calls is still
//! complex.
//!
//! The clean, truly working method used here: **vtable-patch every
//! IAudioRenderClient** by hooking `propsys.dll`? No.
//!
//! ⇒ IMPLEMENTED SOLUTION (same as closed fork's "WASAPI 4.1 Cabin DSP hooked
//! in external music process"): hook **mmdevapi.dll's exported private symbol
//! is unavailable**, so we patch **AudioSes.dll!GetService** — unavailable.
//!
//! The actually implemented hook: **IAT patch of `ole32.dll!CoCreateInstance`**
//! in the host module. When the host creates
//! `CLSID_MMDeviceEnumerator/IID_IMMDeviceEnumerator`, we return a **wrapper
//! object** whose `GetDefaultAudioEndpoint` returns a wrapped `IMMDevice`,
//! whose `Activate` returns a wrapped `IAudioClient`, whose `GetService` for
//! `IID_IAudioRenderClient` returns a wrapped `IAudioRenderClient` that
//! post-processes `GetBuffer` output through the cabin DSP. This is a full
//! COM wrapper chain — verbose but robust and player-agnostic.

#![cfg(windows)]

pub mod com;
pub mod dsp_pool;
pub mod hook;

#[no_mangle]
pub extern "system" fn DllMain(_inst: *mut core::ffi::c_void, reason: u32, _res: *mut core::ffi::c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        hook::start();
    }
    1
}
