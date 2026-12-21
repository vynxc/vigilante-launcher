//! Steam client hooks installed once `steamclient64.dll` is mapped.
//!
//! Everything fails open: a missing signature disables only the corresponding
//! feature and is recorded in the event log; Steam continues normally.

use std::collections::HashSet;
use std::ffi::{c_char, c_void, CStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;

use freebooter_core::config;
use freebooter_core::steam_adapter::{self, DepotEntry};
use freebooter_core::win64_patterns as wp;
use freebooter_core::win_launch;
use parking_lot::Mutex;

use crate::detour::Detour;
use crate::patterns::{ModuleImage, PatternResolver};

pub static CHECK_APP_OWNERSHIP_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static GET_SUBSCRIBED_APPS_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static CONFIG_STORE_GET_BINARY_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static BUILD_DEPOT_DEPENDENCY_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static LOAD_PACKAGE_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static GET_PACKAGE_INFO_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static SPAWN_PROCESS_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static BBUILD_AND_ASYNC_SEND_FRAME_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static RECV_PKT_TRAMP: AtomicUsize = AtomicUsize::new(0);
pub static CREATE_PROCESS_TRAMP: AtomicUsize = AtomicUsize::new(0);

static CUTL_MEMORY_GROW_ADDR: AtomicUsize = AtomicUsize::new(0);
static MARK_LICENSE_AS_CHANGED_ADDR: AtomicUsize = AtomicUsize::new(0);
static PROCESS_PENDING_LICENSE_UPDATES_ADDR: AtomicUsize = AtomicUsize::new(0);

static CUSER_PTR: AtomicUsize = AtomicUsize::new(0);
static PACKAGE_INFO_CACHE: AtomicUsize = AtomicUsize::new(0);
static ANON_PACKAGE_INFO: AtomicUsize = AtomicUsize::new(0);
static LAST_SPAWN_APP_ID: AtomicU32 = AtomicU32::new(0);
static SPAWNED_REAL_APP_ID: AtomicU32 = AtomicU32::new(0);
static PACKAGE_EXTEND_PENDING: AtomicBool = AtomicBool::new(true);
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static OWNERSHIP_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static SUBSCRIBED_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static CREATE_PROCESS_INSTALLED: AtomicBool = AtomicBool::new(false);
pub static CREATE_PROCESS_A_TRAMP: AtomicUsize = AtomicUsize::new(0);

struct SendDetour(Detour);
unsafe impl Send for SendDetour {}

static DETOURS: OnceLock<Mutex<Vec<SendDetour>>> = OnceLock::new();
static STEAM_DIR: OnceLock<PathBuf> = OnceLock::new();
static CORE_MODULE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

#[repr(C)]
pub struct CUtlVectorDepotEntry {
    pub memory: *mut DepotEntry,
    pub alloc_count: i32,
    pub grow_size: i32,
    pub size: i32,
}

const _: [(); 24] = [(); std::mem::size_of::<CUtlVectorDepotEntry>()];

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AppOwnershipInfo {
    pub package_id: u32,
    pub release_state: u32,
    pub steam_id32: u32,
    pub master_subscription_app_id: u32,
    pub trial_seconds: u32,
    pub exist_in_package_nums: u32,
    pub purchase_country_code: [u8; 4],
    pub timestamp: u32,
    pub time_expire: u32,
    pub owns_license: u8,
    pub license_expired: u8,
    pub is_permanent: u8,
    pub low_violence: u8,
    pub free_license: u8,
    pub region_restricted: u8,
    pub from_free_weekend: u8,
    pub license_locked: u8,
    pub license_pending: u8,
    pub retail_license: u8,
    pub auto_grant: u8,
    pub license_permanent: u8,
    pub guest_pass: u8,
    pub borrowed: u8,
    pub any_site_license: u8,
    pub all_site_licenses: u8,
    pub all_activation_required: u8,
    pub family_shared: u8,
    pub _pad: [u8; 2],
}

const _: [(); 0x38] = [(); std::mem::size_of::<AppOwnershipInfo>()];
const _: [(); 0x24] = [(); std::mem::offset_of!(AppOwnershipInfo, owns_license)];
const _: [(); 0x35] = [(); std::mem::offset_of!(AppOwnershipInfo, family_shared)];

pub unsafe fn original_fn<T: Copy>(slot: &AtomicUsize) -> Option<T> {
    let addr = slot.load(Ordering::Acquire);
    if addr == 0 {
        None
    } else {
        Some(std::mem::transmute_copy(&addr))
    }
}

pub fn set_core_module(module: *mut c_void) {
    CORE_MODULE.store(module, Ordering::Release);
}

fn core_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    let module = CORE_MODULE.load(Ordering::Acquire);
    if module.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    buf.truncate(len);
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buf));
    path.parent().map(Path::to_path_buf)
}

fn steam_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("FREEBOOTER_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_steam_dir().ok())
}

fn install_hook(label: &str, target: usize, replacement: usize, trampoline: &AtomicUsize) -> bool {
    if target == 0 {
        return false;
    }
    match unsafe { Detour::install(target, replacement) } {
        Ok(detour) => {
            let tramp = detour.trampoline_addr();
            trampoline.store(tramp, Ordering::Release);
            DETOURS
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .push(SendDetour(detour));
            crate::write_event(&serde_json::json!({
                "event": "freebooter_windows_hook_installed",
                "hook": label,
                "target": format!("{target:#x}"),
                "trampoline": format!("{tramp:#x}"),
            }));
            true
        }
        Err(err) => {
            crate::write_event(&serde_json::json!({
                "event": "freebooter_windows_hook_error",
                "hook": label,
                "target": format!("{target:#x}"),
                "error": err,
            }));
            false
        }
    }
}

pub fn install_all(module_base: usize) -> bool {
    if HOOKS_INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let Some(module) = (unsafe { ModuleImage::parse(module_base) }) else {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_windows_hook_error",
            "error": "failed to parse steamclient64.dll image",
        }));
        return false;
    };
    let Some(steam_dir) = steam_dir_from_env() else {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_windows_hook_error",
            "error": "could not determine Steam directory",
        }));
        return false;
    };
    let _ = STEAM_DIR.set(steam_dir.clone());
    let resolver = PatternResolver::load(&steam_dir);

    let resolve = |names: &[&str], primary: &wp::Win64Pattern, alt: Option<&wp::Win64Pattern>| {
        resolver.resolve(&module, names, primary, alt)
    };

    let check = resolve(
        &["CheckAppOwnership", "CUser::CheckAppOwnership"],
        &wp::CUSER_CHECK_APP_OWNERSHIP,
        None,
    );
    let subscribed = resolve(
        &["GetSubscribedApps", "CUser::GetSubscribedApps"],
        &wp::CUSER_GET_SUBSCRIBED_APPS,
        None,
    );
    let config_store = resolve(
        &["ConfigStoreGetBinary", "LoadDepotDecryptionKey"],
        &wp::LOAD_DEPOT_DECRYPTION_KEY,
        None,
    );
    let build_depot = resolve(&["BuildDepotDependency"], &wp::BUILD_DEPOT_DEPENDENCY, None);
    let load_package = resolve(&["LoadPackage"], &wp::LOAD_PACKAGE, None);
    let get_package_info = resolve(&["GetPackageInfo"], &wp::GET_PACKAGE_INFO, None);
    let cutl_memory_grow = resolve(&["CUtlMemoryGrow"], &wp::CUTL_MEMORY_GROW, None);
    let mark_license = resolve(
        &["MarkLicenseAsChanged"],
        &wp::MARK_LICENSE_AS_CHANGED,
        Some(&wp::MARK_LICENSE_AS_CHANGED_V2),
    );
    let process_pending = resolve(
        &["ProcessPendingLicenseUpdates"],
        &wp::PROCESS_PENDING_LICENSE_UPDATES,
        None,
    );
    let spawn_process = resolve(
        &["SpawnProcess", "CUser::SpawnProcess"],
        &wp::CUSER_SPAWN_PROCESS,
        None,
    );
    let send_frame = resolve(
        &["BBuildAndAsyncSendFrame"],
        &wp::BBUILD_AND_ASYNC_SEND_FRAME,
        None,
    );
    let recv_pkt = resolve(&["RecvPkt"], &wp::RECV_PKT, None);

    crate::write_event(&serde_json::json!({
        "event": "freebooter_windows_patterns",
        "module_base": format!("{module_base:#x}"),
        "module_size": module.size,
        "dll_sha256": resolver.sha256,
        "verified_dll": resolver.sha256 == wp::VERIFIED_STEAMCLIENT64_SHA256,
        "online_patterns": resolver.from_online,
        "messages": resolver.messages,
        "check_app_ownership": check.map(|a| format!("{a:#x}")),
        "get_subscribed_apps": subscribed.map(|a| format!("{a:#x}")),
        "config_store_get_binary": config_store.map(|a| format!("{a:#x}")),
        "build_depot_dependency": build_depot.map(|a| format!("{a:#x}")),
        "load_package": load_package.map(|a| format!("{a:#x}")),
        "get_package_info": get_package_info.map(|a| format!("{a:#x}")),
        "cutl_memory_grow": cutl_memory_grow.map(|a| format!("{a:#x}")),
        "spawn_process": spawn_process.map(|a| format!("{a:#x}")),
        "send_frame": send_frame.map(|a| format!("{a:#x}")),
        "recv_pkt": recv_pkt.map(|a| format!("{a:#x}")),
    }));

    let mut installed = 0usize;
    if let Some(addr) = check {
        if install_hook(
            "CheckAppOwnership",
            addr,
            hk_check_app_ownership as *const () as usize,
            &CHECK_APP_OWNERSHIP_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = subscribed {
        if install_hook(
            "GetSubscribedApps",
            addr,
            hk_get_subscribed_apps as *const () as usize,
            &GET_SUBSCRIBED_APPS_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = config_store {
        if install_hook(
            "ConfigStoreGetBinary",
            addr,
            hk_config_store_get_binary as *const () as usize,
            &CONFIG_STORE_GET_BINARY_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = build_depot {
        if install_hook(
            "BuildDepotDependency",
            addr,
            hk_build_depot_dependency as *const () as usize,
            &BUILD_DEPOT_DEPENDENCY_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = load_package {
        if install_hook(
            "LoadPackage",
            addr,
            hk_load_package as *const () as usize,
            &LOAD_PACKAGE_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = get_package_info {
        if install_hook(
            "GetPackageInfo",
            addr,
            hk_get_package_info as *const () as usize,
            &GET_PACKAGE_INFO_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = spawn_process {
        if install_hook(
            "SpawnProcess",
            addr,
            hk_spawn_process as *const () as usize,
            &SPAWN_PROCESS_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = send_frame {
        if install_hook(
            "BBuildAndAsyncSendFrame",
            addr,
            crate::proto::hk_build_and_async_send_frame as *const () as usize,
            &BBUILD_AND_ASYNC_SEND_FRAME_TRAMP,
        ) {
            installed += 1;
        }
    }
    if let Some(addr) = recv_pkt {
        if install_hook(
            "RecvPkt",
            addr,
            crate::proto::hk_recv_pkt as *const () as usize,
            &RECV_PKT_TRAMP,
        ) {
            installed += 1;
        }
    }

    if let Some(addr) = cutl_memory_grow {
        CUTL_MEMORY_GROW_ADDR.store(addr, Ordering::Release);
    }
    if let Some(addr) = mark_license {
        MARK_LICENSE_AS_CHANGED_ADDR.store(addr, Ordering::Release);
    }
    if let Some(addr) = process_pending {
        PROCESS_PENDING_LICENSE_UPDATES_ADDR.store(addr, Ordering::Release);
    }

    let core_ready = CHECK_APP_OWNERSHIP_TRAMP.load(Ordering::Acquire) != 0
        && GET_SUBSCRIBED_APPS_TRAMP.load(Ordering::Acquire) != 0;
    if !core_ready {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_windows_hooks_incomplete",
            "installed": installed,
            "reason": "required ownership/subscribed hooks were not resolved",
        }));
        return false;
    }
    install_create_process_hook();
    HOOKS_INSTALLED.store(true, Ordering::Release);
    crate::write_event(&serde_json::json!({
        "event": "freebooter_windows_hooks_installed",
        "installed": installed,
        "create_process_hooked": CREATE_PROCESS_INSTALLED.load(Ordering::Acquire),
    }));
    true
}

pub fn refresh_license_after_lua_change() {
    PACKAGE_EXTEND_PENDING.store(true, Ordering::Release);
    let _ = try_extend_anonymous_package();
    refresh_license_now();
}

fn refresh_license_now() {
    let cuser = CUSER_PTR.load(Ordering::Acquire) as *mut c_void;
    let mark_addr = MARK_LICENSE_AS_CHANGED_ADDR.load(Ordering::Acquire);
    let process_addr = PROCESS_PENDING_LICENSE_UPDATES_ADDR.load(Ordering::Acquire);
    if cuser.is_null() || mark_addr == 0 || process_addr == 0 {
        return;
    }
    unsafe {
        let mark: unsafe extern "system" fn(*mut c_void, u32, u8) -> i64 =
            std::mem::transmute(mark_addr);
        let process: unsafe extern "system" fn(*mut c_void) -> u8 =
            std::mem::transmute(process_addr);
        mark(cuser, 0, 1);
        let changed = process(cuser);
        crate::write_event(&serde_json::json!({
            "event": "freebooter_windows_license_refresh",
            "cuser": format!("{cuser:p}"),
            "processed": changed != 0,
        }));
    }
}

fn active_user_id() -> u32 {
    let value = freebooter_core::windows_support::active_user();
    if value != 0 {
        return value;
    }
    1
}

fn try_extend_anonymous_package() -> bool {
    let Some(index) = crate::INDEX.get() else {
        return false;
    };
    let mut p_info = ANON_PACKAGE_INFO.load(Ordering::Acquire);
    if p_info == 0 {
        let cache = PACKAGE_INFO_CACHE.load(Ordering::Acquire);
        if cache == 0 {
            return false;
        }
        let Some(get_pkg) = (unsafe {
            original_fn::<unsafe extern "system" fn(*mut c_void, u32, u64) -> *mut c_void>(
                &GET_PACKAGE_INFO_TRAMP,
            )
        }) else {
            return false;
        };
        let mut pkg = unsafe { get_pkg(cache as *mut c_void, 0, 10_660_652_434_190_618_804u64) };
        if pkg.is_null() {
            pkg = unsafe { get_pkg(cache as *mut c_void, 0, 0) };
        }
        if pkg.is_null() {
            return false;
        }
        p_info = pkg as usize;
        ANON_PACKAGE_INFO.store(p_info, Ordering::Release);
    }
    let pkg = p_info as *mut u8;
    let data_ptr_ptr = unsafe { pkg.add(0x40) as *mut *mut u32 };
    let alloc_ptr = unsafe { pkg.add(0x48) as *mut i32 };
    let size_ptr = unsafe { pkg.add(0x50) as *mut i32 };
    let (alloc, size, data) = unsafe { (*alloc_ptr, *size_ptr, *data_ptr_ptr) };
    if alloc < 0 || size < 0 || size > alloc || alloc > 1_000_000 {
        return false;
    }
    let mut existing = HashSet::new();
    if !data.is_null() && size > 0 {
        for i in 0..size as usize {
            existing.insert(unsafe { *data.add(i) });
        }
    }
    let want: Vec<u32> = index
        .managed_app_ids()
        .into_iter()
        .filter(|id| *id != 0 && !existing.contains(id))
        .collect();
    if want.is_empty() {
        return true;
    }
    let grow_addr = CUTL_MEMORY_GROW_ADDR.load(Ordering::Acquire);
    if grow_addr == 0 {
        return false;
    }
    let needed = size.saturating_add(want.len() as i32);
    if needed > alloc {
        let grow: unsafe extern "system" fn(*mut c_void, i32) =
            unsafe { std::mem::transmute(grow_addr) };
        unsafe {
            grow(pkg.add(0x40) as *mut c_void, needed - alloc);
        }
    }
    let (new_alloc, new_size, new_data) = unsafe { (*alloc_ptr, *size_ptr, *data_ptr_ptr) };
    if new_alloc < needed || new_data.is_null() || new_size < 0 || new_size > new_alloc {
        return false;
    }
    unsafe {
        for (offset, id) in want.iter().enumerate() {
            *new_data.add(new_size as usize + offset) = *id;
        }
        *size_ptr = new_size + want.len() as i32;
    }
    crate::write_event(&serde_json::json!({
        "event": "freebooter_windows_package_extended",
        "app_ids": want,
        "size_before": size,
        "size_after": new_size + want.len() as i32,
    }));
    true
}

fn maybe_extend_anonymous_package() {
    if PACKAGE_EXTEND_PENDING.swap(false, Ordering::AcqRel) {
        if !try_extend_anonymous_package() {
            PACKAGE_EXTEND_PENDING.store(true, Ordering::Release);
        }
    }
}

unsafe extern "system" fn hk_check_app_ownership(
    this: *mut c_void,
    app_id: u32,
    info: *mut AppOwnershipInfo,
) -> u64 {
    if !this.is_null() {
        CUSER_PTR.store(this as usize, Ordering::Release);
    }
    let Some(original) = (unsafe {
        original_fn::<unsafe extern "system" fn(*mut c_void, u32, *mut AppOwnershipInfo) -> u64>(
            &CHECK_APP_OWNERSHIP_TRAMP,
        )
    }) else {
        return 0;
    };
    let result = unsafe { original(this, app_id, info) };
    maybe_extend_anonymous_package();
    let Some(index) = crate::INDEX.get() else {
        return result;
    };
    if info.is_null() || !index.is_app_unlocked(app_id) {
        return result;
    }
    let owner = active_user_id();
    let info = unsafe { &mut *info };
    info.package_id = 0;
    info.release_state = 4;
    info.steam_id32 = owner;
    info.exist_in_package_nums = info.exist_in_package_nums.max(1);
    info.owns_license = 1;
    info.license_expired = 0;
    info.is_permanent = 1;
    info.low_violence = 0;
    info.free_license = 0;
    info.region_restricted = 0;
    info.from_free_weekend = 0;
    info.license_locked = 0;
    info.license_pending = 0;
    info.retail_license = 0;
    info.auto_grant = 0;
    info.license_permanent = 1;
    info.guest_pass = 0;
    info.borrowed = 0;
    info.any_site_license = 0;
    info.all_site_licenses = 0;
    info.all_activation_required = 0;
    info.family_shared = 0;
    let count = OWNERSHIP_LOG_COUNT.fetch_add(1, Ordering::Relaxed);
    if count < 64 || app_id == 480 || app_id == 2592160 {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_check_app_ownership",
            "app_id": app_id,
            "original_result": result,
            "owner": owner,
            "unlocked": true,
        }));
    }
    1
}

unsafe extern "system" fn hk_get_subscribed_apps(
    this: *mut c_void,
    app_list: *mut u32,
    size: u32,
    a3: u8,
) -> u32 {
    if !this.is_null() {
        CUSER_PTR.store(this as usize, Ordering::Release);
    }
    let Some(original) = (unsafe {
        original_fn::<unsafe extern "system" fn(*mut c_void, *mut u32, u32, u8) -> u32>(
            &GET_SUBSCRIBED_APPS_TRAMP,
        )
    }) else {
        return 0;
    };
    let original_count = unsafe { original(this, app_list, size, a3) };
    let Some(index) = crate::INDEX.get() else {
        return original_count;
    };
    let extras = index.managed_app_ids();
    let mut count = original_count;
    if !app_list.is_null() && size > 0 {
        let buf = unsafe { std::slice::from_raw_parts_mut(app_list, size as usize) };
        for app_id in &extras {
            let used = count.min(buf.len() as u32) as usize;
            if buf[..used].contains(app_id) {
                continue;
            }
            if used >= buf.len() {
                break;
            }
            buf[used] = *app_id;
            count += 1;
        }
    } else {
        count = count.saturating_add(extras.len() as u32);
    }
    let log_count = SUBSCRIBED_LOG_COUNT.fetch_add(1, Ordering::Relaxed);
    if log_count < 16 {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_get_subscribed_apps",
            "original_count": original_count,
            "returned_count": count,
            "buffer_size": size,
            "managed_app_ids": extras,
        }));
    }
    count
}

unsafe fn depot_id_from_key_name(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    let marker = if let Some(pos) = lower.rfind("\\decryptionkey") {
        (pos, '\\')
    } else if let Some(pos) = lower.rfind("/decryptionkey") {
        (pos, '/')
    } else {
        return None;
    };
    let (pos, sep) = marker;
    let prefix = &name[..pos];
    let start = prefix.rfind(sep).map(|idx| idx + 1).unwrap_or(0);
    prefix[start..].trim().parse::<u32>().ok()
}

unsafe extern "system" fn hk_config_store_get_binary(
    this: *mut c_void,
    store: u32,
    key_name: *const c_char,
    key: *mut u8,
    key_size: u32,
) -> i32 {
    let Some(original) = (unsafe {
        original_fn::<unsafe extern "system" fn(*mut c_void, u32, *const c_char, *mut u8, u32) -> i32>(
            &CONFIG_STORE_GET_BINARY_TRAMP,
        )
    }) else {
        return 0;
    };
    if key_name.is_null() || key.is_null() || key_size < 32 {
        return unsafe { original(this, store, key_name, key, key_size) };
    }
    let Ok(name) = unsafe { CStr::from_ptr(key_name) }.to_str() else {
        return unsafe { original(this, store, key_name, key, key_size) };
    };
    let Some(depot_id) = (unsafe { depot_id_from_key_name(name) }) else {
        return unsafe { original(this, store, key_name, key, key_size) };
    };
    let mut source = "lua";
    let mut key_bytes = crate::INDEX
        .get()
        .and_then(|index| steam_adapter::prepare_depot_key(index, depot_id));
    if key_bytes.is_none() {
        if let Some(saved) = freebooter_core::windows_support::read_depot_key(depot_id) {
            if saved.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&saved);
                key_bytes = Some(arr);
                source = "registry";
            }
        }
    }
    let Some(key_bytes) = key_bytes else {
        return unsafe { original(this, store, key_name, key, key_size) };
    };
    unsafe {
        std::ptr::copy_nonoverlapping(key_bytes.as_ptr(), key, 32);
    }
    crate::write_event(&serde_json::json!({
        "event": "freebooter_depot_key_injected",
        "depot_id": depot_id,
        "source": source,
        "key_name": name,
    }));
    32
}

unsafe extern "system" fn hk_build_depot_dependency(
    this: *mut c_void,
    app_id: u32,
    user_config: *mut c_void,
    depot_info: *mut CUtlVectorDepotEntry,
    shared_depot_info: *mut CUtlVectorDepotEntry,
    steam_app: *mut c_void,
    build_id: *mut u32,
    beta_fallback: *mut u8,
) -> u8 {
    let Some(original) = (unsafe {
        original_fn::<
            unsafe extern "system" fn(
                *mut c_void,
                u32,
                *mut c_void,
                *mut CUtlVectorDepotEntry,
                *mut CUtlVectorDepotEntry,
                *mut c_void,
                *mut u32,
                *mut u8,
            ) -> u8,
        >(&BUILD_DEPOT_DEPENDENCY_TRAMP)
    }) else {
        return 0;
    };
    let result = unsafe {
        original(
            this,
            app_id,
            user_config,
            depot_info,
            shared_depot_info,
            steam_app,
            build_id,
            beta_fallback,
        )
    };
    if result == 0 {
        return result;
    }
    let Some(index) = crate::INDEX.get() else {
        return result;
    };
    let steam_dir = STEAM_DIR.get().cloned();
    let mut patched = 0usize;
    let mut seen = 0usize;
    for vec_ptr in [depot_info, shared_depot_info] {
        if vec_ptr.is_null() {
            continue;
        }
        let vec = unsafe { &*vec_ptr };
        if vec.memory.is_null() || vec.size <= 0 || vec.size > 100_000 {
            continue;
        }
        let entries = unsafe { std::slice::from_raw_parts_mut(vec.memory, vec.size as usize) };
        let report = steam_adapter::patch_depot_entries(index, entries, steam_dir.as_deref());
        seen += report.entries_seen;
        patched += report.entries_patched;
    }
    if patched > 0 {
        crate::write_event(&serde_json::json!({
            "event": "freebooter_build_depot_patched",
            "app_id": app_id,
            "entries_seen": seen,
            "entries_patched": patched,
        }));
    }
    result
}

unsafe extern "system" fn hk_load_package(
    p_info: *mut c_void,
    sha1: *mut u8,
    cn: i32,
    kv_buf: *mut c_void,
) -> u8 {
    let Some(original) = (unsafe {
        original_fn::<unsafe extern "system" fn(*mut c_void, *mut u8, i32, *mut c_void) -> u8>(
            &LOAD_PACKAGE_TRAMP,
        )
    }) else {
        return 0;
    };
    let ok = unsafe { original(p_info, sha1, cn, kv_buf) };
    if ok != 0 && !p_info.is_null() {
        let pkg_id = unsafe { *(p_info as *const u32) };
        if pkg_id == 0 {
            ANON_PACKAGE_INFO.store(p_info as usize, Ordering::Release);
            PACKAGE_EXTEND_PENDING.store(true, Ordering::Release);
            let _ = try_extend_anonymous_package();
        }
    }
    ok
}

unsafe extern "system" fn hk_get_package_info(
    this: *mut c_void,
    package_id: u32,
    access_token: u64,
) -> *mut c_void {
    if !this.is_null() {
        PACKAGE_INFO_CACHE.store(this as usize, Ordering::Release);
    }
    let Some(original) = (unsafe {
        original_fn::<unsafe extern "system" fn(*mut c_void, u32, u64) -> *mut c_void>(
            &GET_PACKAGE_INFO_TRAMP,
        )
    }) else {
        return ptr::null_mut();
    };
    unsafe { original(this, package_id, access_token) }
}

fn config_for_launch() -> Option<config::Config> {
    let path = config::default_config_path().ok()?;
    config::load_or_create(&path).ok()
}

unsafe fn c_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}

struct ProcessEnvGuard {
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl ProcessEnvGuard {
    fn apply(pairs: &[(&'static str, String)]) -> Self {
        let mut saved = Vec::with_capacity(pairs.len());
        for (key, value) in pairs {
            saved.push((*key, std::env::var_os(key)));
            std::env::set_var(key, value);
        }
        Self { saved }
    }
}

impl Drop for ProcessEnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.saved.drain(..).rev() {
            if let Some(value) = value {
                std::env::set_var(key, value);
            } else {
                std::env::remove_var(key);
            }
        }
    }
}

fn epic_log_path(app_id: u32) -> Option<PathBuf> {
    config::config_dir()
        .ok()
        .map(|dir| dir.join("epic_fix").join(format!("eos-{app_id}.log")))
}

pub(crate) fn active_spacewar_launch() -> Option<(u32, Option<String>)> {
    let app_id = SPAWNED_REAL_APP_ID.load(Ordering::Acquire);
    if app_id == 0 || app_id == win_launch::SPACEWAR_APP_ID {
        return None;
    }
    let cfg = config_for_launch()?;
    if !win_launch::is_spacewar_fix(&cfg, app_id) {
        return None;
    }
    Some((app_id, win_launch::configured_game_name(&cfg, app_id)))
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn hk_spawn_process(
    this: *mut c_void,
    binary_path: *const c_char,
    command_line: *const c_char,
    working_dir: *const c_char,
    game_id: *mut u64,
    steam_app_data: *mut c_void,
    app_id: u32,
    flags: u32,
    launch_source: u32,
    unknown: u32,
    out_error: *mut u32,
) -> u32 {
    let Some(original) = (unsafe {
        original_fn::<
            unsafe extern "system" fn(
                *mut c_void,
                *const c_char,
                *const c_char,
                *const c_char,
                *mut u64,
                *mut c_void,
                u32,
                u32,
                u32,
                u32,
                *mut u32,
            ) -> u32,
        >(&SPAWN_PROCESS_TRAMP)
    }) else {
        return 0;
    };
    let mut effective_app_id = app_id;
    let binary = unsafe { c_string(binary_path) };
    let cmd = unsafe { c_string(command_line) };
    let wd = unsafe { c_string(working_dir) };
    let raw_game_id = if game_id.is_null() {
        0
    } else {
        unsafe { *game_id }
    };
    let working_dir_path = (!wd.is_empty()).then(|| PathBuf::from(&wd));
    let binary_install_dir = Path::new(&binary)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let mut env_guard: Option<ProcessEnvGuard> = None;
    let mut spacewar_plan = None;
    if let Some(cfg) = config_for_launch() {
        let plan = win_launch::plan_spawn_process(
            &cfg,
            raw_game_id,
            app_id,
            working_dir_path.as_deref(),
            binary_install_dir.as_deref(),
        );
        let real_app_id = plan.real_app_id;
        effective_app_id = plan.effective_un_app_id;
        if plan.rewrite_to_spacewar {
            if !game_id.is_null() {
                unsafe {
                    *game_id = plan.effective_game_id;
                }
            }
            SPAWNED_REAL_APP_ID.store(real_app_id, Ordering::Release);
        }
        if real_app_id != 0 {
            LAST_SPAWN_APP_ID.store(real_app_id, Ordering::Release);
        }
        if plan.launch.apply_epic_env && real_app_id != 0 {
            let log_path = epic_log_path(real_app_id);
            let pairs = win_launch::epic_env_pairs(&plan.launch, log_path.as_deref());
            env_guard = Some(ProcessEnvGuard::apply(&pairs));
        }
        if plan.rewrite_to_spacewar || plan.launch.apply_epic_env {
            crate::write_event(&serde_json::json!({
                "event": if plan.rewrite_to_spacewar {
                    "freebooter_spacewar_rewrite"
                } else {
                    "freebooter_spawn_process_eos_handoff"
                },
                "real_app_id": real_app_id,
                "game_id_before": raw_game_id,
                "game_id_after": plan.effective_game_id,
                "un_app_id_after": effective_app_id,
                "spacewar_fix": plan.rewrite_to_spacewar,
                "epic_fix": plan.launch.apply_epic_env,
                "eos_dll": plan.launch.eos_dll,
                "binary": binary,
                "command_line": cmd,
                "working_dir": wd,
            }));
        }
        spacewar_plan = Some(plan);
    }
    let result = unsafe {
        original(
            this,
            binary_path,
            command_line,
            working_dir,
            game_id,
            steam_app_data,
            effective_app_id,
            flags,
            launch_source,
            unknown,
            out_error,
        )
    };
    drop(env_guard);
    if let Some(plan) = spacewar_plan {
        if plan.rewrite_to_spacewar {
            crate::write_event(&serde_json::json!({
                "event": "freebooter_spawn_process_return",
                "real_app_id": plan.real_app_id,
                "result": result,
                "out_error": if out_error.is_null() {
                    None
                } else {
                    Some(unsafe { *out_error })
                },
            }));
        }
    }
    result
}

fn contains_process_dir(haystack: &str, dir: &Path) -> bool {
    let dir_text = dir
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    dir_text.len() > 3 && haystack.contains(&dir_text)
}

struct ProcessPlan {
    app_id: u32,
    launch: win_launch::WindowsLaunchPlan,
    inject_dll: Option<PathBuf>,
}

fn plan_process_launch(
    application: &str,
    command_line: &str,
    current_dir: &str,
) -> Option<ProcessPlan> {
    let cfg = config_for_launch()?;
    let steam_dir = steam_dir_from_env()?;
    let mut managed = cfg.all_app_ids();
    if let Some(index) = crate::INDEX.get() {
        managed.extend(index.managed_app_ids());
    }
    managed.sort_unstable();
    managed.dedup();
    let haystack = format!(
        "{}\n{}\n{}",
        application.to_ascii_lowercase(),
        command_line.to_ascii_lowercase(),
        current_dir.to_ascii_lowercase()
    );
    let mut best: Option<(usize, u32, PathBuf)> = None;
    for id in managed {
        let Some(dir) = freebooter_core::steamstub::app_install_dir(&steam_dir, id) else {
            continue;
        };
        if contains_process_dir(&haystack, &dir) {
            let len = dir.as_os_str().len();
            if best.as_ref().is_none_or(|(best_len, _, _)| len > *best_len) {
                best = Some((len, id, dir));
            }
        }
    }
    let (app_id, install_dir) = if let Some((_, id, dir)) = best {
        (id, dir)
    } else {
        let last = LAST_SPAWN_APP_ID.load(Ordering::Acquire);
        if last == 0 {
            return None;
        }
        let dir = freebooter_core::steamstub::app_install_dir(&steam_dir, last)?;
        (last, dir)
    };
    let launch = win_launch::plan_windows_launch(&cfg, app_id, Some(&install_dir), None);
    if !launch.spacewar_fix && !launch.epic_fix && !launch.apply_epic_env {
        return None;
    }
    let inject_dll = if launch.inject_eos_win64 {
        core_dir()
            .map(|dir| dir.join("vigilante_eos.dll"))
            .filter(|path| path.is_file())
    } else {
        None
    };
    Some(ProcessPlan {
        app_id,
        launch,
        inject_dll,
    })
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

unsafe fn read_environment_block(ptr: *const c_void) -> Vec<String> {
    let mut out = Vec::new();
    if ptr.is_null() {
        return out;
    }
    let mut cursor = ptr as *const u16;
    loop {
        if *cursor == 0 {
            break;
        }
        let mut len = 0usize;
        while len < 32768 && *cursor.add(len) != 0 {
            len += 1;
        }
        if len >= 32768 {
            break;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(cursor, len));
        out.push(text);
        cursor = cursor.add(len + 1);
    }
    out
}

unsafe fn ansi_bytes_to_string(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    if bytes.is_empty() {
        return String::new();
    }
    let len = unsafe {
        MultiByteToWideChar(0, 0, bytes.as_ptr(), bytes.len() as i32, ptr::null_mut(), 0)
    };
    if len <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe {
        MultiByteToWideChar(
            0,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            len,
        )
    };
    if written <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    wide.truncate(written as usize);
    String::from_utf16_lossy(&wide)
}

unsafe fn ansi_ptr_to_string(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while len < 32768 && *ptr.add(len) != 0 {
            len += 1;
        }
        if len == 0 || len >= 32768 {
            return String::new();
        }
        ansi_bytes_to_string(std::slice::from_raw_parts(ptr, len))
    }
}

fn string_to_ansi_bytes(text: &str) -> Vec<u8> {
    use windows_sys::Win32::Globalization::WideCharToMultiByte;
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Vec::new();
    }
    let len = unsafe {
        WideCharToMultiByte(
            0,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            ptr::null_mut(),
            0,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if len <= 0 {
        return text.as_bytes().to_vec();
    }
    let mut out = vec![0u8; len as usize];
    let written = unsafe {
        WideCharToMultiByte(
            0,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            out.as_mut_ptr(),
            len,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if written <= 0 {
        return text.as_bytes().to_vec();
    }
    out.truncate(written as usize);
    out
}

unsafe fn read_environment_block_ansi(ptr: *const c_void) -> Vec<String> {
    let mut out = Vec::new();
    if ptr.is_null() {
        return out;
    }
    let mut cursor = ptr as *const u8;
    loop {
        if unsafe { *cursor } == 0 {
            break;
        }
        let mut len = 0usize;
        unsafe {
            while len < 32768 && *cursor.add(len) != 0 {
                len += 1;
            }
        }
        if len >= 32768 {
            break;
        }
        let bytes = unsafe { std::slice::from_raw_parts(cursor, len) };
        out.push(unsafe { ansi_bytes_to_string(bytes) });
        cursor = unsafe { cursor.add(len + 1) };
    }
    out
}

fn build_environment_block_ansi(entries: &mut Vec<String>) -> Vec<u8> {
    entries.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    let mut block = Vec::new();
    for entry in entries.iter() {
        block.extend_from_slice(&string_to_ansi_bytes(entry));
        block.push(0);
    }
    block.push(0);
    block
}

fn build_environment_block(entries: &mut Vec<String>) -> Vec<u16> {
    entries.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    let mut block = Vec::new();
    for entry in entries.iter() {
        block.extend(entry.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn inject_dll_into_process(process: *mut c_void, dll_path: &Path) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
    };
    use windows_sys::Win32::System::Threading::{
        CreateRemoteThread, WaitForSingleObject, INFINITE,
    };
    let mut path: Vec<u16> = dll_path.as_os_str().encode_wide().collect();
    path.push(0);
    let bytes = path.len() * 2;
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
            path.as_ptr() as *const c_void,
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
    // Resolve kernel32!LoadLibraryW to its real mapping address. Casting the
    // linker import (as opposed to GetProcAddress) yields a thunk inside
    // vigilante_core.dll, which is not mapped in the target process yet.
    let kernel32 =
        unsafe { GetModuleHandleW("kernel32.dll\0".encode_utf16().collect::<Vec<_>>().as_ptr()) };
    let load_library = if kernel32.is_null() {
        None
    } else {
        unsafe { GetProcAddress(kernel32, b"LoadLibraryW\0".as_ptr()) }
    };
    let Some(load_library) = load_library else {
        unsafe {
            VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        }
        return false;
    };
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
    let mut success = false;
    if !thread.is_null() {
        unsafe {
            WaitForSingleObject(thread, INFINITE);
            windows_sys::Win32::Foundation::CloseHandle(thread);
        }
        success = true;
    }
    unsafe {
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
    }
    success
}

pub fn install_create_process_hook() {
    if CREATE_PROCESS_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let kernel32 =
        unsafe { GetModuleHandleW("kernel32.dll\0".encode_utf16().collect::<Vec<_>>().as_ptr()) };
    if kernel32.is_null() {
        CREATE_PROCESS_INSTALLED.store(false, Ordering::Release);
        return;
    }
    let target = unsafe { GetProcAddress(kernel32, b"CreateProcessW\0".as_ptr()) }
        .map(|f| f as usize)
        .unwrap_or(0);
    let mut installed = false;
    if install_hook(
        "CreateProcessW",
        target,
        hk_create_process_w as *const () as usize,
        &CREATE_PROCESS_TRAMP,
    ) {
        installed = true;
    }
    let target_a = unsafe { GetProcAddress(kernel32, b"CreateProcessA\0".as_ptr()) }
        .map(|f| f as usize)
        .unwrap_or(0);
    if install_hook(
        "CreateProcessA",
        target_a,
        hk_create_process_a as *const () as usize,
        &CREATE_PROCESS_A_TRAMP,
    ) {
        installed = true;
    }
    if !installed {
        CREATE_PROCESS_INSTALLED.store(false, Ordering::Release);
    }
}

type CreateProcessWFn = unsafe extern "system" fn(
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    i32,
    u32,
    *const c_void,
    *const u16,
    *const c_void,
    *mut c_void,
) -> i32;

unsafe extern "system" fn hk_create_process_w(
    application_name: *const u16,
    command_line: *mut u16,
    process_attributes: *const c_void,
    thread_attributes: *const c_void,
    inherit_handles: i32,
    creation_flags: u32,
    environment: *const c_void,
    current_directory: *const u16,
    startup_info: *const c_void,
    process_information: *mut c_void,
) -> i32 {
    use windows_sys::Win32::System::Environment::{
        FreeEnvironmentStringsW, GetEnvironmentStringsW,
    };
    use windows_sys::Win32::System::Threading::{
        ResumeThread, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    };
    let Some(original) = (unsafe { original_fn::<CreateProcessWFn>(&CREATE_PROCESS_TRAMP) }) else {
        return 0;
    };
    let app_text = wide_ptr_to_string(application_name).unwrap_or_default();
    let cmd_text = wide_ptr_to_string(command_line as *const u16).unwrap_or_default();
    let cwd_text = wide_ptr_to_string(current_directory).unwrap_or_default();
    let Some(plan) = plan_process_launch(&app_text, &cmd_text, &cwd_text) else {
        return unsafe {
            original(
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
    let mut flags = creation_flags;
    let mut env_block: Option<Vec<u16>> = None;
    let needs_env = plan.launch.rewrite_identity_vars || plan.launch.apply_epic_env;
    if needs_env {
        let mut entries = if environment.is_null() {
            let raw = unsafe { GetEnvironmentStringsW() };
            if raw.is_null() {
                Vec::new()
            } else {
                let out = unsafe { read_environment_block(raw as *const c_void) };
                unsafe {
                    FreeEnvironmentStringsW(raw);
                }
                out
            }
        } else if flags & CREATE_UNICODE_ENVIRONMENT != 0 {
            unsafe { read_environment_block(environment) }
        } else {
            unsafe { read_environment_block_ansi(environment) }
        };
        let log_path = plan
            .launch
            .apply_epic_env
            .then(|| epic_log_path(plan.app_id))
            .flatten();
        win_launch::apply_windows_launch_env(&mut entries, &plan.launch, log_path.as_deref());
        env_block = Some(build_environment_block(&mut entries));
        flags |= CREATE_UNICODE_ENVIRONMENT;
    }
    let added_suspended = plan.inject_dll.is_some()
        && !process_information.is_null()
        && flags & CREATE_SUSPENDED == 0;
    if added_suspended {
        flags |= CREATE_SUSPENDED;
    }
    let env_ptr = env_block
        .as_ref()
        .map(|block| block.as_ptr() as *const c_void)
        .unwrap_or(environment);
    let ok = unsafe {
        original(
            application_name,
            command_line,
            process_attributes,
            thread_attributes,
            inherit_handles,
            flags,
            env_ptr,
            current_directory,
            startup_info,
            process_information,
        )
    };
    if ok != 0 && !process_information.is_null() {
        let process = unsafe { *(process_information as *const *mut c_void) };
        let mut injected = false;
        if let Some(dll) = plan.inject_dll.as_ref() {
            if !process.is_null() {
                injected = inject_dll_into_process(process, dll);
            }
        }
        if added_suspended {
            let thread = unsafe {
                *((process_information as *const u8).add(std::mem::size_of::<*mut c_void>())
                    as *const *mut c_void)
            };
            if !thread.is_null() {
                unsafe {
                    ResumeThread(thread);
                }
            }
        }
        crate::write_event(&serde_json::json!({
            "event": "freebooter_launch_fix_applied",
            "app_id": plan.app_id,
            "spacewar": plan.launch.spacewar_fix,
            "epic": plan.launch.apply_epic_env || plan.launch.epic_fix,
            "eos_dll": plan.launch.eos_dll,
            "eos_inject_dll": plan.inject_dll,
            "injected_eos": injected,
            "identity_rewritten": plan.launch.rewrite_identity_vars,
            "automatic": true,
        }));
    }
    ok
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
    *mut c_void,
) -> i32;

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
    process_information: *mut c_void,
) -> i32 {
    use windows_sys::Win32::System::Environment::{
        FreeEnvironmentStringsW, GetEnvironmentStringsW,
    };
    use windows_sys::Win32::System::Threading::{
        ResumeThread, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    };
    let Some(original) = (unsafe { original_fn::<CreateProcessAFn>(&CREATE_PROCESS_A_TRAMP) })
    else {
        return 0;
    };
    let app_text = unsafe { ansi_ptr_to_string(application_name) };
    let cmd_text = unsafe { ansi_ptr_to_string(command_line as *const u8) };
    let cwd_text = unsafe { ansi_ptr_to_string(current_directory) };
    let Some(plan) = plan_process_launch(&app_text, &cmd_text, &cwd_text) else {
        return unsafe {
            original(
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
    let mut flags = creation_flags;
    let mut env_block: Option<Vec<u8>> = None;
    let needs_env = plan.launch.rewrite_identity_vars || plan.launch.apply_epic_env;
    if needs_env {
        let mut entries = if environment.is_null() {
            let raw = unsafe { GetEnvironmentStringsW() };
            if raw.is_null() {
                Vec::new()
            } else {
                let out = unsafe { read_environment_block(raw as *const c_void) };
                unsafe {
                    FreeEnvironmentStringsW(raw);
                }
                out
            }
        } else if flags & CREATE_UNICODE_ENVIRONMENT != 0 {
            unsafe { read_environment_block(environment) }
        } else {
            unsafe { read_environment_block_ansi(environment) }
        };
        let log_path = plan
            .launch
            .apply_epic_env
            .then(|| epic_log_path(plan.app_id))
            .flatten();
        win_launch::apply_windows_launch_env(&mut entries, &plan.launch, log_path.as_deref());
        env_block = Some(build_environment_block_ansi(&mut entries));
        // CreateProcessA expects an ANSI environment block.
        flags &= !CREATE_UNICODE_ENVIRONMENT;
    }
    let added_suspended = plan.inject_dll.is_some()
        && !process_information.is_null()
        && flags & CREATE_SUSPENDED == 0;
    if added_suspended {
        flags |= CREATE_SUSPENDED;
    }
    let env_ptr = env_block
        .as_ref()
        .map(|block| block.as_ptr() as *const c_void)
        .unwrap_or(environment);
    let ok = unsafe {
        original(
            application_name,
            command_line,
            process_attributes,
            thread_attributes,
            inherit_handles,
            flags,
            env_ptr,
            current_directory,
            startup_info,
            process_information,
        )
    };
    if ok != 0 && !process_information.is_null() {
        let process = unsafe { *(process_information as *const *mut c_void) };
        let mut injected = false;
        if let Some(dll) = plan.inject_dll.as_ref() {
            if !process.is_null() {
                injected = inject_dll_into_process(process, dll);
            }
        }
        if added_suspended {
            let thread = unsafe {
                *((process_information as *const u8).add(std::mem::size_of::<*mut c_void>())
                    as *const *mut c_void)
            };
            if !thread.is_null() {
                unsafe {
                    ResumeThread(thread);
                }
            }
        }
        crate::write_event(&serde_json::json!({
            "event": "freebooter_launch_fix_applied",
            "app_id": plan.app_id,
            "spacewar": plan.launch.spacewar_fix,
            "epic": plan.launch.apply_epic_env || plan.launch.epic_fix,
            "eos_dll": plan.launch.eos_dll,
            "eos_inject_dll": plan.inject_dll,
            "injected_eos": injected,
            "identity_rewritten": plan.launch.rewrite_identity_vars,
            "ansi_api": true,
            "automatic": true,
        }));
    }
    ok
}
