//! Windows EOS hook DLL injected into managed game processes.
//!
//! `DllMain` only starts a worker thread. The shared `freebooter-eos` code
//! waits for `EOSSDK-Win64-Shipping.dll` to map, then installs version-aware
//! hooks on its exports. Unknown SDK layouts fail open.
//!
//! The DLL also hooks `CreateProcessW`/`CreateProcessAsUserW` inside the game
//! process and propagates itself into 64-bit child processes (matching the
//! Steam launch chain used by launchers and online-fix wrappers). This mirrors
//! LumaCorePayload's `PayloadPropagator` without touching 32-bit children.

#![cfg(windows)]

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::sync::OnceLock;

use freebooter_eos::detour::Detour;
use windows_sys::Win32::Foundation::{CloseHandle, HMODULE, TRUE};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleW, GetProcAddress,
};
use windows_sys::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows_sys::Win32::System::Threading::{
    CreateRemoteThread, CreateThread, IsWow64Process, ResumeThread, WaitForSingleObject,
    CREATE_SUSPENDED, INFINITE, PROCESS_INFORMATION, STARTUPINFOW,
};

static SELF_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static CREATE_PROCESS_ORIG: AtomicUsize = AtomicUsize::new(0);
static CREATE_PROCESS_AS_USER_ORIG: AtomicUsize = AtomicUsize::new(0);
static CREATE_PROCESS_A_ORIG: AtomicUsize = AtomicUsize::new(0);
static CREATE_PROCESS_AS_USER_A_ORIG: AtomicUsize = AtomicUsize::new(0);
static PROPAGATION_INSTALLED: AtomicBool = AtomicBool::new(false);
static MODULE_HANDLE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
struct SendDetour {
    _detour: Detour,
}
unsafe impl Send for SendDetour {}
static DETOURS: OnceLock<std::sync::Mutex<Vec<SendDetour>>> = OnceLock::new();

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_ptr_to_string(ptr: *const u16) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0usize;
    unsafe {
        while len < 32768 && *ptr.add(len) != 0 {
            len += 1;
        }
        if len == 0 || len >= 32768 {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(
            ptr, len,
        )))
    }
}

fn self_path() -> Option<&'static Path> {
    SELF_PATH
        .get_or_init(|| {
            let mut buf = vec![0u16; 32768];
            let module = MODULE_HANDLE.load(Ordering::Acquire);
            if module.is_null() {
                return None;
            }
            let len =
                unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
            if len == 0 || len >= buf.len() {
                return None;
            }
            buf.truncate(len);
            let path = PathBuf::from(OsString::from_wide(&buf));
            path.is_file().then_some(path)
        })
        .as_deref()
}

fn child_is_32bit(process: *mut c_void) -> bool {
    let mut wow64: i32 = 0;
    let ok = unsafe { IsWow64Process(process, &mut wow64) };
    ok != 0 && wow64 != 0
}

fn inject_self(process: *mut c_void, path: &Path) -> bool {
    if child_is_32bit(process) {
        return false;
    }
    let mut wide_path: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide_path.push(0);
    let bytes = wide_path.len() * 2;
    let remote = unsafe {
        VirtualAllocEx(
            process,
            ptr::null(),
            bytes,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote.is_null() {
        return false;
    }
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            process,
            remote,
            wide_path.as_ptr() as *const c_void,
            bytes,
            &mut written,
        )
    };
    if ok == 0 || written != bytes {
        unsafe {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        }
        return false;
    }
    let kernel32 = unsafe { GetModuleHandleW(wide("kernel32.dll").as_ptr()) };
    let load_library = if kernel32.is_null() {
        None
    } else {
        unsafe { GetProcAddress(kernel32, c"LoadLibraryW".as_ptr().cast()) }
    };
    let mut injected = false;
    if let Some(load_library) = load_library {
        let start: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(load_library) };
        let thread = unsafe {
            CreateRemoteThread(
                process,
                ptr::null(),
                0,
                Some(start),
                remote,
                0,
                ptr::null_mut(),
            )
        };
        if !thread.is_null() {
            unsafe {
                WaitForSingleObject(thread, INFINITE);
                CloseHandle(thread);
            }
            injected = true;
        }
    }
    unsafe {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
    }
    injected
}

struct CreationCall {
    application: *const u16,
    command_line: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u16,
    startup_info: *const STARTUPINFOW,
    process_information: *mut PROCESS_INFORMATION,
}

type CreateProcessWLike = unsafe extern "system" fn(
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u16,
    *const STARTUPINFOW,
    *mut PROCESS_INFORMATION,
) -> i32;

unsafe fn spawn_and_propagate(call: CreationCall, original: usize) -> i32 {
    if original == 0 {
        return 0;
    }
    let Some(path) = self_path() else {
        let f: CreateProcessWLike = unsafe { std::mem::transmute(original) };
        return unsafe {
            f(
                call.application,
                call.command_line,
                call.process_attributes,
                call.thread_attributes,
                call.inherit_handles,
                call.creation_flags,
                call.environment,
                call.current_directory,
                call.startup_info,
                call.process_information,
            )
        };
    };
    let added_suspended =
        !call.process_information.is_null() && call.creation_flags & CREATE_SUSPENDED == 0;
    let flags = if added_suspended {
        call.creation_flags | CREATE_SUSPENDED
    } else {
        call.creation_flags
    };
    let f: CreateProcessWLike = unsafe { std::mem::transmute(original) };
    let ok = unsafe {
        f(
            call.application,
            call.command_line,
            call.process_attributes,
            call.thread_attributes,
            call.inherit_handles,
            flags,
            call.environment,
            call.current_directory,
            call.startup_info,
            call.process_information,
        )
    };
    if ok != 0 && !call.process_information.is_null() {
        let pi = unsafe { &*call.process_information };
        let injected = inject_self(pi.hProcess, path);
        // Keep diagnostics bounded and useful; this DLL is only loaded into
        // game processes.
        if !injected {
            let app = wide_ptr_to_string(call.application).unwrap_or_default();
            freebooter_eos::log(&format!(
                "EOS payload propagation skipped/failed for app={app:?} (32-bit or injection error)"
            ));
        }
        if added_suspended && !pi.hThread.is_null() {
            unsafe {
                ResumeThread(pi.hThread);
            }
        }
    }
    ok
}

unsafe extern "system" fn hk_create_process_w(
    application_name: *const u16,
    command_line: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u16,
    startup_info: *const STARTUPINFOW,
    process_information: *mut PROCESS_INFORMATION,
) -> i32 {
    let call = CreationCall {
        application: application_name,
        command_line,
        process_attributes,
        thread_attributes,
        inherit_handles,
        creation_flags,
        environment,
        current_directory,
        startup_info,
        process_information,
    };
    unsafe { spawn_and_propagate(call, CREATE_PROCESS_ORIG.load(Ordering::Acquire)) }
}

unsafe extern "system" fn hk_create_process_as_user_w(
    _token: *mut c_void,
    application_name: *const u16,
    command_line: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u16,
    startup_info: *const STARTUPINFOW,
    process_information: *mut PROCESS_INFORMATION,
) -> i32 {
    let original = CREATE_PROCESS_AS_USER_ORIG.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    let Some(path) = self_path() else {
        let raw: CreateProcessAsUserWFn = unsafe { std::mem::transmute(original) };
        return unsafe {
            raw(
                _token,
                application_name,
                command_line,
                process_attributes,
                thread_attributes,
                inherit_handles,
                creation_flags,
                environment,
                current_directory,
                startup_info,
                process_information,
            )
        };
    };
    let added_suspended = !process_information.is_null() && creation_flags & CREATE_SUSPENDED == 0;
    let flags = if added_suspended {
        creation_flags | CREATE_SUSPENDED
    } else {
        creation_flags
    };
    let raw: CreateProcessAsUserWFn = unsafe { std::mem::transmute(original) };
    let ok = unsafe {
        raw(
            _token,
            application_name,
            command_line,
            process_attributes,
            thread_attributes,
            inherit_handles,
            flags,
            environment,
            current_directory,
            startup_info,
            process_information,
        )
    };
    if ok != 0 && !process_information.is_null() {
        let pi = unsafe { &*process_information };
        let _ = inject_self(pi.hProcess, path);
        if added_suspended && !pi.hThread.is_null() {
            unsafe {
                ResumeThread(pi.hThread);
            }
        }
    }
    ok
}

type CreateProcessAsUserWFn = unsafe extern "system" fn(
    *mut c_void,
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u16,
    *const STARTUPINFOW,
    *mut PROCESS_INFORMATION,
) -> i32;

struct CreationCallA {
    application: *const u8,
    command_line: *mut u8,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u8,
    startup_info: *const c_void,
    process_information: *mut PROCESS_INFORMATION,
}

type CreateProcessAFn = unsafe extern "system" fn(
    *const u8,
    *mut u8,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u8,
    *const c_void,
    *mut PROCESS_INFORMATION,
) -> i32;

type CreateProcessAsUserAFn = unsafe extern "system" fn(
    *mut c_void,
    *const u8,
    *mut u8,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u8,
    *const c_void,
    *mut PROCESS_INFORMATION,
) -> i32;

unsafe fn spawn_and_propagate_a(call: CreationCallA, original: usize) -> i32 {
    if original == 0 {
        return 0;
    }
    let Some(path) = self_path() else {
        let f: CreateProcessAFn = unsafe { std::mem::transmute(original) };
        return unsafe {
            f(
                call.application,
                call.command_line,
                call.process_attributes,
                call.thread_attributes,
                call.inherit_handles,
                call.creation_flags,
                call.environment,
                call.current_directory,
                call.startup_info,
                call.process_information,
            )
        };
    };
    let added_suspended =
        !call.process_information.is_null() && call.creation_flags & CREATE_SUSPENDED == 0;
    let flags = if added_suspended {
        call.creation_flags | CREATE_SUSPENDED
    } else {
        call.creation_flags
    };
    let f: CreateProcessAFn = unsafe { std::mem::transmute(original) };
    let ok = unsafe {
        f(
            call.application,
            call.command_line,
            call.process_attributes,
            call.thread_attributes,
            call.inherit_handles,
            flags,
            call.environment,
            call.current_directory,
            call.startup_info,
            call.process_information,
        )
    };
    if ok != 0 && !call.process_information.is_null() {
        let pi = unsafe { &*call.process_information };
        let injected = inject_self(pi.hProcess, path);
        if !injected {
            freebooter_eos::log(
                "EOS payload propagation skipped/failed for ANSI CreateProcess target (32-bit or injection error)",
            );
        }
        if added_suspended && !pi.hThread.is_null() {
            unsafe {
                ResumeThread(pi.hThread);
            }
        }
    }
    ok
}

unsafe extern "system" fn hk_create_process_a(
    application_name: *const u8,
    command_line: *mut u8,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u8,
    startup_info: *const c_void,
    process_information: *mut PROCESS_INFORMATION,
) -> i32 {
    let call = CreationCallA {
        application: application_name,
        command_line,
        process_attributes,
        thread_attributes,
        inherit_handles,
        creation_flags,
        environment,
        current_directory,
        startup_info,
        process_information,
    };
    unsafe { spawn_and_propagate_a(call, CREATE_PROCESS_A_ORIG.load(Ordering::Acquire)) }
}

unsafe extern "system" fn hk_create_process_as_user_a(
    token: *mut c_void,
    application_name: *const u8,
    command_line: *mut u8,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u8,
    startup_info: *const c_void,
    process_information: *mut PROCESS_INFORMATION,
) -> i32 {
    let original = CREATE_PROCESS_AS_USER_A_ORIG.load(Ordering::Acquire);
    if original == 0 {
        return 0;
    }
    let Some(path) = self_path() else {
        let raw: CreateProcessAsUserAFn = unsafe { std::mem::transmute(original) };
        return unsafe {
            raw(
                token,
                application_name,
                command_line,
                process_attributes,
                thread_attributes,
                inherit_handles,
                creation_flags,
                environment,
                current_directory,
                startup_info,
                process_information,
            )
        };
    };
    let added_suspended = !process_information.is_null() && creation_flags & CREATE_SUSPENDED == 0;
    let flags = if added_suspended {
        creation_flags | CREATE_SUSPENDED
    } else {
        creation_flags
    };
    let raw: CreateProcessAsUserAFn = unsafe { std::mem::transmute(original) };
    let ok = unsafe {
        raw(
            token,
            application_name,
            command_line,
            process_attributes,
            thread_attributes,
            inherit_handles,
            flags,
            environment,
            current_directory,
            startup_info,
            process_information,
        )
    };
    if ok != 0 && !process_information.is_null() {
        let pi = unsafe { &*process_information };
        let _ = inject_self(pi.hProcess, path);
        if added_suspended && !pi.hThread.is_null() {
            unsafe {
                ResumeThread(pi.hThread);
            }
        }
    }
    ok
}

fn install_propagation() {
    if PROPAGATION_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let kernel32 = unsafe { GetModuleHandleW(wide("kernel32.dll").as_ptr()) };
    if kernel32.is_null() {
        PROPAGATION_INSTALLED.store(false, Ordering::Release);
        return;
    }
    let mut installed = 0usize;
    let create_w = unsafe { GetProcAddress(kernel32, c"CreateProcessW".as_ptr().cast()) };
    if let Some(target) = create_w {
        match unsafe { Detour::install(target as usize, hk_create_process_w as *const () as usize) }
        {
            Ok(detour) => {
                CREATE_PROCESS_ORIG.store(detour.trampoline_addr(), Ordering::Release);
                DETOURS
                    .get_or_init(|| std::sync::Mutex::new(Vec::new()))
                    .lock()
                    .map(|mut hooks| hooks.push(SendDetour { _detour: detour }))
                    .ok();
                installed += 1;
            }
            Err(err) => {
                freebooter_eos::log(&format!("CreateProcessW propagation hook failed: {err}"))
            }
        }
    }
    let create_as_user =
        unsafe { GetProcAddress(kernel32, c"CreateProcessAsUserW".as_ptr().cast()) };
    if let Some(target) = create_as_user {
        match unsafe {
            Detour::install(
                target as usize,
                hk_create_process_as_user_w as *const () as usize,
            )
        } {
            Ok(detour) => {
                CREATE_PROCESS_AS_USER_ORIG.store(detour.trampoline_addr(), Ordering::Release);
                DETOURS
                    .get_or_init(|| std::sync::Mutex::new(Vec::new()))
                    .lock()
                    .map(|mut hooks| hooks.push(SendDetour { _detour: detour }))
                    .ok();
                installed += 1;
            }
            Err(err) => freebooter_eos::log(&format!(
                "CreateProcessAsUserW propagation hook failed: {err}"
            )),
        }
    }
    let create_a = unsafe { GetProcAddress(kernel32, c"CreateProcessA".as_ptr().cast()) };
    if let Some(target) = create_a {
        match unsafe { Detour::install(target as usize, hk_create_process_a as *const () as usize) }
        {
            Ok(detour) => {
                CREATE_PROCESS_A_ORIG.store(detour.trampoline_addr(), Ordering::Release);
                DETOURS
                    .get_or_init(|| std::sync::Mutex::new(Vec::new()))
                    .lock()
                    .map(|mut hooks| hooks.push(SendDetour { _detour: detour }))
                    .ok();
                installed += 1;
            }
            Err(err) => {
                freebooter_eos::log(&format!("CreateProcessA propagation hook failed: {err}"))
            }
        }
    }
    let create_as_user_a =
        unsafe { GetProcAddress(kernel32, c"CreateProcessAsUserA".as_ptr().cast()) };
    if let Some(target) = create_as_user_a {
        match unsafe {
            Detour::install(
                target as usize,
                hk_create_process_as_user_a as *const () as usize,
            )
        } {
            Ok(detour) => {
                CREATE_PROCESS_AS_USER_A_ORIG.store(detour.trampoline_addr(), Ordering::Release);
                DETOURS
                    .get_or_init(|| std::sync::Mutex::new(Vec::new()))
                    .lock()
                    .map(|mut hooks| hooks.push(SendDetour { _detour: detour }))
                    .ok();
                installed += 1;
            }
            Err(err) => freebooter_eos::log(&format!(
                "CreateProcessAsUserA propagation hook failed: {err}"
            )),
        }
    }
    freebooter_eos::log(&format!(
        "EOS payload propagation hooks installed={installed} self={:?}",
        self_path()
    ));
}

unsafe extern "system" fn worker(_param: *mut c_void) -> u32 {
    install_propagation();
    freebooter_eos::start();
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
    if reason == DLL_PROCESS_ATTACH {
        MODULE_HANDLE.store(module, Ordering::Release);
        unsafe {
            DisableThreadLibraryCalls(module);
            let _ = CreateThread(
                std::ptr::null(),
                0,
                Some(worker),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
            );
        }
    }
    TRUE
}
