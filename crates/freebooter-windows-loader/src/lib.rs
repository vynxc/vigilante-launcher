//! `hid.dll` proxy loader placed next to `steam.exe`.
//!
//! Steam resolves `hid.dll` from its own directory before System32. This DLL
//! forwards every HID export to the real System32 DLL with a bare x64 tail
//! jump and, only for `steam.exe`, starts a worker thread that loads the
//! Vigilante core DLL. If the real HID DLL or the core is missing, Steam still
//! gets a fully functional real HID implementation.

#![cfg(windows)]

use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{FreeLibrary, FARPROC, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::CreateThread;

pub const HID_EXPORTS: [&str; 47] = [
    "HidD_FlushQueue",
    "HidD_FreePreparsedData",
    "HidD_GetAttributes",
    "HidD_GetConfiguration",
    "HidD_GetFeature",
    "HidD_GetHidGuid",
    "HidD_GetIndexedString",
    "HidD_GetInputReport",
    "HidD_GetManufacturerString",
    "HidD_GetMsGenreDescriptor",
    "HidD_GetNumInputBuffers",
    "HidD_GetPhysicalDescriptor",
    "HidD_GetPreparsedData",
    "HidD_GetProductString",
    "HidD_GetSerialNumberString",
    "HidD_Hello",
    "HidD_SetConfiguration",
    "HidD_SetFeature",
    "HidD_SetNumInputBuffers",
    "HidD_SetOutputReport",
    "HidP_GetButtonArray",
    "HidP_GetButtonCaps",
    "HidP_GetCaps",
    "HidP_GetData",
    "HidP_GetExtendedAttributes",
    "HidP_GetLinkCollectionNodes",
    "HidP_GetScaledUsageValue",
    "HidP_GetSpecificButtonCaps",
    "HidP_GetSpecificValueCaps",
    "HidP_GetUsageValue",
    "HidP_GetUsageValueArray",
    "HidP_GetUsages",
    "HidP_GetUsagesEx",
    "HidP_GetValueCaps",
    "HidP_GetVersionInternal",
    "HidP_InitializeReportForID",
    "HidP_MaxDataListLength",
    "HidP_MaxUsageListLength",
    "HidP_SetButtonArray",
    "HidP_SetData",
    "HidP_SetScaledUsageValue",
    "HidP_SetUsageValue",
    "HidP_SetUsageValueArray",
    "HidP_SetUsages",
    "HidP_TranslateUsagesToI8042ScanCodes",
    "HidP_UnsetUsages",
    "HidP_UsageListDifference",
];

#[no_mangle]
pub static mut HID_ORIGINALS: [usize; 47] = [0; 47];

static REAL_HID: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SELF_MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("proxy.s"));

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn loader_log(message: &str) {
    extern "system" {
        fn OutputDebugStringA(text: *const u8);
    }
    let line = format!("[freebooter-hid] {message}\n");
    if let Ok(c) = std::ffi::CString::new(line.as_str()) {
        unsafe { OutputDebugStringA(c.as_ptr() as *const u8) };
    }
    let Some(path) = std::env::var_os("FREEBOOTER_LOADER_LOG") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

unsafe fn load_real_hid() -> bool {
    let mut dir = vec![0u16; 260];
    let len = GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
    if len == 0 || len >= dir.len() {
        return false;
    }
    dir.truncate(len);
    let mut path = String::from_utf16_lossy(&dir);
    path.push_str("\\hid.dll");
    let wide_path = wide(&path);
    let module = LoadLibraryW(wide_path.as_ptr());
    if module.is_null() {
        return false;
    }
    REAL_HID.store(module, Ordering::Release);
    for (index, name) in HID_EXPORTS.iter().enumerate() {
        let proc_name = format!("{name}\0");
        let addr: FARPROC = GetProcAddress(module, proc_name.as_ptr());
        let addr = addr.map(|f| f as usize).unwrap_or(0);
        HID_ORIGINALS[index] = addr;
    }
    true
}

fn host_file_name() -> String {
    let mut buf = vec![0u16; 32768];
    let len =
        unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) }
            as usize;
    if len == 0 || len >= buf.len() {
        return String::new();
    }
    buf.truncate(len);
    let path = String::from_utf16_lossy(&buf);
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

unsafe fn loader_self_dir() -> Option<String> {
    let module = SELF_MODULE.load(Ordering::Acquire);
    if module.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    buf.truncate(len);
    let path = String::from_utf16_lossy(&buf);
    path.rfind(['\\', '/']).map(|idx| path[..idx].to_string())
}

unsafe extern "system" fn load_core_worker(_param: *mut c_void) -> u32 {
    let dir = unsafe { loader_self_dir() };
    unsafe { loader_log(&format!("load_core_worker self_dir={dir:?}")) };
    if let Some(dir) = dir {
        let core_path = format!("{dir}\\vigilante_core.dll");
        let wide_path = wide(&core_path);
        let module = unsafe { LoadLibraryW(wide_path.as_ptr()) };
        unsafe {
            if module.is_null() {
                loader_log(&format!(
                    "LoadLibraryW({core_path}) failed err={}",
                    std::io::Error::last_os_error()
                ));
            } else {
                loader_log(&format!("LoadLibraryW({core_path}) = {module:p}"));
            }
        }
    }
    0
}

/// Windows DLL entry point.
///
/// # Safety
///
/// Called by the Windows loader with a valid module handle; it must not be
/// invoked directly.
#[no_mangle]
pub unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    const DLL_PROCESS_DETACH: u32 = 0;
    match reason {
        DLL_PROCESS_ATTACH => unsafe {
            DisableThreadLibraryCalls(module);
            if !load_real_hid() {
                loader_log("load_real_hid failed");
                return 0;
            }
            SELF_MODULE.store(module, Ordering::Release);
            let host = host_file_name();
            loader_log(&format!("DllMain host={host} real_hid_loaded=true"));
            if host == "steam.exe" {
                let thread = CreateThread(
                    std::ptr::null(),
                    0,
                    Some(load_core_worker),
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                );
                loader_log(&format!(
                    "CreateThread(load_core_worker) = {thread:p} ok={}",
                    !thread.is_null()
                ));
            }
            1
        },
        DLL_PROCESS_DETACH => {
            let real = REAL_HID.swap(std::ptr::null_mut(), Ordering::AcqRel);
            if !real.is_null() {
                unsafe {
                    FreeLibrary(real);
                }
            }
            1
        }
        _ => 1,
    }
}

/// Marker export used by the installer to recognize its own loader and to
/// avoid clobbering a third-party `hid.dll`.
#[no_mangle]
pub extern "system" fn FreebooterLoaderVersion() -> u32 {
    1
}
