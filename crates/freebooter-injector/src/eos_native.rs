use std::ffi::{c_char, c_void, CStr, CString};
use std::fs::{read_to_string, OpenOptions};
use std::io::Write;
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use crate::detour::Detour;
use parking_lot::Mutex;

type EosResult = i32;
type EosHandle = *mut c_void;
type EosCallback = Option<unsafe extern "win64" fn(*const c_void)>;

const EOS_SUCCESS: EosResult = 0;
const EOS_UNEXPECTED_ERROR: EosResult = 1;
const EOS_INVALID_USER: EosResult = 3;
const EOS_DUPLICATE_NOT_ALLOWED: EosResult = 24;
const EOS_CONNECT_EXTERNAL_TOKEN_VALIDATION_FAILED: EosResult = 7000;
const EOS_AUTH_LOGIN_API_LATEST: i32 = 3;
const EOS_AUTH_CREDENTIALS_API_LATEST: i32 = 4;
const EOS_AUTH_COPY_ID_TOKEN_API_LATEST: i32 = 1;
const EOS_CONNECT_LOGIN_API_LATEST: i32 = 2;
const EOS_CONNECT_CREDENTIALS_API_LATEST: i32 = 1;
const EOS_CONNECT_CREATE_USER_API_LATEST: i32 = 1;
const EOS_CONNECT_CREATE_DEVICE_ID_API_LATEST: i32 = 1;
const EOS_CONNECT_USER_LOGIN_INFO_API_LATEST: i32 = 2;
const EOS_AS_BASIC_PROFILE: i32 = 0x1;
const EOS_LCT_ACCOUNT_PORTAL: i32 = 6;
const EOS_LCT_EXTERNAL_AUTH: i32 = 7;
const EOS_ECT_DEVICEID_ACCESS_TOKEN: i32 = 10;
const EOS_ECT_EPIC_ID_TOKEN: i32 = 16;
const EOS_ECT_STEAM_SESSION_TICKET: i32 = 18;
const EOS_LS_LOGGED_IN: i32 = 2;
const EOS_TRUE: i32 = 1;
const SYNTHETIC_PRODUCT_USER_ID_STRING: &[u8] = b"0002a5fb000000000000000000000001";
const DEVICE_ID_MODEL: &[u8] = b"steam-freebooter\0";
const DEVICE_ID_DISPLAY_NAME: &[u8] = b"steam-freebooter\0";

static STARTED: AtomicBool = AtomicBool::new(false);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static AUTH_FALLBACK_STARTED: AtomicBool = AtomicBool::new(false);
static SYNTHETIC_CONNECT_LOGGED_IN: AtomicBool = AtomicBool::new(false);
static AUTH_FALLBACK_ID: AtomicU32 = AtomicU32::new(0);
static TICK_COUNT: AtomicU32 = AtomicU32::new(0);
static PRODUCT_USER_ID_TO_STRING_LOG_COUNT: AtomicU32 = AtomicU32::new(0);

static EOS_GET_VERSION_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_INITIALIZE_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PLATFORM_CREATE_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_SHUTDOWN_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PLATFORM_GET_AUTH_INTERFACE: AtomicUsize = AtomicUsize::new(0);
static EOS_PLATFORM_TICK_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PLATFORM_GET_DESKTOP_CROSSPLAY_STATUS_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_AUTH_LOGIN_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_AUTH_COPY_ID_TOKEN: AtomicUsize = AtomicUsize::new(0);
static EOS_AUTH_ID_TOKEN_RELEASE: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_LOGIN_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_CREATE_USER_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_CREATE_DEVICE_ID: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_GET_LOGGED_IN_USER_BY_INDEX_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_GET_LOGGED_IN_USERS_COUNT_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_CONNECT_GET_LOGIN_STATUS_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PRODUCT_USER_ID_FROM_STRING_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PRODUCT_USER_ID_IS_VALID_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_PRODUCT_USER_ID_TO_STRING_ORIG: AtomicUsize = AtomicUsize::new(0);
static EOS_ERESULT_TO_STRING: AtomicUsize = AtomicUsize::new(0);

static PLATFORM: OnceLock<usize> = OnceLock::new();
static DETOURS: OnceLock<Mutex<Vec<Detour>>> = OnceLock::new();
static PENDING_DEVICE_ID_FALLBACK: OnceLock<Mutex<Option<Box<DeviceIdFallbackRequest>>>> =
    OnceLock::new();
static ACTIVE_DEVICE_ID_FALLBACK: OnceLock<Mutex<Option<ActiveDeviceIdFallback>>> = OnceLock::new();
static PENDING_AUTH_FALLBACK: OnceLock<Mutex<Option<Box<AuthFallbackRequest>>>> = OnceLock::new();
static ACTIVE_AUTH_FALLBACK: OnceLock<Mutex<Option<ActiveAuthFallback>>> = OnceLock::new();

#[repr(C)]
struct CallbackState {
    name: &'static str,
    client_data: *mut c_void,
    callback: EosCallback,
    connect_handle: EosHandle,
    connect_credentials_type: i32,
}

#[repr(C)]
struct CallbackInfoPrefix {
    result_code: EosResult,
    client_data: *mut c_void,
}

#[repr(C)]
struct SyntheticAuthCredentials {
    api_version: i32,
    id: *const c_char,
    token: *const c_char,
    credential_type: i32,
    system_auth_credentials_options: *mut c_void,
    external_type: i32,
}

#[repr(C)]
struct SyntheticAuthLoginOptions {
    api_version: i32,
    credentials: *const SyntheticAuthCredentials,
    scope_flags: i32,
    login_flags: u64,
}

#[repr(C)]
struct AuthCopyIdTokenOptions {
    api_version: i32,
    account_id: EosHandle,
}

#[repr(C)]
struct AuthIdToken {
    api_version: i32,
    account_id: EosHandle,
    json_web_token: *const c_char,
}

#[repr(C)]
struct SyntheticConnectCredentials {
    api_version: i32,
    token: *const c_char,
    r#type: i32,
}

#[repr(C)]
struct SyntheticConnectLoginOptions {
    api_version: i32,
    credentials: *const SyntheticConnectCredentials,
    user_login_info: *const c_void,
}

#[repr(C)]
struct SyntheticConnectUserLoginInfo {
    api_version: i32,
    display_name: *const c_char,
    nsa_id_token: *const c_char,
}

#[repr(C)]
struct DesktopCrossplayStatusOptions {
    api_version: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ConnectLoginCallbackInfo {
    result_code: EosResult,
    client_data: *mut c_void,
    local_user_id: EosHandle,
    continuance_token: *mut c_void,
}

#[repr(C)]
struct AuthLoginCallbackInfo {
    result_code: EosResult,
    client_data: *mut c_void,
    local_user_id: EosHandle,
    pin_grant_info: *const c_void,
    continuance_token: *mut c_void,
    account_feature_restricted_info: *const c_void,
    selected_account_id: EosHandle,
}

#[derive(Clone, Copy)]
struct ConnectAuthFallbackState {
    id: u32,
    connect_handle: EosHandle,
    original_client_data: *mut c_void,
    original_callback: EosCallback,
    failure_info: ConnectLoginCallbackInfo,
}

struct AuthFallbackRequest {
    state: ConnectAuthFallbackState,
    auth_handle: EosHandle,
    credentials: SyntheticAuthCredentials,
    options: SyntheticAuthLoginOptions,
}

struct ConnectRetryRequest {
    state: ConnectAuthFallbackState,
    id_token: *mut AuthIdToken,
    credentials: SyntheticConnectCredentials,
    options: SyntheticConnectLoginOptions,
}

#[repr(C)]
#[allow(dead_code)]
struct CreateDeviceIdOptions {
    api_version: i32,
    device_model: *const c_char,
}

struct DeviceIdFallbackRequest {
    state: ConnectAuthFallbackState,
    options: CreateDeviceIdOptions,
}

struct DeviceIdConnectRetryRequest {
    state: ConnectAuthFallbackState,
    credentials: SyntheticConnectCredentials,
    user_login_info: SyntheticConnectUserLoginInfo,
    options: SyntheticConnectLoginOptions,
}

#[repr(C)]
#[allow(dead_code)]
struct CreateUserOptions {
    api_version: i32,
    continuance_token: *mut c_void,
}

struct DeviceIdCreateUserRequest {
    state: ConnectAuthFallbackState,
    options: CreateUserOptions,
}

#[derive(Clone, Copy)]
struct ActiveAuthFallback {
    state: ConnectAuthFallbackState,
    start_tick: u32,
}

#[derive(Clone, Copy)]
struct ActiveDeviceIdFallback {
    state: ConnectAuthFallbackState,
    start_tick: u32,
}

unsafe impl Send for ConnectAuthFallbackState {}
unsafe impl Send for AuthFallbackRequest {}
unsafe impl Send for DeviceIdFallbackRequest {}
unsafe impl Send for DeviceIdConnectRetryRequest {}
unsafe impl Send for DeviceIdCreateUserRequest {}
unsafe impl Send for ActiveAuthFallback {}
unsafe impl Send for ActiveDeviceIdFallback {}

#[derive(Clone, Debug)]
struct ModuleMapping {
    base: usize,
    end: usize,
    path: String,
}

#[derive(Debug, Clone, Copy)]
struct AuthLoginLayout {
    credentials: usize,
    scope_flags: usize,
    login_flags: Option<usize>,
    size: usize,
}

#[derive(Debug, Clone, Copy)]
struct AuthCredentialsLayout {
    id: usize,
    token: usize,
    credential_type: usize,
    system_auth_credentials_options: usize,
    external_type: usize,
    size: usize,
}

pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    log_line("native EOS hook monitor starting");
    log_launch_env();
    std::thread::Builder::new()
        .name("sf-eos-native".to_string())
        .spawn(|| {
            for _ in 0..6000 {
                if INSTALLED.load(Ordering::Acquire) {
                    return;
                }
                match find_eos_module() {
                    Some(module) => {
                        log_line(&format!(
                            "found EOS module base={:#x} end={:#x} path={}",
                            module.base, module.end, module.path
                        ));
                        match unsafe { install_hooks(&module) } {
                            Ok(()) => {
                                INSTALLED.store(true, Ordering::Release);
                                log_line("native EOS hooks installed");
                                return;
                            }
                            Err(e) => log_line(&format!("native EOS hook install failed: {e}")),
                        }
                    }
                    None => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
            log_line("native EOS hook monitor stopped without seeing EOSSDK-Win64-Shipping.dll");
        })
        .ok();
}

fn log_launch_env() {
    let get = |key: &str| std::env::var(key).unwrap_or_else(|_| "<unset>".to_string());
    log_line(&format!(
        "launch env SF_EPIC_FIX_APP_ID={} STEAM_COMPAT_APP_ID={} SteamAppId={} STEAMAPPID={} SteamGameId={} SteamOverlayGameId={} STEAM_COMPAT_DATA_PATH={}",
        get("SF_EPIC_FIX_APP_ID"),
        get("STEAM_COMPAT_APP_ID"),
        get("SteamAppId"),
        get("STEAMAPPID"),
        get("SteamGameId"),
        get("SteamOverlayGameId"),
        get("STEAM_COMPAT_DATA_PATH"),
    ));
}

unsafe fn install_hooks(module: &ModuleMapping) -> Result<(), String> {
    let exports = PeExports::parse(module.base)?;
    if let Some(addr) = exports.find("EOS_EResult_ToString") {
        EOS_ERESULT_TO_STRING.store(addr, Ordering::Release);
    }

    install_export(
        &exports,
        "EOS_GetVersion",
        hk_eos_get_version as *const () as usize,
        &EOS_GET_VERSION_ORIG,
    );
    install_export(
        &exports,
        "EOS_Initialize",
        hk_eos_initialize as *const () as usize,
        &EOS_INITIALIZE_ORIG,
    );
    install_export(
        &exports,
        "EOS_Platform_Create",
        hk_eos_platform_create as *const () as usize,
        &EOS_PLATFORM_CREATE_ORIG,
    );
    install_export(
        &exports,
        "EOS_Shutdown",
        hk_eos_shutdown as *const () as usize,
        &EOS_SHUTDOWN_ORIG,
    );
    if let Some(addr) = exports.find("EOS_Platform_GetAuthInterface") {
        EOS_PLATFORM_GET_AUTH_INTERFACE.store(addr, Ordering::Release);
    } else {
        log_line("native EOS export missing: EOS_Platform_GetAuthInterface");
    }
    install_export(
        &exports,
        "EOS_Platform_Tick",
        hk_eos_platform_tick as *const () as usize,
        &EOS_PLATFORM_TICK_ORIG,
    );
    install_export(
        &exports,
        "EOS_Platform_GetDesktopCrossplayStatus",
        hk_eos_platform_get_desktop_crossplay_status as *const () as usize,
        &EOS_PLATFORM_GET_DESKTOP_CROSSPLAY_STATUS_ORIG,
    );
    install_export(
        &exports,
        "EOS_Auth_Login",
        hk_eos_auth_login as *const () as usize,
        &EOS_AUTH_LOGIN_ORIG,
    );
    if let Some(addr) = exports.find("EOS_Auth_CopyIdToken") {
        EOS_AUTH_COPY_ID_TOKEN.store(addr, Ordering::Release);
    } else {
        log_line("native EOS export missing: EOS_Auth_CopyIdToken");
    }
    if let Some(addr) = exports.find("EOS_Auth_IdToken_Release") {
        EOS_AUTH_ID_TOKEN_RELEASE.store(addr, Ordering::Release);
    } else {
        log_line("native EOS export missing: EOS_Auth_IdToken_Release");
    }
    install_export(
        &exports,
        "EOS_Connect_Login",
        hk_eos_connect_login as *const () as usize,
        &EOS_CONNECT_LOGIN_ORIG,
    );
    install_export(
        &exports,
        "EOS_Connect_CreateUser",
        hk_eos_connect_create_user as *const () as usize,
        &EOS_CONNECT_CREATE_USER_ORIG,
    );
    if let Some(addr) = exports.find("EOS_Connect_CreateDeviceId") {
        EOS_CONNECT_CREATE_DEVICE_ID.store(addr, Ordering::Release);
    } else {
        log_line("native EOS export missing: EOS_Connect_CreateDeviceId");
    }
    install_export(
        &exports,
        "EOS_Connect_GetLoggedInUserByIndex",
        hk_eos_connect_get_logged_in_user_by_index as *const () as usize,
        &EOS_CONNECT_GET_LOGGED_IN_USER_BY_INDEX_ORIG,
    );
    install_export(
        &exports,
        "EOS_Connect_GetLoggedInUsersCount",
        hk_eos_connect_get_logged_in_users_count as *const () as usize,
        &EOS_CONNECT_GET_LOGGED_IN_USERS_COUNT_ORIG,
    );
    install_export(
        &exports,
        "EOS_Connect_GetLoginStatus",
        hk_eos_connect_get_login_status as *const () as usize,
        &EOS_CONNECT_GET_LOGIN_STATUS_ORIG,
    );
    install_export(
        &exports,
        "EOS_ProductUserId_FromString",
        hk_eos_product_user_id_from_string as *const () as usize,
        &EOS_PRODUCT_USER_ID_FROM_STRING_ORIG,
    );
    install_export(
        &exports,
        "EOS_ProductUserId_IsValid",
        hk_eos_product_user_id_is_valid as *const () as usize,
        &EOS_PRODUCT_USER_ID_IS_VALID_ORIG,
    );
    install_export(
        &exports,
        "EOS_ProductUserId_ToString",
        hk_eos_product_user_id_to_string as *const () as usize,
        &EOS_PRODUCT_USER_ID_TO_STRING_ORIG,
    );

    Ok(())
}

unsafe fn install_export(
    exports: &PeExports,
    name: &'static str,
    replacement: usize,
    original: &AtomicUsize,
) {
    let Some(target) = exports.find(name) else {
        log_line(&format!("native EOS export missing: {name}"));
        return;
    };
    match Detour::install(target, replacement) {
        Ok(detour) => {
            original.store(detour.trampoline_addr(), Ordering::Release);
            DETOURS
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .push(detour);
            log_line(&format!("hooked {name} at {target:#x}"));
        }
        Err(e) => log_line(&format!("failed hooking {name} at {target:#x}: {e}")),
    }
}

unsafe extern "win64" fn hk_eos_get_version() -> *const c_char {
    log_line("EOS_GetVersion");
    let Some(f) = original::<unsafe extern "win64" fn() -> *const c_char>(&EOS_GET_VERSION_ORIG)
    else {
        return b"unknown\0".as_ptr() as *const c_char;
    };
    f()
}

unsafe extern "win64" fn hk_eos_initialize(options: *const c_void) -> EosResult {
    log_line(&format!("EOS_Initialize options={options:p}"));
    let Some(f) =
        original::<unsafe extern "win64" fn(*const c_void) -> EosResult>(&EOS_INITIALIZE_ORIG)
    else {
        return EOS_UNEXPECTED_ERROR;
    };
    f(options)
}

unsafe extern "win64" fn hk_eos_platform_create(options: *const c_void) -> EosHandle {
    log_line(&format!("EOS_Platform_Create options={options:p}"));
    let Some(f) =
        original::<unsafe extern "win64" fn(*const c_void) -> EosHandle>(&EOS_PLATFORM_CREATE_ORIG)
    else {
        return null_mut();
    };
    let platform = f(options);
    remember_platform_handle(platform, "EOS_Platform_Create");
    log_line(&format!("EOS_Platform_Create result={platform:p}"));
    log_desktop_crossplay_status(platform);
    platform
}

unsafe extern "win64" fn hk_eos_shutdown() -> EosResult {
    log_line("EOS_Shutdown");
    let Some(f) = original::<unsafe extern "win64" fn() -> EosResult>(&EOS_SHUTDOWN_ORIG) else {
        return EOS_SUCCESS;
    };
    f()
}

unsafe extern "win64" fn hk_eos_platform_tick(handle: EosHandle) {
    remember_platform_handle(handle, "EOS_Platform_Tick");
    let count = TICK_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
    if count <= 5 || count % 300 == 0 {
        log_line(&format!(
            "EOS_Platform_Tick handle={handle:p} count={count}"
        ));
    }
    let Some(f) = original::<unsafe extern "win64" fn(EosHandle)>(&EOS_PLATFORM_TICK_ORIG) else {
        return;
    };
    f(handle);
    process_pending_device_id_fallback(count);
    process_device_id_fallback_timeout(count);
    process_pending_account_portal_fallback(count);
    process_account_portal_fallback_timeout(count);
}

unsafe extern "win64" fn hk_eos_platform_get_desktop_crossplay_status(
    handle: EosHandle,
    options: *const c_void,
    out_desktop_crossplay_status_info: *mut c_void,
) -> EosResult {
    let Some(f) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void) -> EosResult,
    >(&EOS_PLATFORM_GET_DESKTOP_CROSSPLAY_STATUS_ORIG) else {
        return EOS_UNEXPECTED_ERROR;
    };
    let result = f(handle, options, out_desktop_crossplay_status_info);
    log_line(&format!(
        "EOS_Platform_GetDesktopCrossplayStatus handle={handle:p} options={options:p} out={out_desktop_crossplay_status_info:p} result={} ({})",
        result,
        result_name(result)
    ));
    log_crossplay_info(out_desktop_crossplay_status_info);
    result
}

unsafe extern "win64" fn hk_eos_auth_login(
    handle: EosHandle,
    options: *const c_void,
    client_data: *mut c_void,
    callback: EosCallback,
) {
    log_line(&format!(
        "EOS_Auth_Login handle={handle:p} options={options:p} client_data={client_data:p} callback={:p}",
        callback
            .map(|cb| cb as *const c_void)
            .unwrap_or(std::ptr::null())
    ));
    log_auth_login_options(options);
    let Some(f) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_AUTH_LOGIN_ORIG) else {
        return;
    };
    let call_options = if force_account_portal_enabled() {
        let patched_options = force_account_portal_options(options);
        if patched_options.is_null() {
            options
        } else {
            patched_options as *const c_void
        }
    } else {
        options
    };
    f(
        handle,
        call_options,
        wrap_callback_state("EOS_Auth_Login", client_data, callback, null_mut(), 0),
        Some(logged_callback),
    );
}

unsafe extern "win64" fn hk_eos_connect_login(
    handle: EosHandle,
    options: *const c_void,
    client_data: *mut c_void,
    callback: EosCallback,
) {
    log_line(&format!(
        "EOS_Connect_Login handle={handle:p} options={options:p} client_data={client_data:p} callback={:p}",
        callback
            .map(|cb| cb as *const c_void)
            .unwrap_or(std::ptr::null())
    ));
    log_connect_login_options(options);
    let connect_credentials_type = connect_login_credentials_type(options);
    let Some(f) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_CONNECT_LOGIN_ORIG) else {
        return;
    };
    f(
        handle,
        options,
        wrap_callback_state(
            "EOS_Connect_Login",
            client_data,
            callback,
            handle,
            connect_credentials_type,
        ),
        Some(logged_callback),
    );
}

unsafe extern "win64" fn hk_eos_connect_create_user(
    handle: EosHandle,
    options: *const c_void,
    client_data: *mut c_void,
    callback: EosCallback,
) {
    log_line(&format!(
        "EOS_Connect_CreateUser handle={handle:p} options={options:p} client_data={client_data:p} callback={:p}",
        callback
            .map(|cb| cb as *const c_void)
            .unwrap_or(std::ptr::null())
    ));
    let Some(f) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_CONNECT_CREATE_USER_ORIG) else {
        return;
    };
    f(
        handle,
        options,
        wrap_callback_state(
            "EOS_Connect_CreateUser",
            client_data,
            callback,
            null_mut(),
            0,
        ),
        Some(logged_callback),
    );
}

unsafe extern "win64" fn hk_eos_connect_get_logged_in_user_by_index(
    handle: EosHandle,
    index: i32,
) -> EosHandle {
    if SYNTHETIC_CONNECT_LOGGED_IN.load(Ordering::Acquire) && index == 0 {
        let user_id = synthetic_product_user_id();
        log_line(&format!(
            "EOS_Connect_GetLoggedInUserByIndex synthetic handle={handle:p} index={index} user_id={user_id:p}"
        ));
        return user_id;
    }

    let Some(f) = original::<unsafe extern "win64" fn(EosHandle, i32) -> EosHandle>(
        &EOS_CONNECT_GET_LOGGED_IN_USER_BY_INDEX_ORIG,
    ) else {
        return null_mut();
    };
    f(handle, index)
}

unsafe extern "win64" fn hk_eos_connect_get_logged_in_users_count(handle: EosHandle) -> i32 {
    let original_count = original::<unsafe extern "win64" fn(EosHandle) -> i32>(
        &EOS_CONNECT_GET_LOGGED_IN_USERS_COUNT_ORIG,
    )
    .map(|f| f(handle))
    .unwrap_or(0);
    if SYNTHETIC_CONNECT_LOGGED_IN.load(Ordering::Acquire) && original_count < 1 {
        log_line(&format!(
            "EOS_Connect_GetLoggedInUsersCount synthetic handle={handle:p} original_count={original_count}"
        ));
        return 1;
    }
    original_count
}

unsafe extern "win64" fn hk_eos_connect_get_login_status(
    handle: EosHandle,
    local_user_id: EosHandle,
) -> i32 {
    if SYNTHETIC_CONNECT_LOGGED_IN.load(Ordering::Acquire)
        && is_synthetic_product_user_id(local_user_id)
    {
        log_line(&format!(
            "EOS_Connect_GetLoginStatus synthetic handle={handle:p} user_id={local_user_id:p}"
        ));
        return EOS_LS_LOGGED_IN;
    }

    let Some(f) = original::<unsafe extern "win64" fn(EosHandle, EosHandle) -> i32>(
        &EOS_CONNECT_GET_LOGIN_STATUS_ORIG,
    ) else {
        return 0;
    };
    f(handle, local_user_id)
}

unsafe extern "win64" fn hk_eos_product_user_id_from_string(value: *const c_char) -> EosHandle {
    if cstr_eq(value, SYNTHETIC_PRODUCT_USER_ID_STRING) {
        return synthetic_product_user_id();
    }

    let Some(f) = original::<unsafe extern "win64" fn(*const c_char) -> EosHandle>(
        &EOS_PRODUCT_USER_ID_FROM_STRING_ORIG,
    ) else {
        return null_mut();
    };
    f(value)
}

unsafe extern "win64" fn hk_eos_product_user_id_is_valid(product_user_id: EosHandle) -> i32 {
    if is_synthetic_product_user_id(product_user_id) {
        return EOS_TRUE;
    }

    let Some(f) =
        original::<unsafe extern "win64" fn(EosHandle) -> i32>(&EOS_PRODUCT_USER_ID_IS_VALID_ORIG)
    else {
        return 0;
    };
    f(product_user_id)
}

unsafe extern "win64" fn hk_eos_product_user_id_to_string(
    product_user_id: EosHandle,
    out_buffer: *mut c_char,
    in_out_buffer_length: *mut i32,
) -> EosResult {
    if !is_synthetic_product_user_id(product_user_id) {
        let Some(f) = original::<
            unsafe extern "win64" fn(EosHandle, *mut c_char, *mut i32) -> EosResult,
        >(&EOS_PRODUCT_USER_ID_TO_STRING_ORIG) else {
            return EOS_UNEXPECTED_ERROR;
        };
        let result = f(product_user_id, out_buffer, in_out_buffer_length);
        let log_count = PRODUCT_USER_ID_TO_STRING_LOG_COUNT.fetch_add(1, Ordering::Relaxed);
        if log_count < 16 {
            if result == EOS_SUCCESS && !out_buffer.is_null() {
                let value = CStr::from_ptr(out_buffer).to_string_lossy();
                log_line(&format!(
                    "EOS_ProductUserId_ToString real user_id={product_user_id:p} result={} ({}) value={value}",
                    result,
                    result_name(result)
                ));
            } else {
                log_line(&format!(
                    "EOS_ProductUserId_ToString real user_id={product_user_id:p} result={} ({}) out_buffer={out_buffer:p} length={}",
                    result,
                    result_name(result),
                    read_buffer_length(in_out_buffer_length)
                ));
            }
        } else if log_count == 16 {
            log_line("EOS_ProductUserId_ToString real logging suppressed after 16 calls");
        }
        return result;
    }

    if out_buffer.is_null() || in_out_buffer_length.is_null() {
        return EOS_UNEXPECTED_ERROR;
    }

    let string = SYNTHETIC_PRODUCT_USER_ID_STRING;
    let needed = string.len() + 1;
    let capacity = (*in_out_buffer_length).max(0) as usize;
    if capacity == 0 {
        *in_out_buffer_length = needed as i32;
        return EOS_UNEXPECTED_ERROR;
    }

    let bytes_to_copy = needed.min(capacity);
    std::ptr::copy_nonoverlapping(string.as_ptr(), out_buffer as *mut u8, bytes_to_copy - 1);
    *(out_buffer as *mut u8).add(bytes_to_copy - 1) = 0;
    *in_out_buffer_length = needed as i32;
    EOS_SUCCESS
}

unsafe extern "win64" fn logged_callback(info: *const c_void) {
    if info.is_null() {
        log_line("EOS callback info=null");
        return;
    }

    let prefix = &*(info as *const CallbackInfoPrefix);
    let state_ptr = prefix.client_data as *mut CallbackState;
    if state_ptr.is_null() {
        log_line(&format!(
            "EOS callback result={} client_data=null",
            prefix.result_code
        ));
        return;
    }

    let state = Box::from_raw(state_ptr);
    log_line(&format!(
        "{} callback result={} ({}) original_client_data={:p}",
        state.name,
        prefix.result_code,
        result_name(prefix.result_code),
        state.client_data
    ));

    if state.name == "EOS_Connect_Login" {
        let connect_info = &*(info as *const ConnectLoginCallbackInfo);
        log_line(&format!(
            "EOS_Connect_Login callback details local_user_id={:p} continuance_token={:p}",
            connect_info.local_user_id, connect_info.continuance_token
        ));
    }

    if state.name == "EOS_Connect_Login"
        && prefix.result_code == EOS_CONNECT_EXTERNAL_TOKEN_VALIDATION_FAILED
        && state.connect_credentials_type == EOS_ECT_STEAM_SESSION_TICKET
        && maybe_start_device_id_connect_retry(&state, info)
    {
        return;
    }

    if state.name == "EOS_Connect_Login"
        && prefix.result_code == EOS_CONNECT_EXTERNAL_TOKEN_VALIDATION_FAILED
        && state.connect_credentials_type == EOS_ECT_STEAM_SESSION_TICKET
        && maybe_start_account_portal_connect_retry(&state, info)
    {
        return;
    }

    if let Some(callback) = state.callback {
        (*(info as *mut CallbackInfoPrefix)).client_data = state.client_data;
        callback(info);
    }
}

fn wrap_callback_state(
    name: &'static str,
    client_data: *mut c_void,
    callback: EosCallback,
    connect_handle: EosHandle,
    connect_credentials_type: i32,
) -> *mut c_void {
    Box::into_raw(Box::new(CallbackState {
        name,
        client_data,
        callback,
        connect_handle,
        connect_credentials_type,
    })) as *mut c_void
}

fn remember_platform_handle(handle: EosHandle, source: &str) {
    if handle.is_null() {
        return;
    }
    if PLATFORM.set(handle as usize).is_ok() {
        log_line(&format!(
            "remembered EOS platform handle from {source}: {handle:p}"
        ));
    }
}

fn maybe_start_device_id_connect_retry(state: &CallbackState, info: *const c_void) -> bool {
    if !device_id_fallback_enabled() {
        log_line("Connect Steam ticket failed; Device ID fallback disabled");
        return false;
    }

    let connect_info = unsafe { &*(info as *const ConnectLoginCallbackInfo) };
    if !connect_info.continuance_token.is_null() {
        log_line(
            "Connect Steam ticket failed with continuance token; preserving original EOS flow",
        );
        return false;
    }

    let fallback_id = AUTH_FALLBACK_ID.fetch_add(1, Ordering::Relaxed) + 1;
    let fallback_state = ConnectAuthFallbackState {
        id: fallback_id,
        connect_handle: state.connect_handle,
        original_client_data: state.client_data,
        original_callback: state.callback,
        failure_info: ConnectLoginCallbackInfo {
            result_code: connect_info.result_code,
            client_data: state.client_data,
            local_user_id: connect_info.local_user_id,
            continuance_token: connect_info.continuance_token,
        },
    };

    if fallback_state.connect_handle.is_null() {
        log_line("Connect Steam ticket failed; Device ID fallback skipped: null connect handle");
        return false;
    }
    if EOS_CONNECT_CREATE_DEVICE_ID.load(Ordering::Acquire) == 0 {
        log_line("Connect Steam ticket failed; Device ID fallback skipped: EOS_Connect_CreateDeviceId unavailable");
        return false;
    }
    if EOS_CONNECT_LOGIN_ORIG.load(Ordering::Acquire) == 0 {
        log_line(
            "Connect Steam ticket failed; Device ID fallback skipped: EOS_Connect_Login unavailable",
        );
        return false;
    }

    let mut pending = PENDING_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock();
    if pending.is_some()
        || ACTIVE_DEVICE_ID_FALLBACK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .is_some()
    {
        log_line("Connect Steam ticket failed; Device ID fallback already queued or active");
        return false;
    }

    *pending = Some(Box::new(DeviceIdFallbackRequest {
        state: fallback_state,
        options: CreateDeviceIdOptions {
            api_version: EOS_CONNECT_CREATE_DEVICE_ID_API_LATEST,
            device_model: DEVICE_ID_MODEL.as_ptr() as *const c_char,
        },
    }));
    log_line(&format!(
        "Connect Steam ticket failed; queued Device ID fallback id={fallback_id}"
    ));
    true
}

fn device_id_fallback_enabled() -> bool {
    std::env::var_os("SF_EOS_DEVICE_ID_FALLBACK").map_or(true, |value| {
        let value = value.to_string_lossy();
        !(value == "0" || value.eq_ignore_ascii_case("false"))
    })
}

fn process_pending_device_id_fallback(tick: u32) {
    let Some(request) = PENDING_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take()
    else {
        return;
    };
    let Some(create_device_id) = (unsafe {
        original::<unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback)>(
            &EOS_CONNECT_CREATE_DEVICE_ID,
        )
    }) else {
        log_line("Queued Device ID fallback could not run: EOS_Connect_CreateDeviceId unavailable");
        deliver_connect_failure(request.state);
        return;
    };

    let state = request.state;
    ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .replace(ActiveDeviceIdFallback {
            state,
            start_tick: tick,
        });
    log_line(&format!(
        "Launching Device ID fallback id={} via EOS_Connect_CreateDeviceId on tick={tick}",
        state.id
    ));
    unsafe {
        create_device_id(
            state.connect_handle,
            &request.options as *const _ as *const c_void,
            Box::into_raw(request) as *mut c_void,
            Some(device_id_create_callback),
        );
    }
}

fn process_device_id_fallback_timeout(tick: u32) {
    const TIMEOUT_TICKS: u32 = 300;

    let Some(active) = ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .as_ref()
        .copied()
    else {
        return;
    };
    if tick.wrapping_sub(active.start_tick) < TIMEOUT_TICKS {
        return;
    }
    ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();
    log_line(&format!(
        "Device ID fallback id={} timed out after {TIMEOUT_TICKS} ticks; delivering original Connect failure",
        active.state.id
    ));
    deliver_connect_failure(active.state);
}

unsafe extern "win64" fn device_id_create_callback(info: *const c_void) {
    if info.is_null() {
        log_line("Device ID create callback info=null");
        return;
    }
    let request = Box::from_raw(
        (*(info as *const CallbackInfoPrefix)).client_data as *mut DeviceIdFallbackRequest,
    );
    let prefix = &*(info as *const CallbackInfoPrefix);
    log_line(&format!(
        "Device ID create callback result={} ({})",
        prefix.result_code,
        result_name(prefix.result_code)
    ));

    if matches!(prefix.result_code, EOS_SUCCESS | EOS_DUPLICATE_NOT_ALLOWED) {
        retry_connect_with_device_id(request.state);
        return;
    }

    ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();
    deliver_connect_failure(request.state);
}

unsafe fn retry_connect_with_device_id(state: ConnectAuthFallbackState) {
    let Some(connect_login) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_CONNECT_LOGIN_ORIG) else {
        log_line("Device ID fallback could not retry: EOS_Connect_Login unavailable");
        ACTIVE_DEVICE_ID_FALLBACK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .take();
        deliver_connect_failure(state);
        return;
    };

    let mut request = Box::new(DeviceIdConnectRetryRequest {
        state,
        credentials: SyntheticConnectCredentials {
            api_version: EOS_CONNECT_CREDENTIALS_API_LATEST,
            token: std::ptr::null(),
            r#type: EOS_ECT_DEVICEID_ACCESS_TOKEN,
        },
        user_login_info: SyntheticConnectUserLoginInfo {
            api_version: EOS_CONNECT_USER_LOGIN_INFO_API_LATEST,
            display_name: DEVICE_ID_DISPLAY_NAME.as_ptr() as *const c_char,
            nsa_id_token: std::ptr::null(),
        },
        options: SyntheticConnectLoginOptions {
            api_version: EOS_CONNECT_LOGIN_API_LATEST,
            credentials: std::ptr::null(),
            user_login_info: std::ptr::null(),
        },
    });
    request.options.credentials = &request.credentials;
    request.options.user_login_info = &request.user_login_info as *const _ as *const c_void;

    log_line(&format!(
        "Retrying EOS_Connect_Login with Device ID credentials id={}",
        request.state.id
    ));
    log_connect_user_login_info(request.options.user_login_info);
    connect_login(
        request.state.connect_handle,
        &request.options as *const _ as *const c_void,
        Box::into_raw(request) as *mut c_void,
        Some(device_id_connect_retry_callback),
    );
}

unsafe extern "win64" fn device_id_connect_retry_callback(info: *const c_void) {
    if info.is_null() {
        log_line("Device ID Connect retry callback info=null");
        return;
    }
    let retry = Box::from_raw(
        (*(info as *const CallbackInfoPrefix)).client_data as *mut DeviceIdConnectRetryRequest,
    );
    let connect_info = &*(info as *const ConnectLoginCallbackInfo);
    log_line(&format!(
        "Device ID Connect retry callback result={} ({}) local_user_id={:p} continuance_token={:p} original_client_data={:p}",
        connect_info.result_code,
        result_name(connect_info.result_code),
        connect_info.local_user_id,
        connect_info.continuance_token,
        retry.state.original_client_data
    ));

    if connect_info.result_code == EOS_INVALID_USER && !connect_info.continuance_token.is_null() {
        create_user_for_device_id(retry.state, connect_info.continuance_token);
        return;
    }

    ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();
    if let Some(callback) = retry.state.original_callback {
        (*(info as *mut CallbackInfoPrefix)).client_data = retry.state.original_client_data;
        callback(info);
    }
}

unsafe fn create_user_for_device_id(
    state: ConnectAuthFallbackState,
    continuance_token: *mut c_void,
) {
    let Some(create_user) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_CONNECT_CREATE_USER_ORIG) else {
        log_line(
            "Device ID fallback has continuance token, but EOS_Connect_CreateUser is unavailable",
        );
        ACTIVE_DEVICE_ID_FALLBACK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .take();
        deliver_connect_failure(state);
        return;
    };

    let request = Box::new(DeviceIdCreateUserRequest {
        state,
        options: CreateUserOptions {
            api_version: EOS_CONNECT_CREATE_USER_API_LATEST,
            continuance_token,
        },
    });
    log_line(&format!(
        "Creating EOS Connect user for Device ID fallback id={}",
        request.state.id
    ));
    create_user(
        request.state.connect_handle,
        &request.options as *const _ as *const c_void,
        Box::into_raw(request) as *mut c_void,
        Some(device_id_create_user_callback),
    );
}

unsafe extern "win64" fn device_id_create_user_callback(info: *const c_void) {
    if info.is_null() {
        log_line("Device ID CreateUser callback info=null");
        return;
    }
    let request = Box::from_raw(
        (*(info as *const CallbackInfoPrefix)).client_data as *mut DeviceIdCreateUserRequest,
    );
    let create_info = &*(info as *const ConnectLoginCallbackInfo);
    ACTIVE_DEVICE_ID_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();
    log_line(&format!(
        "Device ID CreateUser callback result={} ({}) local_user_id={:p} original_client_data={:p}",
        create_info.result_code,
        result_name(create_info.result_code),
        create_info.local_user_id,
        request.state.original_client_data
    ));

    if let Some(callback) = request.state.original_callback {
        let mut callback_info = ConnectLoginCallbackInfo {
            result_code: create_info.result_code,
            client_data: request.state.original_client_data,
            local_user_id: create_info.local_user_id,
            continuance_token: null_mut(),
        };
        callback(&mut callback_info as *mut _ as *const c_void);
    }
}

fn maybe_start_account_portal_connect_retry(state: &CallbackState, info: *const c_void) -> bool {
    if !connect_account_portal_fallback_enabled() {
        log_line(
            "Connect Steam ticket failed; Account Portal fallback disabled for Steam-ticket Connect path",
        );
        return false;
    }
    if !force_account_portal_enabled() {
        return false;
    }
    if AUTH_FALLBACK_STARTED.swap(true, Ordering::AcqRel) {
        log_line("Connect Steam ticket failed; Account Portal fallback already started");
        return false;
    }

    let connect_info = unsafe { &*(info as *const ConnectLoginCallbackInfo) };
    let fallback_id = AUTH_FALLBACK_ID.fetch_add(1, Ordering::Relaxed) + 1;
    let fallback_state = ConnectAuthFallbackState {
        id: fallback_id,
        connect_handle: state.connect_handle,
        original_client_data: state.client_data,
        original_callback: state.callback,
        failure_info: ConnectLoginCallbackInfo {
            result_code: connect_info.result_code,
            client_data: state.client_data,
            local_user_id: connect_info.local_user_id,
            continuance_token: connect_info.continuance_token,
        },
    };

    let Some(request) = build_account_portal_fallback_request(fallback_state) else {
        return false;
    };
    let mut pending = PENDING_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock();
    if pending.is_some() {
        log_line("Connect Steam ticket failed; Account Portal fallback already queued");
        return false;
    }
    *pending = Some(request);
    log_line(&format!(
        "Connect Steam ticket failed; queued Account Portal fallback id={fallback_id}"
    ));
    true
}

fn connect_account_portal_fallback_enabled() -> bool {
    std::env::var_os("SF_EOS_CONNECT_ACCOUNT_PORTAL_FALLBACK").is_some_and(|value| {
        let value = value.to_string_lossy();
        value == "1" || value.eq_ignore_ascii_case("true")
    })
}

fn build_account_portal_fallback_request(
    state: ConnectAuthFallbackState,
) -> Option<Box<AuthFallbackRequest>> {
    let Some(auth_handle) = platform_auth_handle() else {
        log_line("Connect Steam ticket failed; no EOS auth interface for Account Portal fallback");
        return None;
    };
    if EOS_AUTH_LOGIN_ORIG.load(Ordering::Acquire) == 0 {
        log_line("Connect Steam ticket failed; EOS_Auth_Login unavailable for fallback");
        return None;
    }

    let mut request = Box::new(AuthFallbackRequest {
        state,
        auth_handle,
        credentials: SyntheticAuthCredentials {
            api_version: EOS_AUTH_CREDENTIALS_API_LATEST,
            id: std::ptr::null(),
            token: std::ptr::null(),
            credential_type: EOS_LCT_ACCOUNT_PORTAL,
            system_auth_credentials_options: null_mut(),
            external_type: 0,
        },
        options: SyntheticAuthLoginOptions {
            api_version: EOS_AUTH_LOGIN_API_LATEST,
            credentials: std::ptr::null(),
            scope_flags: EOS_AS_BASIC_PROFILE,
            login_flags: 0,
        },
    });
    request.options.credentials = &request.credentials;
    Some(request)
}

fn platform_auth_handle() -> Option<EosHandle> {
    let platform = PLATFORM.get().copied().unwrap_or(0) as EosHandle;
    if platform.is_null() {
        log_line("EOS_Platform_GetAuthInterface skipped: no remembered platform handle");
        return None;
    }
    let Some(f) = (unsafe {
        original::<unsafe extern "win64" fn(EosHandle) -> EosHandle>(
            &EOS_PLATFORM_GET_AUTH_INTERFACE,
        )
    }) else {
        log_line("EOS_Platform_GetAuthInterface unavailable");
        return None;
    };
    let auth = unsafe { f(platform) };
    log_line(&format!(
        "EOS_Platform_GetAuthInterface platform={platform:p} auth={auth:p}"
    ));
    (!auth.is_null()).then_some(auth)
}

fn process_pending_account_portal_fallback(tick: u32) {
    let Some(request) = PENDING_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take()
    else {
        return;
    };
    let Some(auth_login) = (unsafe {
        original::<unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback)>(
            &EOS_AUTH_LOGIN_ORIG,
        )
    }) else {
        log_line("Queued Account Portal fallback could not run: EOS_Auth_Login unavailable");
        deliver_connect_failure(request.state);
        return;
    };

    let state = request.state;
    ACTIVE_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .replace(ActiveAuthFallback {
            state,
            start_tick: tick,
        });
    log_line(&format!(
        "Launching Account Portal fallback id={} via EOS_Auth_Login on tick={tick}",
        state.id
    ));
    unsafe {
        auth_login(
            request.auth_handle,
            &request.options as *const _ as *const c_void,
            Box::into_raw(request) as *mut c_void,
            Some(account_portal_fallback_callback),
        );
    }
}

fn process_account_portal_fallback_timeout(tick: u32) {
    const TIMEOUT_TICKS: u32 = 900;

    let Some(active) = ACTIVE_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .as_ref()
        .copied()
    else {
        return;
    };
    if tick.wrapping_sub(active.start_tick) < TIMEOUT_TICKS {
        return;
    }
    ACTIVE_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();
    log_line(&format!(
        "Account Portal fallback id={} timed out after {TIMEOUT_TICKS} ticks; delivering original Connect failure",
        active.state.id
    ));
    deliver_connect_failure(active.state);
}

unsafe extern "win64" fn account_portal_fallback_callback(info: *const c_void) {
    if info.is_null() {
        log_line("Account Portal fallback callback info=null");
        return;
    }
    let request = Box::from_raw(
        (*(info as *const CallbackInfoPrefix)).client_data as *mut AuthFallbackRequest,
    );
    ACTIVE_AUTH_FALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .take();

    let auth_info = &*(info as *const AuthLoginCallbackInfo);
    log_line(&format!(
        "Account Portal fallback callback result={} ({}) local_user_id={:p}",
        auth_info.result_code,
        result_name(auth_info.result_code),
        auth_info.local_user_id
    ));

    if auth_info.result_code != EOS_SUCCESS || auth_info.local_user_id.is_null() {
        deliver_connect_failure(request.state);
        return;
    }

    let Some(copy_id_token) = original::<
        unsafe extern "win64" fn(
            EosHandle,
            *const AuthCopyIdTokenOptions,
            *mut *mut AuthIdToken,
        ) -> EosResult,
    >(&EOS_AUTH_COPY_ID_TOKEN) else {
        log_line("Account Portal fallback succeeded, but EOS_Auth_CopyIdToken is unavailable");
        deliver_connect_failure(request.state);
        return;
    };

    let copy_options = AuthCopyIdTokenOptions {
        api_version: EOS_AUTH_COPY_ID_TOKEN_API_LATEST,
        account_id: auth_info.local_user_id,
    };
    let mut id_token: *mut AuthIdToken = null_mut();
    let copy_result = copy_id_token(request.auth_handle, &copy_options, &mut id_token);
    log_line(&format!(
        "Account Portal fallback EOS_Auth_CopyIdToken result={} ({}) id_token={id_token:p}",
        copy_result,
        result_name(copy_result)
    ));
    if copy_result != EOS_SUCCESS || id_token.is_null() {
        deliver_connect_failure(request.state);
        return;
    }

    retry_connect_with_epic_id_token(request.state, id_token);
}

unsafe fn retry_connect_with_epic_id_token(
    state: ConnectAuthFallbackState,
    id_token: *mut AuthIdToken,
) {
    let Some(connect_login) = original::<
        unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void, EosCallback),
    >(&EOS_CONNECT_LOGIN_ORIG) else {
        log_line("Account Portal fallback has ID token, but EOS_Connect_Login is unavailable");
        release_id_token(id_token);
        deliver_connect_failure(state);
        return;
    };

    let jwt = (*id_token).json_web_token;
    if jwt.is_null() {
        log_line("Account Portal fallback copied null JsonWebToken");
        release_id_token(id_token);
        deliver_connect_failure(state);
        return;
    }

    let mut request = Box::new(ConnectRetryRequest {
        state,
        id_token,
        credentials: SyntheticConnectCredentials {
            api_version: EOS_CONNECT_CREDENTIALS_API_LATEST,
            token: jwt,
            r#type: EOS_ECT_EPIC_ID_TOKEN,
        },
        options: SyntheticConnectLoginOptions {
            api_version: EOS_CONNECT_LOGIN_API_LATEST,
            credentials: std::ptr::null(),
            user_login_info: std::ptr::null(),
        },
    });
    request.options.credentials = &request.credentials;

    log_line("Retrying EOS_Connect_Login with Account Portal Epic ID token");
    connect_login(
        request.state.connect_handle,
        &request.options as *const _ as *const c_void,
        Box::into_raw(request) as *mut c_void,
        Some(connect_retry_callback),
    );
}

unsafe extern "win64" fn connect_retry_callback(info: *const c_void) {
    if info.is_null() {
        log_line("Account Portal Connect retry callback info=null");
        return;
    }
    let retry = Box::from_raw(
        (*(info as *const CallbackInfoPrefix)).client_data as *mut ConnectRetryRequest,
    );
    let prefix = &*(info as *const CallbackInfoPrefix);
    log_line(&format!(
        "Account Portal Connect retry callback result={} ({}) original_client_data={:p}",
        prefix.result_code,
        result_name(prefix.result_code),
        retry.state.original_client_data
    ));

    if let Some(callback) = retry.state.original_callback {
        (*(info as *mut CallbackInfoPrefix)).client_data = retry.state.original_client_data;
        callback(info);
    }
    release_id_token(retry.id_token);
}

fn deliver_connect_failure(state: ConnectAuthFallbackState) {
    log_line("Delivering original EOS_Connect_Login failure after Account Portal fallback");
    if let Some(callback) = state.original_callback {
        let mut info = state.failure_info;
        unsafe {
            callback(&mut info as *mut _ as *const c_void);
        }
    }
}

fn synthetic_product_user_id() -> EosHandle {
    SYNTHETIC_PRODUCT_USER_ID_STRING.as_ptr() as EosHandle
}

fn is_synthetic_product_user_id(product_user_id: EosHandle) -> bool {
    product_user_id == synthetic_product_user_id()
}

unsafe fn cstr_eq(value: *const c_char, expected: &[u8]) -> bool {
    if value.is_null() {
        return false;
    }
    CStr::from_ptr(value).to_bytes() == expected
}

fn release_id_token(id_token: *mut AuthIdToken) {
    if id_token.is_null() {
        return;
    }
    let Some(release) = (unsafe {
        original::<unsafe extern "win64" fn(*mut AuthIdToken)>(&EOS_AUTH_ID_TOKEN_RELEASE)
    }) else {
        return;
    };
    unsafe { release(id_token) };
}

fn log_auth_login_options(options: *const c_void) {
    if options.is_null() {
        log_line("EOS_Auth_Login options=null");
        return;
    }
    let api_version = unsafe { read_i32(options, 0) };
    let Some(login_layout) = auth_login_layout(api_version, std::mem::size_of::<usize>()) else {
        log_line(&format!(
            "EOS_Auth_Login unsupported options api_version={api_version}; passing through"
        ));
        return;
    };
    let credentials = unsafe { read_ptr(options, login_layout.credentials) };
    let scope_flags = unsafe { read_i32(options, login_layout.scope_flags) };
    let login_flags = login_layout
        .login_flags
        .map(|offset| unsafe { read_u64(options, offset) })
        .unwrap_or(0);
    if credentials.is_null() {
        log_line(&format!(
            "EOS_Auth_Login options api_version={} credentials=null scope_flags={} login_flags=0x{:x}",
            api_version, scope_flags, login_flags
        ));
        return;
    }
    let credentials_api_version = unsafe { read_i32(credentials, 0) };
    let Some(credentials_layout) =
        auth_credentials_layout(credentials_api_version, std::mem::size_of::<usize>())
    else {
        log_line(&format!(
            "EOS_Auth_Login unsupported credentials api_version={credentials_api_version}; passing through"
        ));
        return;
    };
    let credential_type = unsafe { read_i32(credentials, credentials_layout.credential_type) };
    let external_type = unsafe { read_i32(credentials, credentials_layout.external_type) };
    let id = unsafe { read_ptr(credentials, credentials_layout.id) };
    let token = unsafe { read_ptr(credentials, credentials_layout.token) };
    let system_auth_options = unsafe {
        read_ptr(
            credentials,
            credentials_layout.system_auth_credentials_options,
        )
    };
    log_line(&format!(
        "EOS_Auth_Login options api_version={} scope_flags={} login_flags=0x{:x} credentials_api_version={} credentials_type={} external_type={} id_set={} token_set={} system_auth_options={:p}",
        api_version,
        scope_flags,
        login_flags,
        credentials_api_version,
        credential_type,
        external_type,
        !id.is_null(),
        !token.is_null(),
        system_auth_options,
    ));
}

fn force_account_portal_enabled() -> bool {
    std::env::var_os("SF_EOS_FORCE_ACCOUNT_PORTAL").map_or(true, |v| {
        let v = v.to_string_lossy();
        !(v == "0" || v.eq_ignore_ascii_case("false"))
    })
}

fn force_account_portal_options(options: *const c_void) -> *mut c_void {
    if options.is_null() {
        return null_mut();
    }
    let pointer_width = std::mem::size_of::<usize>();
    let api_version = unsafe { read_i32(options, 0) };
    let Some(login_layout) = auth_login_layout(api_version, pointer_width) else {
        log_line(&format!(
            "SF_EOS_FORCE_ACCOUNT_PORTAL skipped: unsupported login options api_version={api_version}"
        ));
        return null_mut();
    };
    let credentials = unsafe { read_ptr(options, login_layout.credentials) };
    if credentials.is_null() {
        return null_mut();
    }
    let credentials_api_version = unsafe { read_i32(credentials, 0) };
    let Some(credentials_layout) = auth_credentials_layout(credentials_api_version, pointer_width)
    else {
        log_line(&format!(
            "SF_EOS_FORCE_ACCOUNT_PORTAL skipped: unsupported credentials api_version={credentials_api_version}"
        ));
        return null_mut();
    };
    let credential_type = unsafe { read_i32(credentials, credentials_layout.credential_type) };
    if credential_type != EOS_LCT_EXTERNAL_AUTH {
        log_line(&format!(
            "SF_EOS_FORCE_ACCOUNT_PORTAL ignored credentials_type={}",
            credential_type
        ));
        return null_mut();
    }
    let login_flags = login_layout
        .login_flags
        .map(|offset| unsafe { read_u64(options, offset) })
        .unwrap_or(0);
    let mut options_bytes = vec![0u8; login_layout.size];
    let mut credentials_bytes = vec![0u8; credentials_layout.size];
    unsafe {
        std::ptr::copy_nonoverlapping(
            options as *const u8,
            options_bytes.as_mut_ptr(),
            login_layout.size,
        );
        std::ptr::copy_nonoverlapping(
            credentials as *const u8,
            credentials_bytes.as_mut_ptr(),
            credentials_layout.size,
        );
    }
    let credentials_ptr = Box::into_raw(credentials_bytes.into_boxed_slice()) as *mut c_void;
    let options_ptr = options_bytes.as_mut_ptr() as *mut c_void;
    unsafe {
        write_ptr(options_ptr, login_layout.credentials, credentials_ptr);
        write_i32(options_ptr, login_layout.scope_flags, EOS_AS_BASIC_PROFILE);
        if let Some(offset) = login_layout.login_flags {
            write_u64(options_ptr, offset, 0);
        }
        write_ptr(credentials_ptr, credentials_layout.id, null_mut());
        write_ptr(credentials_ptr, credentials_layout.token, null_mut());
        write_ptr(
            credentials_ptr,
            credentials_layout.system_auth_credentials_options,
            null_mut(),
        );
        write_i32(
            credentials_ptr,
            credentials_layout.credential_type,
            EOS_LCT_ACCOUNT_PORTAL,
        );
        write_i32(credentials_ptr, credentials_layout.external_type, 0);
    }
    let leaked = Box::into_raw(options_bytes.into_boxed_slice()) as *mut c_void;
    log_line(&format!(
        "SF_EOS_FORCE_ACCOUNT_PORTAL rewrote EOS_Auth_Login ExternalAuth -> AccountPortal, scope_flags -> BasicProfile, and cleared login_flags 0x{:x} -> 0 using login_api_version={} credentials_api_version={}",
        login_flags, api_version, credentials_api_version
    ));
    leaked
}

fn log_desktop_crossplay_status(platform: EosHandle) {
    if platform.is_null() {
        return;
    }

    let Some(f) = (unsafe {
        original::<unsafe extern "win64" fn(EosHandle, *const c_void, *mut c_void) -> EosResult>(
            &EOS_PLATFORM_GET_DESKTOP_CROSSPLAY_STATUS_ORIG,
        )
    }) else {
        return;
    };
    let options = DesktopCrossplayStatusOptions { api_version: 1 };
    let mut info = [0u8; 64];
    let result = unsafe {
        f(
            platform,
            &options as *const _ as *const c_void,
            info.as_mut_ptr() as *mut c_void,
        )
    };
    log_line(&format!(
        "startup DesktopCrossplayStatus result={} ({}) raw={:02x?}",
        result,
        result_name(result),
        &info[..24]
    ));
}

fn log_crossplay_info(info: *mut c_void) {
    if info.is_null() {
        return;
    }

    let raw = unsafe { std::slice::from_raw_parts(info as *const u8, 24) };
    log_line(&format!("DesktopCrossplayStatus raw={raw:02x?}"));
}

fn connect_login_layout(
    api_version: i32,
    pointer_width: usize,
) -> Option<(usize, Option<usize>, usize)> {
    // (credentials offset, optional user_login_info offset, struct size)
    if !(1..=EOS_CONNECT_LOGIN_API_LATEST).contains(&api_version) {
        return None;
    }
    Some(if pointer_width == 4 {
        (
            4,
            (api_version >= 2).then_some(8),
            if api_version >= 2 { 12 } else { 8 },
        )
    } else {
        (
            8,
            (api_version >= 2).then_some(16),
            if api_version >= 2 { 24 } else { 16 },
        )
    })
}

fn log_connect_login_options(options: *const c_void) {
    if options.is_null() {
        log_line("EOS_Connect_Login options=null");
        return;
    }
    let api_version = unsafe { read_i32(options, 0) };
    let Some((credentials_offset, user_login_info_offset, _size)) =
        connect_login_layout(api_version, std::mem::size_of::<usize>())
    else {
        log_line(&format!(
            "EOS_Connect_Login unsupported options api_version={api_version}; passing through"
        ));
        return;
    };
    let credentials = unsafe { read_ptr(options, credentials_offset) };
    let user_login_info = user_login_info_offset
        .map(|offset| unsafe { read_ptr(options, offset) })
        .unwrap_or(null_mut());
    if credentials.is_null() {
        log_line(&format!(
            "EOS_Connect_Login options api_version={} credentials=null user_login_info={:p}",
            api_version, user_login_info
        ));
        return;
    }
    let credentials_api_version = unsafe { read_i32(credentials, 0) };
    let token = if credentials_api_version == EOS_CONNECT_CREDENTIALS_API_LATEST {
        unsafe {
            read_ptr(
                credentials,
                if std::mem::size_of::<usize>() == 4 {
                    4
                } else {
                    8
                },
            )
        }
    } else {
        null_mut()
    };
    let credential_type = if std::mem::size_of::<usize>() == 4 {
        unsafe { read_i32(credentials, 8) }
    } else {
        unsafe { read_i32(credentials, 16) }
    };
    log_line(&format!(
        "EOS_Connect_Login options api_version={} credentials_api_version={} credentials_type={} token_set={} user_login_info={:p}",
        api_version,
        credentials_api_version,
        credential_type,
        !token.is_null(),
        user_login_info,
    ));
    log_connect_user_login_info(user_login_info);
}

fn connect_login_credentials_type(options: *const c_void) -> i32 {
    if options.is_null() {
        return 0;
    }
    let api_version = unsafe { read_i32(options, 0) };
    let Some((credentials_offset, _, _)) =
        connect_login_layout(api_version, std::mem::size_of::<usize>())
    else {
        return 0;
    };
    let credentials = unsafe { read_ptr(options, credentials_offset) };
    if credentials.is_null() {
        return 0;
    }
    let credentials_api_version = unsafe { read_i32(credentials, 0) };
    if credentials_api_version != EOS_CONNECT_CREDENTIALS_API_LATEST {
        return 0;
    }
    if std::mem::size_of::<usize>() == 4 {
        unsafe { read_i32(credentials, 8) }
    } else {
        unsafe { read_i32(credentials, 16) }
    }
}

fn log_connect_user_login_info(user_login_info: *const c_void) {
    if user_login_info.is_null() {
        return;
    }

    let info = unsafe { &*(user_login_info as *const SyntheticConnectUserLoginInfo) };
    log_line(&format!(
        "EOS_Connect_UserLoginInfo api_version={} display_name_set={} nsa_id_token_set={}",
        info.api_version,
        !info.display_name.is_null(),
        !info.nsa_id_token.is_null()
    ));
}

fn result_name(result: EosResult) -> String {
    let addr = EOS_ERESULT_TO_STRING.load(Ordering::Acquire);
    if addr == 0 {
        return fallback_result_name(result).to_string();
    }
    let f: unsafe extern "win64" fn(EosResult) -> *const c_char = unsafe { transmute(addr) };
    let ptr = unsafe { f(result) };
    if ptr.is_null() {
        return fallback_result_name(result).to_string();
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn fallback_result_name(result: EosResult) -> &'static str {
    match result {
        0 => "EOS_Success",
        1 => "EOS_NoConnection",
        2 => "EOS_InvalidCredentials",
        3 => "EOS_InvalidUser",
        4 => "EOS_InvalidAuth",
        5 => "EOS_AccessDenied",
        6 => "EOS_MissingPermissions",
        10 => "EOS_InvalidParameters",
        14 => "EOS_NotConfigured",
        17 => "EOS_Canceled",
        1005 => "EOS_Auth_AuthenticationFailure",
        1033 => "EOS_Auth_UserInterfaceRequired",
        7000 => "EOS_Connect_ExternalTokenValidationFailed",
        _ => "EOS_Unknown",
    }
}

fn find_eos_module() -> Option<ModuleMapping> {
    let maps = read_to_string("/proc/self/maps").ok()?;
    let mut found: Option<ModuleMapping> = None;
    for line in maps.lines() {
        let Some(entry) = parse_map_line(line) else {
            continue;
        };
        let lower = entry.path.to_ascii_lowercase();
        if !lower.contains("eossdk-win64-shipping.dll") || lower.contains("_o.dll") {
            continue;
        }
        match found.as_mut() {
            Some(module) if module.path == entry.path => {
                module.base = module.base.min(entry.start);
                module.end = module.end.max(entry.end);
            }
            Some(_) => {}
            None => {
                found = Some(ModuleMapping {
                    base: entry.start,
                    end: entry.end,
                    path: entry.path,
                });
            }
        }
    }
    found
}

struct MapEntry {
    start: usize,
    end: usize,
    path: String,
}

fn parse_map_line(line: &str) -> Option<MapEntry> {
    let mut parts = line.split_whitespace();
    let range = parts.next()?;
    let _perms = parts.next()?;
    let _offset = parts.next()?;
    let _dev = parts.next()?;
    let _inode = parts.next()?;
    let path = parts.collect::<Vec<_>>().join(" ");
    if path.is_empty() {
        return None;
    }
    let (start, end) = range.split_once('-')?;
    Some(MapEntry {
        start: usize::from_str_radix(start, 16).ok()?,
        end: usize::from_str_radix(end, 16).ok()?,
        path,
    })
}

struct PeExports {
    base: usize,
    export_rva: u32,
    export_size: u32,
    functions: *const u32,
    names: *const u32,
    ordinals: *const u16,
    name_count: u32,
}

impl PeExports {
    unsafe fn parse(base: usize) -> Result<Self, String> {
        if read_u16_addr(base) != 0x5a4d {
            return Err("missing MZ header".to_string());
        }
        let pe = base + read_u32_addr(base + 0x3c) as usize;
        if read_u32_addr(pe) != 0x0000_4550 {
            return Err("missing PE header".to_string());
        }
        let optional = pe + 24;
        let magic = read_u16_addr(optional);
        let data_dir = match magic {
            0x10b => optional + 96,
            0x20b => optional + 112,
            _ => return Err(format!("unsupported PE optional header magic {magic:#x}")),
        };
        let export_rva = read_u32_addr(data_dir);
        let export_size = read_u32_addr(data_dir + 4);
        if export_rva == 0 {
            return Err("PE has no export directory".to_string());
        }
        let export = base + export_rva as usize;
        Ok(Self {
            base,
            export_rva,
            export_size,
            functions: (base + read_u32_addr(export + 28) as usize) as *const u32,
            names: (base + read_u32_addr(export + 32) as usize) as *const u32,
            ordinals: (base + read_u32_addr(export + 36) as usize) as *const u16,
            name_count: read_u32_addr(export + 24),
        })
    }

    unsafe fn find(&self, name: &str) -> Option<usize> {
        for i in 0..self.name_count {
            let name_rva = *self.names.add(i as usize);
            let ptr = (self.base + name_rva as usize) as *const c_char;
            let Ok(found) = CStr::from_ptr(ptr).to_str() else {
                continue;
            };
            if found != name {
                continue;
            }
            let ordinal = *self.ordinals.add(i as usize) as usize;
            let func_rva = *self.functions.add(ordinal);
            if self.export_size != 0
                && func_rva >= self.export_rva
                && func_rva < self.export_rva.saturating_add(self.export_size)
            {
                log_line(&format!("export {name} is forwarded; skipping"));
                return None;
            }
            return Some(self.base + func_rva as usize);
        }
        None
    }
}

unsafe fn original<T>(slot: &AtomicUsize) -> Option<T> {
    let addr = slot.load(Ordering::Acquire);
    if addr == 0 {
        None
    } else {
        Some(transmute_copy(addr))
    }
}

unsafe fn transmute_copy<T>(addr: usize) -> T {
    std::mem::transmute_copy(&addr)
}

fn auth_login_layout(api_version: i32, pointer_width: usize) -> Option<AuthLoginLayout> {
    if !(1..=EOS_AUTH_LOGIN_API_LATEST).contains(&api_version) {
        return None;
    }
    Some(if pointer_width == 4 {
        AuthLoginLayout {
            credentials: 4,
            scope_flags: 8,
            login_flags: (api_version >= 3).then_some(16),
            size: if api_version >= 3 { 24 } else { 12 },
        }
    } else {
        AuthLoginLayout {
            credentials: 8,
            scope_flags: 16,
            login_flags: (api_version >= 3).then_some(24),
            size: if api_version >= 3 { 32 } else { 24 },
        }
    })
}

fn auth_credentials_layout(
    api_version: i32,
    pointer_width: usize,
) -> Option<AuthCredentialsLayout> {
    let layout = match (api_version, pointer_width) {
        (4, 4) => AuthCredentialsLayout {
            id: 4,
            token: 8,
            credential_type: 12,
            system_auth_credentials_options: 16,
            external_type: 20,
            size: 24,
        },
        (1..=3, 4) => AuthCredentialsLayout {
            id: 4,
            token: 8,
            credential_type: 12,
            external_type: 16,
            system_auth_credentials_options: 20,
            size: 24,
        },
        (4, _) => AuthCredentialsLayout {
            id: 8,
            token: 16,
            credential_type: 24,
            system_auth_credentials_options: 32,
            external_type: 40,
            size: 48,
        },
        (1..=3, _) => AuthCredentialsLayout {
            id: 8,
            token: 16,
            credential_type: 24,
            external_type: 28,
            system_auth_credentials_options: 32,
            size: 40,
        },
        _ => return None,
    };
    Some(layout)
}

unsafe fn read_i32(base: *const c_void, offset: usize) -> i32 {
    std::ptr::read_unaligned((base as *const u8).add(offset) as *const i32)
}

unsafe fn read_u64(base: *const c_void, offset: usize) -> u64 {
    std::ptr::read_unaligned((base as *const u8).add(offset) as *const u64)
}

unsafe fn read_ptr(base: *const c_void, offset: usize) -> *mut c_void {
    if std::mem::size_of::<usize>() == 4 {
        let value = std::ptr::read_unaligned((base as *const u8).add(offset) as *const u32);
        value as usize as *mut c_void
    } else {
        let value = std::ptr::read_unaligned((base as *const u8).add(offset) as *const u64);
        value as usize as *mut c_void
    }
}

unsafe fn write_i32(base: *mut c_void, offset: usize, value: i32) {
    std::ptr::write_unaligned((base as *mut u8).add(offset) as *mut i32, value);
}

unsafe fn write_u64(base: *mut c_void, offset: usize, value: u64) {
    std::ptr::write_unaligned((base as *mut u8).add(offset) as *mut u64, value);
}

unsafe fn write_ptr(base: *mut c_void, offset: usize, value: *mut c_void) {
    if std::mem::size_of::<usize>() == 4 {
        std::ptr::write_unaligned(
            (base as *mut u8).add(offset) as *mut u32,
            value as usize as u32,
        );
    } else {
        std::ptr::write_unaligned(
            (base as *mut u8).add(offset) as *mut u64,
            value as usize as u64,
        );
    }
}

fn read_buffer_length(length: *const i32) -> i32 {
    if length.is_null() {
        -1
    } else {
        unsafe { *length }
    }
}

unsafe fn read_u16_addr(addr: usize) -> u16 {
    std::ptr::read_unaligned(addr as *const u16)
}

unsafe fn read_u32_addr(addr: usize) -> u32 {
    std::ptr::read_unaligned(addr as *const u32)
}

fn log_line(msg: &str) {
    let line = format!("[sf-eos-native] {msg}\n");
    if let Ok(c) = CString::new(line.as_str()) {
        unsafe {
            libc::syscall(
                libc::SYS_write,
                libc::STDERR_FILENO,
                c.as_ptr(),
                c.as_bytes().len(),
            );
        }
    }

    let path = std::env::var_os("SF_EOS_PROXY_LOG")
        .map(Into::into)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp/sf-eos-native.log"));
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_map_line_keeps_paths_with_spaces() {
        let line = "7f000000-7f001000 r-xp 00000000 00:11 22 /tmp/Dir With Spaces/EOSSDK-Win64-Shipping.dll";
        let entry = parse_map_line(line).unwrap();

        assert_eq!(entry.start, 0x7f000000);
        assert_eq!(entry.end, 0x7f001000);
        assert_eq!(entry.path, "/tmp/Dir With Spaces/EOSSDK-Win64-Shipping.dll");
    }

    #[test]
    fn layout_versions_fail_open_and_match_known_sizes() {
        assert!(auth_login_layout(0, 8).is_none());
        assert!(auth_login_layout(4, 8).is_none());
        let v2 = auth_login_layout(2, 8).unwrap();
        assert_eq!(v2.credentials, 8);
        assert_eq!(v2.scope_flags, 16);
        assert_eq!(v2.login_flags, None);
        assert_eq!(v2.size, 24);
        let v3 = auth_login_layout(3, 8).unwrap();
        assert_eq!(v3.login_flags, Some(24));
        assert_eq!(v3.size, 32);
        let v1_32 = auth_login_layout(1, 4).unwrap();
        assert_eq!(v1_32.size, 12);
        let v3_32 = auth_login_layout(3, 4).unwrap();
        assert_eq!(v3_32.login_flags, Some(16));
        assert_eq!(v3_32.size, 24);
    }

    #[test]
    fn connect_login_layout_versions_are_pointer_width_correct() {
        assert!(connect_login_layout(0, 8).is_none());
        assert!(connect_login_layout(3, 8).is_none());
        assert_eq!(connect_login_layout(1, 8), Some((8, None, 16)));
        assert_eq!(connect_login_layout(2, 8), Some((8, Some(16), 24)));
        assert_eq!(connect_login_layout(1, 4), Some((4, None, 8)));
        assert_eq!(connect_login_layout(2, 4), Some((4, Some(8), 12)));
    }

    #[test]
    fn synthetic_struct_offsets_match_eos_sdk_64_bit_headers() {
        assert_eq!(std::mem::size_of::<SyntheticAuthCredentials>(), 48);
        assert_eq!(std::mem::offset_of!(SyntheticAuthCredentials, id), 8);
        assert_eq!(std::mem::offset_of!(SyntheticAuthCredentials, token), 16);
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthCredentials, credential_type),
            24
        );
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthCredentials, system_auth_credentials_options),
            32
        );
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthCredentials, external_type),
            40
        );
        assert_eq!(std::mem::size_of::<SyntheticAuthLoginOptions>(), 32);
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthLoginOptions, credentials),
            8
        );
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthLoginOptions, scope_flags),
            16
        );
        assert_eq!(
            std::mem::offset_of!(SyntheticAuthLoginOptions, login_flags),
            24
        );
        assert_eq!(std::mem::size_of::<SyntheticConnectLoginOptions>(), 24);
        assert_eq!(std::mem::size_of::<ConnectLoginCallbackInfo>(), 32);
    }

    #[test]
    fn auth_credentials_offsets_keep_legacy_external_type_order() {
        let layout = auth_credentials_layout(3, 8).unwrap();
        assert_eq!(layout.external_type, 28);
        assert_eq!(layout.system_auth_credentials_options, 32);
        assert_eq!(layout.size, 40);
    }

    #[test]
    fn auth_credentials_offsets_match_current_api4_64_bit_eos_bindings() {
        let layout = auth_credentials_layout(4, 8).unwrap();

        assert_eq!(layout.id, 8);
        assert_eq!(layout.token, 16);
        assert_eq!(layout.credential_type, 24);
        assert_eq!(layout.system_auth_credentials_options, 32);
        assert_eq!(layout.external_type, 40);
        assert_eq!(layout.size, 48);
        assert!(auth_credentials_layout(99, 8).is_none());
    }
}
