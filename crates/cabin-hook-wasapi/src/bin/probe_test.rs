//! Standalone probe: same COM chain as the hook, but in a normal process.

#![cfg(windows)]

use std::ffi::c_void;

const IID_IMMDEVICEENUMERATOR: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xa95664d2_9614_4f35_a716_d00000000000);
const CLSID_MMDEVICEENUMERATOR: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
const IID_IUNKNOWN: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_ICLASSFACTORY: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x00000001_0000_0000_c000_000000000046);

type QIFn = unsafe extern "system" fn(
    this: *mut c_void,
    iid: *const windows_sys::core::GUID,
    out: *mut *mut c_void,
) -> i32;

fn main() {
    unsafe {
        // Resolve ole32 dynamically — bypass windows-sys static linking.
        let ole32 = windows_sys::Win32::System::LibraryLoader::LoadLibraryA(
            c"ole32.dll".as_ptr() as *const u8,
        );
        println!("ole32 module = {ole32:?}");
        type CoInitFn = unsafe extern "system" fn(*const c_void, u32) -> i32;
        type CoCreateFn = unsafe extern "system" fn(
            *const windows_sys::core::GUID,
            *mut c_void,
            u32,
            *const windows_sys::core::GUID,
            *mut *mut c_void,
        ) -> i32;
        let coinit: CoInitFn = std::mem::transmute(
            windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                ole32,
                c"CoInitializeEx".as_ptr() as *const u8,
            ).unwrap(),
        );
        let cocreate: CoCreateFn = std::mem::transmute(
            windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                ole32,
                c"CoCreateInstance".as_ptr() as *const u8,
            ).unwrap(),
        );
        let CoCreateInstance = cocreate;

        println!("step 1: CoInitializeEx(MT)");
        let hr = coinit(std::ptr::null(), 0);
        println!("  -> 0x{hr:08x}");

        println!("step 1.5: LoadLibrary(mmdevapi.dll)");
        let mm = windows_sys::Win32::System::LibraryLoader::LoadLibraryA(
            c"mmdevapi.dll".as_ptr() as *const u8,
        );
        println!("  -> mmdevapi module = {mm:?}");

        println!("step 2a: CoCreateInstance(..., IID_IUnknown)  [.NET style]");
        let mut unk0: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_MMDEVICEENUMERATOR,
            std::ptr::null_mut(),
            1,
            &IID_IUNKNOWN,
            &mut unk0,
        );
        println!("  -> 0x{hr:08x}, unk={unk0:?}");
        if hr == 0 && !unk0.is_null() {
            let qi: QIFn = std::mem::transmute(*(*(unk0 as *mut *mut usize)).add(0));
            let mut en: *mut c_void = std::ptr::null_mut();
            let hr2 = qi(unk0, &IID_IMMDEVICEENUMERATOR, &mut en);
            println!("  -> QI(IMMDeviceEnumerator): 0x{hr2:08x}, enum={en:?}");
            if hr2 == 0 {
                println!("=== .NET-STYLE PATH WORKS: CoCreateInstance(IUnknown) + QI ===");
                return;
            }
        }

        println!("step 2b: CoCreateInstance(CLSCTX_INPROC_SERVER, direct IID)");
        let mut enumerator: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_MMDEVICEENUMERATOR,
            std::ptr::null_mut(),
            1,
            &IID_IMMDEVICEENUMERATOR,
            &mut enumerator,
        );
        println!("  -> 0x{hr:08x}, ptr={enumerator:?}");
        if hr == 0 {
            println!("CoCreateInstance works — great, use it directly.");
            return;
        }

        println!("step 3: DllGetClassObject(mmdevapi)");
        type GetClassObjectFn = unsafe extern "system" fn(
            clsid: *const windows_sys::core::GUID,
            iid: *const windows_sys::core::GUID,
            out: *mut *mut c_void,
        ) -> i32;
        let Some(addr) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
            mm,
            c"DllGetClassObject".as_ptr() as *const u8,
        ) else {
            println!("  -> export not found");
            std::process::exit(1);
        };
        let gco: GetClassObjectFn = std::mem::transmute(addr);
        let mut factory: *mut c_void = std::ptr::null_mut();
        let hr2 = gco(&CLSID_MMDEVICEENUMERATOR, &IID_ICLASSFACTORY, &mut factory);
        println!("  -> DllGetClassObject: 0x{hr2:08x}, factory={factory:?}");
        if hr2 != 0 || factory.is_null() {
            std::process::exit(1);
        }

        println!("step 4: IClassFactory::CreateInstance(IUnknown)");
        let vtbl = *(factory as *mut *mut usize);
        type CreateFn = unsafe extern "system" fn(
            this: *mut c_void,
            outer: *mut c_void,
            iid: *const windows_sys::core::GUID,
            out: *mut *mut c_void,
        ) -> i32;
        let create_fn: CreateFn = std::mem::transmute(*vtbl.add(3));
        let mut unk: *mut c_void = std::ptr::null_mut();
        let hr3 = create_fn(factory, std::ptr::null_mut(), &IID_IUNKNOWN, &mut unk);
        println!("  -> CreateInstance: 0x{hr3:08x}, unk={unk:?}");
        if hr3 != 0 || unk.is_null() {
            std::process::exit(1);
        }

        println!("step 5: sanity QI(IUnknown) on the new object");
        let qi: QIFn = std::mem::transmute(*(*(unk as *mut *mut usize)).add(0));
        let mut unk2: *mut c_void = std::ptr::null_mut();
        let hrq = qi(unk, &IID_IUNKNOWN, &mut unk2);
        println!("  -> QI(IUnknown): 0x{hrq:08x}, unk2={unk2:?}");

        println!("step 6: QI(IMMDeviceEnumerator)");
        let mut en: *mut c_void = std::ptr::null_mut();
        let hr4 = qi(unk, &IID_IMMDEVICEENUMERATOR, &mut en);
        println!("  -> QI: 0x{hr4:08x}, enum={en:?}");

        if hr4 == 0 {
            println!("=== WINNER: DllGetClassObject->CreateInstance(IUnknown)->QI ===");
        } else {
            println!("step 7: force audio pipeline via PlaySound, then retry QI");
            // PlaySound with SND_ALIAS starts the default beep through winmm ->
            // AudioSes -> mmdevapi chain, initializing everything in-process.
            let winsound = windows_sys::Win32::System::LibraryLoader::LoadLibraryA(
                c"winmm.dll".as_ptr() as *const u8,
            );
            println!("  -> winmm = {winsound:?}");
            type PlaySoundFn = unsafe extern "system" fn(
                name: *const u8,
                module: *mut c_void,
                flags: u32,
            ) -> i32;
            // SND_ALIAS = 0x00010000, synchronous is fine
            if let Some(a) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                winsound,
                c"PlaySoundA".as_ptr() as *const u8,
            ) {
                let ps: PlaySoundFn = std::mem::transmute(a);
                let alias = b"SystemDefault\0".as_ptr() as *const u8;
                ps(alias as *const u8, std::ptr::null_mut(), 0x00010000);
                println!("  -> PlaySound returned");
            }
            std::thread::sleep(std::time::Duration::from_millis(500));

            let ses = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(
                c"AudioSes.dll".as_ptr() as *const u8,
            );
            println!("  -> AudioSes now = {ses:?}");
            let mut en2: *mut c_void = std::ptr::null_mut();
            let hr5 = qi(unk, &IID_IMMDEVICEENUMERATOR, &mut en2);
            println!("  -> retry QI: 0x{hr5:08x}, enum={en2:?}");
            if hr5 == 0 {
                println!("=== WINNER after audio pipeline init ===");
                println!("RULE for the hook: wait for AudioSes.dll BEFORE creating the enumerator.");
            } else {
                println!("Still refused. Next: try CoCreateInstance AFTER PlaySound:");
                let mut en3: *mut c_void = std::ptr::null_mut();
                let hr6 = CoCreateInstance(
                    &CLSID_MMDEVICEENUMERATOR,
                    std::ptr::null_mut(),
                    1,
                    &IID_IMMDEVICEENUMERATOR,
                    &mut en3,
                );
                println!("  -> CoCreateInstance retry: 0x{hr6:08x}, enum={en3:?}");
            }
        }
    }
}
