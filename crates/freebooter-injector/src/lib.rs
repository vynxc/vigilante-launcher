use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
#[cfg(target_arch = "x86_64")]
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

#[cfg(target_arch = "x86_64")]
use freebooter_core::cloud;
use freebooter_core::config;
use freebooter_core::hot_reload::apply_lua_file_change;
use freebooter_core::hubcapmanifest::{
    HubcapManifestProvider, ReqwestHubcapClient, HUBCAP_BASE_URL,
};
use freebooter_core::launch_fix::{
    find_eos_sdk_dll, game_id_app_id, plan_spawn_process_ids, rewrite_spacewar_compat_env,
    EOS_LAUNCH_ENV, SPACEWAR_APP_ID, STEAM_IDENTITY_KEYS,
};
#[cfg(target_arch = "x86_64")]
use freebooter_core::linux_resolve::ModuleRange;
use freebooter_core::linux_resolve::{self, ModuleMaps};
use freebooter_core::steam_adapter::{self, DepotEntry};
use freebooter_core::steam_persistence;
use freebooter_core::steamstub;
use freebooter_core::RuntimeIndex;

pub use freebooter_core::win64_patterns;

static INIT_STARTED: AtomicBool = AtomicBool::new(false);
static CORE_INIT_STARTED: AtomicBool = AtomicBool::new(false);
static INDEX: OnceLock<RuntimeIndex> = OnceLock::new();
static LUA_WATCH_STARTED: AtomicBool = AtomicBool::new(false);
static HUBCAP_PRECACHE_STARTED: AtomicBool = AtomicBool::new(false);
static STEAMSTUB_SWEEP_STARTED: AtomicBool = AtomicBool::new(false);
static STEAM_APP_HOOK_THREAD_STARTED: AtomicBool = AtomicBool::new(false);
static STEAM_APP_HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "x86_64")]
static CLOUD_HOOK_THREAD_STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "x86_64")]
static CLOUD_HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
#[cfg(target_arch = "x86_64")]
static CLOUD_ORIG_SLOT5: OnceLock<usize> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static CLOUD_ORIG_SLOT7: OnceLock<usize> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static CLOUD_ORIG_SLOT8: OnceLock<usize> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static CLOUD_PARSE_FN: OnceLock<usize> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static CLOUD_SERIALIZE_FN: OnceLock<usize> = OnceLock::new();
#[cfg(target_arch = "x86_64")]
static CLOUD_LOCAL: OnceLock<Arc<cloud::LocalCloud>> = OnceLock::new();
static EVENT_LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static APP_HOOKS: OnceLock<Mutex<Vec<InstalledDetour>>> = OnceLock::new();
static CHECK_APP_OWNERSHIP_TRAMP: OnceLock<usize> = OnceLock::new();
static GET_SUBSCRIBED_APPS_TRAMP: OnceLock<usize> = OnceLock::new();
static BUILD_DEPOT_DEPENDENCY_TRAMP: OnceLock<usize> = OnceLock::new();
static READ_DEPOT_KEY_TRAMP: OnceLock<usize> = OnceLock::new();
static LOAD_PACKAGE_TRAMP: OnceLock<usize> = OnceLock::new();
static GET_MANIFEST_REQUEST_CODE_TRAMP: OnceLock<usize> = OnceLock::new();
static SPAWN_PROCESS_TRAMP: OnceLock<usize> = OnceLock::new();
static SPAWNED_REAL_APP_ID: AtomicU32 = AtomicU32::new(0);
static DEPOT_VECTOR_GROW_ADDR: OnceLock<usize> = OnceLock::new();
static SEND_CALLBACK_TO_PIPE_TRAMP_A: OnceLock<usize> = OnceLock::new();
static SEND_CALLBACK_TO_PIPE_TRAMP_B: OnceLock<usize> = OnceLock::new();
static CUTL_MEMORY_GROW_INT_ADDR: OnceLock<usize> = OnceLock::new();
static ANONYMOUS_PKG_INFO: AtomicUsize = AtomicUsize::new(0);
static LAST_CALLBACK_PIPE: AtomicUsize = AtomicUsize::new(0);
static PENDING_LICENSE_RELOAD: AtomicBool = AtomicBool::new(false);
static SEND_CALLBACK_SEEN: AtomicBool = AtomicBool::new(false);
static IPC_THREAD_TID: AtomicUsize = AtomicUsize::new(0);
static IPC_TRAMP_ADDR: AtomicUsize = AtomicUsize::new(0);
static ANON_PKG_EXTENDER_STARTED: AtomicBool = AtomicBool::new(false);
static USER_APP_INFO_THIS: OnceLock<usize> = OnceLock::new();
/// `this` pointer captured from GetSubscribedApps (the `CUser` object that
/// embeds `CUserAppInfo`). Used to locate `CUserAppInfo` without a full scan.
static ENGINE_THIS: OnceLock<usize> = OnceLock::new();
/// Captured `CUser*` base pointer (from CheckAppOwnership/GetSubscribedApps).
/// Used to flag Steam's pending license-update walk.
static CUSER_PTR: AtomicUsize = AtomicUsize::new(0);
static EXECVE_NEXT: OnceLock<usize> = OnceLock::new();
static EXECVP_NEXT: OnceLock<usize> = OnceLock::new();
static EXECVPE_NEXT: OnceLock<usize> = OnceLock::new();
static POSIX_SPAWN_NEXT: OnceLock<usize> = OnceLock::new();
static POSIX_SPAWNP_NEXT: OnceLock<usize> = OnceLock::new();

type ExecveFn =
    unsafe extern "C" fn(*const c_char, *const *const c_char, *const *const c_char) -> c_int;
type ExecvpFn = unsafe extern "C" fn(*const c_char, *const *const c_char) -> c_int;
type ExecvpeFn =
    unsafe extern "C" fn(*const c_char, *const *const c_char, *const *const c_char) -> c_int;
type PosixSpawnFn = unsafe extern "C" fn(
    *mut libc::pid_t,
    *const c_char,
    *const libc::posix_spawn_file_actions_t,
    *const libc::posix_spawnattr_t,
    *const *mut c_char,
    *const *mut c_char,
) -> c_int;

type SpawnProcessFn = unsafe extern "C" fn(
    this: *mut c_void,
    binary_path: *const c_char,
    command_line: *mut c_char,
    working_dir: *const c_char,
    game_id: *mut u64,
    steam_app_data: *const c_char,
    un_app_id: u32,
    un_flags: u32,
    launch_source: u32,
    un_unknown: u32,
    out_error_code: *mut u32,
) -> c_int;

type CheckAppOwnershipFn =
    unsafe extern "C" fn(this: *mut c_void, app_id: u32, info: *mut CAppOwnershipInfo) -> u32;
type GetSubscribedAppsFn =
    unsafe extern "C" fn(this: *mut c_void, app_list: *mut u32, size: u32, a3: u8) -> u32;
type ReadDepotKeyFn =
    unsafe extern "C" fn(this: *mut c_void, depot_id: u32, out_buf: *mut c_void) -> bool;
type GetManifestRequestCodeFn = unsafe extern "C" fn(
    this: *mut c_void,
    app_id: u32,
    depot_id: u32,
    manifest_gid: u64,
    branch: *const c_char,
    out_request_code: *mut u64,
) -> u32;
type GetAppDataSectionFn = unsafe extern "C" fn(
    this: *mut c_void,
    app_id: u32,
    section: u32,
    out: *mut u8,
    out_size: u32,
    flag: u8,
) -> u32;
type LoadPackageFn =
    unsafe extern "C" fn(p_info: *mut c_void, sha1: *mut u8, cn: i32, kv_buf: *mut c_void) -> u8;
type CUtlMemoryGrowFn = unsafe extern "C" fn(mem: *mut c_void, num: i32);
type SendCallbackToPipeFn = unsafe extern "C" fn(
    this: *mut c_void,
    callback_id: u32,
    data: *mut u8,
    data_size: u32,
    flags: u32,
);
type BuildDepotDependencyFn = unsafe extern "C" fn(
    this: *mut c_void,
    app_id: u32,
    user_config: *mut c_void,
    depot_info: *mut CUtlVectorDepotEntry,
    shared_depot_info: *mut CUtlVectorDepotEntry,
    steam_app: *mut c_void,
    build_id: *mut u32,
    beta_fallback: *mut bool,
) -> bool;

#[repr(C)]
struct CUtlVectorDepotEntry {
    m_memory: *mut DepotEntry,
    m_alloc_count: i32,
    m_grow_size: i32,
    m_size: i32,
}

struct InstalledDetour {
    _detour: retour::RawDetour,
}

// SAFETY: the detour handle is only kept alive in a Mutex-protected registry and
// is not operated on concurrently after installation.
unsafe impl Send for InstalledDetour {}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CAppOwnershipInfo {
    sub_id: i32,
    release_state: i32,
    owner: u32,
    master_subscription_app_id: i32,
    trial_time: u32,
    field5_0x14: i32,
    region: [u8; 2],
    field7_0x1a: [u8; 2],
    purchase_time: u32,
    real_owner: u32,
    owns_license: bool,
    license_expired: bool,
    field12_0x26: bool,
    low_violence: bool,
    free_license: bool,
    region_restricted: bool,
    from_free_weekend: bool,
    license_locked: bool,
    license_pending: bool,
    retail_license: bool,
    auto_grant: bool,
    license_permanent: bool,
    field21_0x30: bool,
    field22_0x31: bool,
    site_license: bool,
    field24_0x33: bool,
    field25_0x34: bool,
    family_shared: bool,
    field27_0x36: bool,
    field28_0x37: bool,
}

#[used]
#[cfg_attr(target_os = "linux", link_section = ".init_array")]
static FREEBOOTER_PRELOAD_INIT: extern "C" fn() = preload_init;

extern "C" fn preload_init() {
    if INIT_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    // The launcher may export LD_PRELOAD before running steam.sh, so this
    // library can briefly land in bash/coreutils as well. Leave those
    // processes completely alone (and keep LD_PRELOAD in their environment
    // so the real Steam process still receives it).
    if proc_self_comm() != "steam" {
        // Proton/Wine game process: attach EOS hooks when the launch fix
        // marked this environment with an EOSSDK DLL.
        if std::env::var_os("SF_EPIC_FIX_APP_ID").is_some()
            && std::env::var_os("SF_EOS_HAS_DLL").is_some()
        {
            clear_process_ld_preload();
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            freebooter_eos::start();
        }
        return;
    }
    clear_process_ld_preload();
    initialize_core("init_array");
}

#[no_mangle]
pub extern "C" fn freebooter_probe() -> c_uint {
    initialize_core("freebooter_probe");
    1
}

#[no_mangle]
pub extern "C" fn la_version(version: c_uint) -> c_uint {
    initialize_core("la_version");
    version
}

#[no_mangle]
pub extern "C" fn la_preinit(_cookie: *mut c_void) {
    initialize_core("la_preinit");
}

fn is_steamrt_launcher() -> bool {
    let Ok(cmdline) = std::fs::read("/proc/self/cmdline") else {
        return false;
    };
    let args: Vec<&[u8]> = cmdline.split(|byte| *byte == 0).collect();
    let is_steamrt = args
        .first()
        .map(|arg| String::from_utf8_lossy(arg).ends_with("/steamrt64/steam"))
        .unwrap_or(false);
    let has_lifetime_fd = args
        .iter()
        .any(|arg| arg.starts_with(b"-steam-lifetime-fd="));
    is_steamrt && !has_lifetime_fd
}

fn state_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_STATE_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("XDG_STATE_HOME") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("steam-freebooter"));
        }
    }
    std::env::var_os("HOME").map(|home| {
        PathBuf::from(home)
            .join(".local/state")
            .join("steam-freebooter")
    })
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn crash_guard_should_skip() -> bool {
    let Some(dir) = state_dir() else {
        return false;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("crash-guard.json");
    let now = now_unix_ms();
    let mut last_start_ms = 0u64;
    let mut rapid_starts = 0u32;
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
            last_start_ms = value
                .get("last_start_ms")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            rapid_starts = value
                .get("rapid_starts")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u32;
        }
    }
    if last_start_ms != 0 && now.saturating_sub(last_start_ms) < 15_000 {
        rapid_starts = rapid_starts.saturating_add(1);
    } else {
        rapid_starts = 0;
    }
    let state = serde_json::json!({
        "last_start_ms": now,
        "rapid_starts": rapid_starts,
    });
    let _ = std::fs::write(&path, state.to_string());
    if rapid_starts >= 3 {
        write_event(&serde_json::json!({
            "event": "freebooter_crash_guard_active",
            "rapid_starts": rapid_starts,
        }));
        return true;
    }
    let reset_path = path.clone();
    let _ = std::thread::Builder::new()
        .name("freebooter-crash-guard-reset".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(20));
            if let Ok(text) = std::fs::read_to_string(&reset_path) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                    if value.get("last_start_ms").and_then(|v| v.as_u64()) == Some(now) {
                        let clean = serde_json::json!({
                            "last_start_ms": now,
                            "rapid_starts": 0,
                        });
                        let _ = std::fs::write(&reset_path, clean.to_string());
                    }
                }
            }
        });
    false
}

fn cleanup_stale_cef_files() {
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for path in [
            home.join(".steam/steam/.cef-enable-remote-debugging"),
            home.join(".local/share/Steam/.cef-enable-remote-debugging"),
        ] {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if text.trim().is_empty()
                    || text.contains("steam-freebooter")
                    || text.contains("freebooter")
                {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
    if let Ok(data_dir) = config::data_dir() {
        let _ = std::fs::remove_file(data_dir.join("cef-debug-port"));
    }
}

fn initialize_core(trigger: &str) {
    if CORE_INIT_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let comm = proc_self_comm();
    let is_launcher = comm == "steam" && is_steamrt_launcher();
    if !is_launcher && crash_guard_should_skip() {
        return;
    }
    cleanup_stale_cef_files();
    let index = INDEX.get_or_init(RuntimeIndex::new);
    let pid = std::process::id();
    let arch = if cfg!(target_pointer_width = "32") {
        "i686"
    } else if cfg!(target_pointer_width = "64") && cfg!(target_arch = "x86_64") {
        "x86_64"
    } else {
        "unsupported"
    };

    let mut lua_files = 0usize;
    let mut manifest_sizes = 0usize;
    let mut config_loaded = false;
    let mut config_error = None;
    let mut config_path = None;
    let mut loaded_config = None;

    match config::default_config_path().and_then(|path| {
        let cfg = config::load_or_create(&path)?;
        Ok((path, cfg))
    }) {
        Ok((path, cfg)) => {
            cfg.apply_to_index(index);
            config_loaded = true;
            config_path = Some(path);
            loaded_config = Some(cfg);
        }
        Err(err) => {
            config_error = Some(err.to_string());
        }
    }

    let lua_dir = std::env::var_os("FREEBOOTER_LUA_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_lua_dir().ok());
    let steam_dir = std::env::var_os("FREEBOOTER_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_steam_dir().ok());
    if !is_launcher {
        if let Some(lua_dir) = lua_dir {
            let (files, sizes) = scan_lua_dir(index, &lua_dir, steam_dir.as_deref());
            lua_files = files;
            manifest_sizes = sizes;
            spawn_lua_watcher(index, lua_dir.clone(), steam_dir.clone());
            if let Some(steam_dir) = steam_dir.as_ref() {
                persist_depot_keys_event(index, steam_dir, "startup");
                spawn_steamstub_sweep(index.managed_app_ids(), steam_dir.clone());
            }
            if let (Some(cfg), Some(steam_dir)) = (loaded_config, steam_dir) {
                spawn_hubcap_precache(index, cfg, lua_dir, steam_dir);
            }
        }

        if comm == "steam" {
            spawn_steam_app_hook_installer(index);
            spawn_steam_cloud_hook_installer();
        }
    }

    let event = serde_json::json!({
        "event": "freebooter_injector_loaded",
        "trigger": trigger,
        "pid": pid,
        "comm": comm,
        "arch": arch,
        "role": if is_launcher { "steamrt_launcher" } else { "steam_client" },
        "config_loaded": config_loaded,
        "config_path": config_path,
        "config_error": config_error,
        "lua_files": lua_files,
        "managed_app_ids": index.managed_app_ids(),
        "manifest_sizes": index.snapshot_manifest_sizes(),
        "manifest_size_count": manifest_sizes,
    });
    write_event(&event);
}

fn scan_lua_dir(index: &RuntimeIndex, lua_dir: &Path, steam_dir: Option<&Path>) -> (usize, usize) {
    let entries = match std::fs::read_dir(lua_dir) {
        Ok(entries) => entries,
        Err(err) => {
            write_event(&serde_json::json!({
                "event": "freebooter_lua_scan_error",
                "path": lua_dir,
                "error": err.to_string(),
            }));
            return (0, 0);
        }
    };

    let mut files = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_lua_file(&path) {
            continue;
        }
        match apply_lua_file_change(index, &path, steam_dir, &[]) {
            Ok(_) => {
                files += 1;
            }
            Err(err) => {
                write_event(&serde_json::json!({
                    "event": "freebooter_lua_parse_error",
                    "path": path,
                    "error": err.to_string(),
                }));
            }
        }
    }
    (files, index.snapshot_manifest_sizes().len())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LuaFingerprint {
    modified: Option<SystemTime>,
    len: u64,
}

fn spawn_lua_watcher(index: &'static RuntimeIndex, lua_dir: PathBuf, steam_dir: Option<PathBuf>) {
    if std::env::var("FREEBOOTER_WATCH_LUA").as_deref() == Ok("0") {
        return;
    }
    if LUA_WATCH_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }

    std::thread::Builder::new()
        .name("freebooter-lua-watch".to_string())
        .spawn(move || run_lua_watcher(index, lua_dir, steam_dir))
        .ok();
}

fn run_lua_watcher(index: &'static RuntimeIndex, lua_dir: PathBuf, steam_dir: Option<PathBuf>) {
    let mut seen = snapshot_lua_files(&lua_dir);
    let mut previous_ids = index.managed_app_ids();
    let mut deferred_zero: HashSet<PathBuf> = HashSet::new();
    loop {
        std::thread::sleep(Duration::from_millis(750));
        let current = snapshot_lua_files(&lua_dir);
        let mut retry_paths: Vec<PathBuf> = Vec::new();
        for path in changed_lua_paths(&seen, &current) {
            // External editors often truncate then write. Defer a zero-byte
            // observation once so an intermediate empty file never wipes the
            // source's runtime entries; a file intentionally left empty is
            // applied on the following poll.
            if path.exists()
                && std::fs::metadata(&path)
                    .map(|m| m.len() == 0)
                    .unwrap_or(false)
                && !deferred_zero.contains(&path)
            {
                deferred_zero.insert(path.clone());
                retry_paths.push(path);
                continue;
            }
            let mut applied =
                apply_lua_file_change(index, &path, steam_dir.as_deref(), &previous_ids);
            if applied.is_err() && path.exists() {
                // A writer may still be flushing a non-atomic replacement; give
                // it one short grace period before reporting a parse error.
                std::thread::sleep(Duration::from_millis(150));
                applied = apply_lua_file_change(index, &path, steam_dir.as_deref(), &previous_ids);
            }
            match applied {
                Ok(outcome) => {
                    deferred_zero.remove(&path);
                    previous_ids = outcome.diff.after.clone();
                    if let Some(steam_dir) = steam_dir.as_deref() {
                        persist_depot_keys_event(index, steam_dir, "hot_reload");
                        scan_steamstub_apps("hot_reload", &outcome.diff.new_ids, steam_dir);
                    }
                    write_event(&serde_json::json!({
                        "event": "freebooter_lua_hot_reload",
                        "path": path,
                        "notify_license_change": outcome.notify_license_change,
                        "refresh_manifest_metadata": outcome.refresh_manifest_metadata,
                        "new_ids": outcome.diff.new_ids,
                        "removed_ids": outcome.diff.removed_ids,
                        "managed_app_ids": outcome.diff.after,
                        "manifest_sizes": index.snapshot_manifest_sizes(),
                    }));
                    let mut refresh_ids: Vec<u32> = Vec::new();
                    refresh_ids.extend(outcome.diff.new_ids.iter().copied());
                    refresh_ids.extend(outcome.diff.removed_ids.iter().copied());
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        if let Ok(id) = stem.parse::<u32>() {
                            if id > 0 && !refresh_ids.contains(&id) {
                                refresh_ids.push(id);
                            }
                        }
                    }
                    extend_anonymous_pkg_from_hot_reload();
                    if outcome.notify_license_change || !outcome.diff.new_ids.is_empty() {
                        request_steam_license_update_walk();
                    }
                    if !refresh_ids.is_empty() {
                        let _ = request_app_info_update(&refresh_ids);
                    }
                    PENDING_LICENSE_RELOAD.store(true, Ordering::Release);
                    write_event(&serde_json::json!({
                        "event": "freebooter_license_refresh_queued",
                        "refresh_ids": refresh_ids,
                    }));
                }
                Err(err) => {
                    retry_paths.push(path.clone());
                    write_event(&serde_json::json!({
                        "event": "freebooter_lua_hot_reload_error",
                        "path": path,
                        "error": err.to_string(),
                    }));
                }
            }
        }
        seen = current;
        // Do not commit fingerprints for files that failed to parse; retry on
        // the next poll even if the file's mtime/size no longer changes.
        for path in retry_paths {
            seen.remove(&path);
        }
    }
}

fn snapshot_lua_files(lua_dir: &Path) -> HashMap<PathBuf, LuaFingerprint> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(lua_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_lua_file(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        out.insert(
            path,
            LuaFingerprint {
                modified: meta.modified().ok(),
                len: meta.len(),
            },
        );
    }
    out
}

fn changed_lua_paths(
    previous: &HashMap<PathBuf, LuaFingerprint>,
    current: &HashMap<PathBuf, LuaFingerprint>,
) -> Vec<PathBuf> {
    let mut paths = HashSet::new();
    for (path, fingerprint) in current {
        if previous.get(path) != Some(fingerprint) {
            paths.insert(path.clone());
        }
    }
    for path in previous.keys() {
        if !current.contains_key(path) {
            paths.insert(path.clone());
        }
    }
    let mut paths: Vec<_> = paths.into_iter().collect();
    paths.sort();
    paths
}

fn is_lua_file(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("lua"))
}

fn spawn_steam_app_hook_installer(index: &'static RuntimeIndex) {
    if STEAM_APP_HOOK_THREAD_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::Builder::new()
        .name("freebooter-app-hooks".to_string())
        .spawn(move || {
            for attempt in 0..600 {
                if install_steam_app_hooks(index, attempt) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            write_event(&serde_json::json!({
                "event": "freebooter_app_hooks_error",
                "error": "steamclient.so hook install timed out",
            }));
        })
        .ok();
}

fn install_steam_app_hooks(index: &'static RuntimeIndex, attempt: usize) -> bool {
    if STEAM_APP_HOOKS_INSTALLED.load(Ordering::Relaxed) {
        return true;
    }

    let Some(maps) = ModuleMaps::from_proc_maps("steamclient.so") else {
        if attempt == 0 {
            write_event(&serde_json::json!({
                "event": "freebooter_app_hooks_waiting",
                "reason": "steamclient.so not mapped",
            }));
        }
        return false;
    };

    let resolution = linux_resolve::resolve_app_hooks(&maps);
    let check_addr = resolution.check_app_ownership.addr;
    let subscribed_addr = resolution.get_subscribed_apps.addr;
    let spawn_process_addr = resolution.spawn_process.addr;
    write_event(&serde_json::json!({
        "event": "freebooter_app_hooks_resolved",
        "attempt": attempt,
        "module_path": maps.path,
        "module_base": format!("{:#x}", resolution.module_base),
        "module_size": resolution.module_end.saturating_sub(resolution.module_base),
        "check_app_ownership": check_addr.map(|addr| format!("{addr:#x}")),
        "get_subscribed_apps": subscribed_addr.map(|addr| format!("{addr:#x}")),
        "spawn_process": spawn_process_addr.map(|addr| format!("{addr:#x}")),
        "strategies": {
            "check_app_ownership": resolution.check_app_ownership.strategy.clone(),
            "get_subscribed_apps": resolution.get_subscribed_apps.strategy.clone(),
            "spawn_process": resolution.spawn_process.strategy.clone(),
            "build_depot_dependency": resolution.build_depot_dependency.strategy.clone(),
            "read_depot_key": resolution.read_depot_key.strategy.clone(),
            "load_package": resolution.load_package.strategy.clone(),
            "get_manifest_request_code": resolution.get_manifest_request_code.strategy.clone(),
            "send_callback_to_pipe": resolution.send_callback_strategy.clone(),
        },
        "managed_app_ids": index.managed_app_ids(),
    }));
    let (Some(check_addr), Some(subscribed_addr)) = (check_addr, subscribed_addr) else {
        return false;
    };

    let mut installed = 0usize;
    if install_detour(
        "CheckAppOwnership",
        check_addr,
        hk_check_app_ownership as *const () as usize,
        &CHECK_APP_OWNERSHIP_TRAMP,
    ) {
        installed += 1;
    }
    if install_detour(
        "GetSubscribedApps",
        subscribed_addr,
        hk_get_subscribed_apps as *const () as usize,
        &GET_SUBSCRIBED_APPS_TRAMP,
    ) {
        installed += 1;
    }
    let spawn_process_installed = if let Some(spawn_addr) = spawn_process_addr {
        install_detour(
            "SpawnProcess",
            spawn_addr,
            hk_spawn_process as *const () as usize,
            &SPAWN_PROCESS_TRAMP,
        )
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "SpawnProcess",
            "error": "signature not resolved",
        }));
        false
    };
    if let Some(build_depot_addr) = resolution.build_depot_dependency.addr {
        if let Some(grow_addr) = find_depot_vector_grow(build_depot_addr) {
            let _ = DEPOT_VECTOR_GROW_ADDR.set(grow_addr);
        }
        let _ = install_detour(
            "BuildDepotDependency",
            build_depot_addr,
            hk_build_depot_dependency as *const () as usize,
            &BUILD_DEPOT_DEPENDENCY_TRAMP,
        );
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "BuildDepotDependency",
            "error": "signature not resolved",
        }));
    }
    if let Some(read_depot_addr) = resolution.read_depot_key.addr {
        let _ = install_detour(
            "ReadDepotKeyFromRegistry",
            read_depot_addr,
            hk_read_depot_key as *const () as usize,
            &READ_DEPOT_KEY_TRAMP,
        );
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "ReadDepotKeyFromRegistry",
            "error": "signature not resolved",
        }));
    }
    if let Some(load_pkg_addr) = resolution.load_package.addr {
        if let Some(grow_addr) = find_grow_from_load_package(load_pkg_addr) {
            let _ = CUTL_MEMORY_GROW_INT_ADDR.set(grow_addr);
        }
        let _ = install_detour(
            "LoadPackage",
            load_pkg_addr,
            hk_load_package as *const () as usize,
            &LOAD_PACKAGE_TRAMP,
        );
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "LoadPackage",
            "error": "signature not resolved",
        }));
    }
    if let Some(req_code_addr) = resolution.get_manifest_request_code.addr {
        let _ = install_detour(
            "GetManifestRequestCode",
            req_code_addr,
            hk_get_manifest_request_code as *const () as usize,
            &GET_MANIFEST_REQUEST_CODE_TRAMP,
        );
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "GetManifestRequestCode",
            "error": "signature not resolved",
        }));
    }
    let callback_hooks = resolution.send_callback_pipe_addrs;
    if let Some(addr) = callback_hooks.first().copied() {
        let _ = install_detour(
            "SendCallbackToPipeA",
            addr,
            hk_send_callback_to_pipe_a as *const () as usize,
            &SEND_CALLBACK_TO_PIPE_TRAMP_A,
        );
    } else {
        write_event(&serde_json::json!({
            "event": "freebooter_app_hook_error",
            "hook": "SendCallbackToPipe",
            "error": "signature not resolved",
        }));
    }
    if let Some(addr) = callback_hooks.get(1).copied() {
        let _ = install_detour(
            "SendCallbackToPipeB",
            addr,
            hk_send_callback_to_pipe_b as *const () as usize,
            &SEND_CALLBACK_TO_PIPE_TRAMP_B,
        );
    }

    write_event(&serde_json::json!({
        "event": "freebooter_app_hooks_installed",
        "installed": installed,
        "callback_hooks": callback_hooks.len(),
        "spawn_process_hooked": spawn_process_installed,
    }));
    if installed == 2 {
        STEAM_APP_HOOKS_INSTALLED.store(true, Ordering::Relaxed);
        write_linux_resolver_diagnostics();
        spawn_anonymous_pkg_extender();
        true
    } else {
        false
    }
}

fn write_linux_resolver_diagnostics() {
    let Some(maps) = ModuleMaps::from_proc_maps("steamclient.so") else {
        return;
    };
    let user_app = linux_resolve::resolve_user_app_info(&maps);
    let package_cache = linux_resolve::resolve_package_info_cache(&maps);
    let license_flag = linux_resolve::resolve_license_flag(&maps);
    if let Some(resolved) = user_app.as_ref() {
        let _ = USER_APP_INFO_RESOLUTION.set(resolved.clone());
    }
    write_event(&serde_json::json!({
        "event": "freebooter_linux_resolver",
        "module_path": maps.path,
        "module_base": format!("{:#x}", maps.base),
        "module_size": maps.end.saturating_sub(maps.base),
        "user_app_info_vtable": user_app.as_ref().map(|r| format!("{:#x}", r.vtable)),
        "user_app_info_vtable_offset": user_app.as_ref().map(|r| format!("{:#x}", r.vtable.wrapping_sub(maps.base))),
        "user_app_info_slots": user_app.as_ref().map(|r| serde_json::json!({
            "get_app_data_section": r.get_app_data_section_slot,
            "request_app_info_update": r.request_app_info_update_slot,
            "strategy": r.slots_strategy,
        })),
        "package_info_cache_vtable": package_cache.as_ref().map(|r| format!("{:#x}", r.vtable)),
        "package_info_cache_vtable_offset": package_cache.as_ref().map(|r| format!("{:#x}", r.vtable.wrapping_sub(maps.base))),
        "package_info_cache_object": package_cache.as_ref().and_then(|r| r.object).map(|o| format!("{o:#x}")),
        "license_flag_wrapper": license_flag.as_ref().map(|r| format!("{:#x}", r.wrapper)),
        "license_flag_wrapper_offset": license_flag.as_ref().map(|r| format!("{:#x}", r.wrapper.wrapping_sub(maps.base))),
        "license_flag_offset": license_flag.as_ref().map(|r| format!("{:#x}", r.flag_offset)),
        "license_flag_strategy": license_flag.as_ref().map(|r| r.strategy.clone()),
    }));
}

fn install_detour(
    label: &str,
    target: usize,
    replacement: usize,
    trampoline: &OnceLock<usize>,
) -> bool {
    // SAFETY: target and replacement are process-local executable function
    // addresses. ABI compatibility is provided by the hook signatures above.
    match unsafe { retour::RawDetour::new(target as *const (), replacement as *const ()) } {
        Ok(detour) => {
            let tramp = detour.trampoline() as *const () as usize;
            if let Err(err) = unsafe { detour.enable() } {
                write_event(&serde_json::json!({
                    "event": "freebooter_app_hook_error",
                    "hook": label,
                    "target": format!("{target:#x}"),
                    "error": err.to_string(),
                }));
                return false;
            }
            let _ = trampoline.set(tramp);
            #[cfg(target_arch = "x86")]
            let pic_fixup = unsafe { patch_i386_pic_trampoline(target, tramp, label) };
            #[cfg(not(target_arch = "x86"))]
            let pic_fixup: Option<usize> = None;
            APP_HOOKS
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .map(|mut hooks| hooks.push(InstalledDetour { _detour: detour }))
                .ok();
            write_event(&serde_json::json!({
                "event": "freebooter_app_hook_installed",
                "hook": label,
                "target": format!("{target:#x}"),
                "trampoline": format!("{tramp:#x}"),
                "pic_fixup": pic_fixup,
            }));
            true
        }
        Err(err) => {
            write_event(&serde_json::json!({
                "event": "freebooter_app_hook_error",
                "hook": label,
                "target": format!("{target:#x}"),
                "error": err.to_string(),
            }));
            false
        }
    }
}

#[cfg(target_arch = "x86")]
const MOV_EAX_IMM32: u8 = 0xb8;
#[cfg(target_arch = "x86")]
const MOV_ECX_IMM32: u8 = 0xb9;
#[cfg(target_arch = "x86")]
const MOV_EDX_IMM32: u8 = 0xba;
#[cfg(target_arch = "x86")]
const MOV_EBX_IMM32: u8 = 0xbb;
#[cfg(target_arch = "x86")]
const MOV_ESI_IMM32: u8 = 0xbe;
#[cfg(target_arch = "x86")]
const MOV_EDI_IMM32: u8 = 0xbf;

#[cfg(target_arch = "x86")]
unsafe fn patch_i386_pic_trampoline(
    original_addr: usize,
    trampoline_addr: usize,
    label: &str,
) -> Option<usize> {
    if original_addr == 0 || trampoline_addr == 0 {
        return None;
    }

    let mut logical_orig = [0u8; 32];
    // SAFETY: the trampoline comes from retour and contains the lifted prologue.
    let tramp_head = unsafe { ptr::read_unaligned(trampoline_addr as *const [u8; 32]) };
    // SAFETY: the target function is live executable memory and bytes after the
    // detour jmp are still readable in steamclient.so.
    let orig_after_jmp = unsafe { ptr::read_unaligned((original_addr + 5) as *const [u8; 16]) };
    logical_orig[..5].copy_from_slice(&tramp_head[..5]);
    logical_orig[5..21].copy_from_slice(&orig_after_jmp);

    let (call_offset, mov_opcode) = locate_i386_pic_call(&logical_orig)?;
    if tramp_head.get(call_offset).copied() != Some(0xe8) {
        return None;
    }

    let original_after_call = original_addr + call_offset + 5;
    let immediate = (original_after_call as u32).to_le_bytes();
    let patch_addr = trampoline_addr + call_offset;
    unsafe {
        with_writable_code(patch_addr, 5, || {
            let patch = patch_addr as *mut u8;
            *patch = mov_opcode;
            ptr::copy_nonoverlapping(immediate.as_ptr(), patch.add(1), immediate.len());
        })?;
    }

    write_event(&serde_json::json!({
        "event": "freebooter_app_hook_pic_fixup",
        "hook": label,
        "target": format!("{original_addr:#x}"),
        "trampoline": format!("{trampoline_addr:#x}"),
        "offset": call_offset,
        "original_after_call": format!("{original_after_call:#x}"),
    }));
    Some(call_offset)
}

#[cfg(target_arch = "x86")]
fn locate_i386_pic_call(bytes: &[u8]) -> Option<(usize, u8)> {
    let scan_end = bytes.len().saturating_sub(11);
    for call_offset in 0..scan_end {
        if bytes[call_offset] != 0xe8 {
            continue;
        }
        let add_offset = call_offset + 5;
        match bytes.get(add_offset).copied() {
            Some(0x05) if bytes.get(add_offset + 4).is_some() => {
                return Some((call_offset, MOV_EAX_IMM32));
            }
            Some(0x81) if bytes.get(add_offset + 5).is_some() => {
                if let Some(opcode) = mov_opcode_for_pic_add(bytes[add_offset + 1]) {
                    return Some((call_offset, opcode));
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(target_arch = "x86")]
fn mov_opcode_for_pic_add(modrm: u8) -> Option<u8> {
    match modrm {
        0xc0 => Some(MOV_EAX_IMM32),
        0xc1 => Some(MOV_ECX_IMM32),
        0xc2 => Some(MOV_EDX_IMM32),
        0xc3 => Some(MOV_EBX_IMM32),
        0xc6 => Some(MOV_ESI_IMM32),
        0xc7 => Some(MOV_EDI_IMM32),
        _ => None,
    }
}

#[cfg(target_arch = "x86")]
unsafe fn with_writable_code<R>(addr: usize, len: usize, f: impl FnOnce() -> R) -> Option<R> {
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return None;
    }
    let page_size = page_size as usize;
    let page_start = addr & !(page_size - 1);
    let page_end = addr.checked_add(len)?.checked_add(page_size - 1)? & !(page_size - 1);
    let page_len = page_end.checked_sub(page_start)?.max(page_size);

    let prot = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
    if unsafe { libc::mprotect(page_start as *mut c_void, page_len, prot) } != 0 {
        return None;
    }
    // retour reuses its trampoline allocation page while installing adjacent
    // hooks. Restoring the page to RX after the first fixup can crash the next
    // trampoline write, so keep the allocator page RWX for the process lifetime.
    Some(f())
}

unsafe extern "C" fn hk_get_subscribed_apps(
    this: *mut c_void,
    app_list: *mut u32,
    size: u32,
    a3: u8,
) -> u32 {
    let Some(addr) = GET_SUBSCRIBED_APPS_TRAMP.get().copied() else {
        return 0;
    };
    let tramp: GetSubscribedAppsFn = std::mem::transmute(addr);
    let original_count = tramp(this, app_list, size, a3) as usize;
    if !this.is_null() {
        let _ = ENGINE_THIS.set(this as usize);
        let _ = CUSER_PTR.compare_exchange(0, this as usize, Ordering::AcqRel, Ordering::Acquire);
    }
    let Some(index) = INDEX.get() else {
        return original_count as u32;
    };
    let extras = index.managed_app_ids();
    let mut count = original_count;

    if !app_list.is_null() && size > 0 {
        let buf = slice::from_raw_parts_mut(app_list, size as usize);
        for app_id in &extras {
            if buf[..count.min(buf.len())].contains(app_id) {
                continue;
            }
            if count >= buf.len() {
                break;
            }
            buf[count] = *app_id;
            count += 1;
        }
    } else {
        count = count.saturating_add(extras.len());
    }

    if extras.contains(&2592160) {
        write_event(&serde_json::json!({
            "event": "freebooter_get_subscribed_apps",
            "original_count": original_count,
            "returned_count": count,
            "buffer_size": size,
            "dispatch_managed": true,
            "engine_this": format!("{:#x}", this as usize),
            "engine_this_cached": ENGINE_THIS.get().copied(),
            "tid": current_tid(),
        }));
    }
    try_flush_pending_license_reload_from_other_hook();
    count as u32
}

// ---------------------------------------------------------------------------
// Local Steam Cloud RPC interception
// ---------------------------------------------------------------------------

#[cfg(target_arch = "x86_64")]
const CLOUD_RTTI_SIG: &str = "33 30 43 43 6C 69 65 6E 74 55 6E 69 66 69 65 64 53 65 72 76 69 63 65 54 72 61 6E 73 70 6F 72 74 00";

#[cfg(target_arch = "x86_64")]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CloudRoute {
    Local,
    LocalNoop,
    PassThrough,
}

#[cfg(target_arch = "x86_64")]
fn cloud_method_route(method: &str) -> CloudRoute {
    match method {
        "Cloud.GetAppFileChangelist#1"
        | "Cloud.ClientGetAppQuotaUsage#1"
        | "Cloud.BeginAppUploadBatch#1"
        | "Cloud.ClientBeginFileUpload#1"
        | "Cloud.ClientCommitFileUpload#1"
        | "Cloud.CompleteAppUploadBatchBlocking#1"
        | "Cloud.ClientDeleteFile#1"
        | "Cloud.ClientFileDownload#1" => CloudRoute::Local,
        "Cloud.SignalAppExitSyncDone#1"
        | "Cloud.ClientLogUploadCheck#1"
        | "Cloud.ClientLogUploadComplete#1"
        | "Cloud.CDNReport#1"
        | "Cloud.ExternalStorageTransferReport#1"
        | "Cloud.CompleteAppUploadBatch#1"
        | "Cloud.ClientConflictResolution#1"
        | "Cloud.AppCloudStateChange#1"
        | "Cloud.ClientLogUploadRequest#1"
        | "ClientMetrics.ClientCloudAppSyncStats#1" => CloudRoute::LocalNoop,
        _ => CloudRoute::PassThrough,
    }
}

#[cfg(target_arch = "x86_64")]
type CloudYieldFn =
    unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut i32) -> i32;
#[cfg(target_arch = "x86_64")]
type CloudNotifyFn = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut i32) -> i32;
#[cfg(target_arch = "x86_64")]
type CloudSyncFn = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *mut c_void,
    u32,
    *mut c_void,
    *mut i32,
) -> i32;

#[cfg(target_arch = "x86_64")]
unsafe fn cloud_mark_success(flags: *mut i32) {
    if !flags.is_null() {
        *flags.add(2) = 1;
        *flags.add(3) = 1;
    }
}

#[cfg(target_arch = "x86_64")]
unsafe fn cloud_serialize_message(msg: *mut c_void) -> Option<Vec<u8>> {
    if msg.is_null() {
        return None;
    }
    let vtable = *(msg as *const *const usize);
    if vtable.is_null() {
        return None;
    }
    let size_fn_addr = *vtable.add(9);
    if size_fn_addr == 0 {
        return None;
    }
    let size_fn: unsafe extern "C" fn(*mut c_void) -> usize = std::mem::transmute(size_fn_addr);
    let size = size_fn(msg);
    if size == 0 {
        return Some(Vec::new());
    }
    let ser_addr = CLOUD_SERIALIZE_FN.get().copied()?;
    let ser_fn: unsafe extern "C" fn(*mut c_void, *mut u8) -> *mut u8 =
        std::mem::transmute(ser_addr);
    let mut buf = vec![0u8; size];
    let end = ser_fn(msg, buf.as_mut_ptr());
    if end.is_null() || end as usize != buf.as_ptr() as usize + size {
        return None;
    }
    Some(buf)
}

#[cfg(target_arch = "x86_64")]
unsafe fn cloud_parse_message(msg: *mut c_void, bytes: &[u8]) -> bool {
    if msg.is_null() {
        return false;
    }
    let Some(addr) = CLOUD_PARSE_FN.get().copied() else {
        return false;
    };
    let parse_fn: unsafe extern "C" fn(*mut c_void, *const u8, i32) -> bool =
        std::mem::transmute(addr);
    parse_fn(msg, bytes.as_ptr(), bytes.len() as i32)
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" fn hk_cloud_yield_send(
    this: *mut c_void,
    method_name: *const c_char,
    request: *mut c_void,
    response: *mut c_void,
    flags: *mut i32,
) -> i32 {
    if !method_name.is_null() {
        let method = CStr::from_ptr(method_name).to_string_lossy();
        match cloud_method_route(&method) {
            CloudRoute::Local if !request.is_null() => {
                if let Some(store) = CLOUD_LOCAL.get() {
                    if let Some(req_bytes) = cloud_serialize_message(request) {
                        if let Some(resp_bytes) = store.handle_rpc(&method, &req_bytes) {
                            if cloud_parse_message(response, &resp_bytes) {
                                cloud_mark_success(flags);
                                write_event(&serde_json::json!({
                                    "event": "freebooter_cloud_rpc",
                                    "method": method,
                                    "req_len": req_bytes.len(),
                                    "resp_len": resp_bytes.len(),
                                }));
                                return 1;
                            }
                        }
                    }
                }
                write_event(&serde_json::json!({
                    "event": "freebooter_cloud_rpc_error",
                    "method": method,
                    "reason": "serialize/parse failed",
                }));
            }
            CloudRoute::LocalNoop => {
                cloud_mark_success(flags);
                return 1;
            }
            CloudRoute::Local | CloudRoute::PassThrough => {}
        }
    }
    if let Some(&orig) = CLOUD_ORIG_SLOT5.get() {
        let orig_fn: CloudYieldFn = std::mem::transmute(orig);
        return orig_fn(this, method_name, request, response, flags);
    }
    0
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" fn hk_cloud_notification(
    this: *mut c_void,
    method_name: *const c_char,
    body: *mut c_void,
    flags: *mut i32,
) -> i32 {
    if !method_name.is_null() {
        let method = CStr::from_ptr(method_name).to_string_lossy();
        if cloud_method_route(&method) == CloudRoute::LocalNoop {
            return 1;
        }
    }
    if let Some(&orig) = CLOUD_ORIG_SLOT7.get() {
        let orig_fn: CloudNotifyFn = std::mem::transmute(orig);
        return orig_fn(this, method_name, body, flags);
    }
    0
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" fn hk_cloud_sync_send(
    this: *mut c_void,
    method_name: *const c_char,
    buf: *mut c_void,
    buf_len: u32,
    response: *mut c_void,
    flags: *mut i32,
) -> i32 {
    if !method_name.is_null() {
        let method = CStr::from_ptr(method_name).to_string_lossy();
        match cloud_method_route(&method) {
            CloudRoute::Local if !buf.is_null() => {
                if let Some(store) = CLOUD_LOCAL.get() {
                    let req_bytes = slice::from_raw_parts(buf as *const u8, buf_len as usize);
                    if let Some(resp_bytes) = store.handle_rpc(&method, req_bytes) {
                        if cloud_parse_message(response, &resp_bytes) {
                            cloud_mark_success(flags);
                            write_event(&serde_json::json!({
                                "event": "freebooter_cloud_rpc",
                                "method": method,
                                "sync": true,
                                "req_len": req_bytes.len(),
                                "resp_len": resp_bytes.len(),
                            }));
                            return 1;
                        }
                    }
                }
                write_event(&serde_json::json!({
                    "event": "freebooter_cloud_rpc_error",
                    "method": method,
                    "reason": "request/response failed",
                }));
            }
            CloudRoute::LocalNoop => {
                cloud_mark_success(flags);
                return 1;
            }
            CloudRoute::Local | CloudRoute::PassThrough => {}
        }
    }
    if let Some(&orig) = CLOUD_ORIG_SLOT8.get() {
        let orig_fn: CloudSyncFn = std::mem::transmute(orig);
        return orig_fn(this, method_name, buf, buf_len, response, flags);
    }
    0
}

#[cfg(target_arch = "x86_64")]
unsafe fn cloud_with_writable<R>(addr: usize, len: usize, f: impl FnOnce() -> R) -> Option<R> {
    let page_size = libc::sysconf(libc::_SC_PAGESIZE);
    if page_size <= 0 {
        return None;
    }
    let page_size = page_size as usize;
    let page_start = addr & !(page_size - 1);
    let page_end = addr.checked_add(len)?.checked_add(page_size - 1)? & !(page_size - 1);
    let page_len = page_end.checked_sub(page_start)?.max(page_size);
    let prot = libc::PROT_READ | libc::PROT_WRITE;
    if libc::mprotect(page_start as *mut c_void, page_len, prot) != 0 {
        return None;
    }
    Some(f())
}

#[cfg(target_arch = "x86_64")]
fn cloud_module_bytes(ranges: &[ModuleRange], addr: usize, len: usize) -> Option<&[u8]> {
    let end = addr.checked_add(len)?;
    for range in ranges {
        if addr >= range.start && end <= range.end {
            return Some(unsafe { slice::from_raw_parts(addr as *const u8, len) });
        }
    }
    None
}

#[cfg(target_arch = "x86_64")]
fn cloud_read_u64(ranges: &[ModuleRange], addr: usize) -> Option<u64> {
    let bytes = cloud_module_bytes(ranges, addr, 8)?;
    Some(u64::from_ne_bytes(bytes.try_into().ok()?))
}

#[cfg(target_arch = "x86_64")]
fn cloud_find_u64(ranges: &[ModuleRange], target: usize, require_prev_zero: bool) -> Option<usize> {
    for range in ranges {
        let len = range.end.saturating_sub(range.start);
        if len < 8 {
            continue;
        }
        let bytes = unsafe { slice::from_raw_parts(range.start as *const u8, len) };
        let mut off = 0usize;
        while off + 8 <= len {
            let val = u64::from_ne_bytes(bytes[off..off + 8].try_into().ok()?) as usize;
            if val == target {
                if !require_prev_zero {
                    return Some(range.start + off);
                }
                if off >= 8 {
                    let prev = u64::from_ne_bytes(bytes[off - 8..off].try_into().ok()?) as usize;
                    if prev == 0 {
                        return Some(range.start + off);
                    }
                }
            }
            off += 8;
        }
    }
    None
}

#[cfg(target_arch = "x86_64")]
fn cloud_discover_codec(ranges: &[ModuleRange], slot5: usize) -> Option<(usize, usize)> {
    let code = cloud_module_bytes(ranges, slot5, 0x700)?;
    let parse_pat = parse_signature("48 8B 7C 24 30 48 89 C6 44 89 E2 E8")?;
    let idx = scan_bytes(code, &parse_pat)?;
    let call_addr = slot5.checked_add(idx + parse_pat.len() - 1)?;
    let rel_bytes = cloud_module_bytes(ranges, call_addr + 1, 4)?;
    let rel = i32::from_le_bytes(rel_bytes.try_into().ok()?) as i64;
    let parse_fn = (call_addr as i64 + 5 + rel) as usize;
    cloud_module_bytes(ranges, parse_fn, 8)?;

    let ser_pat = parse_signature("48 8B 74 24 10 48 89 DF E8")?;
    let idx = scan_bytes(code, &ser_pat)?;
    let call_addr = slot5.checked_add(idx + ser_pat.len() - 1)?;
    let rel_bytes = cloud_module_bytes(ranges, call_addr + 1, 4)?;
    let rel = i32::from_le_bytes(rel_bytes.try_into().ok()?) as i64;
    let serialize_wrapper = (call_addr as i64 + 5 + rel) as usize;
    let wrapper_code = cloud_module_bytes(ranges, serialize_wrapper, 0x180)?;
    let wrap_pat = parse_signature(
        "48 89 EF 48 89 43 50 44 89 20 48 8B 73 50 48 8D 46 04 48 85 F6 48 0F 45 F0 E8",
    )?;
    let idx = scan_bytes(wrapper_code, &wrap_pat)?;
    let call_addr = serialize_wrapper.checked_add(idx + wrap_pat.len() - 1)?;
    let rel_bytes = cloud_module_bytes(ranges, call_addr + 1, 4)?;
    let rel = i32::from_le_bytes(rel_bytes.try_into().ok()?) as i64;
    let serialize_fn = (call_addr as i64 + 5 + rel) as usize;
    cloud_module_bytes(ranges, serialize_fn, 8)?;
    Some((parse_fn, serialize_fn))
}

#[cfg(target_arch = "x86_64")]
fn try_install_cloud_hooks(ranges: &[ModuleRange], attempt: usize) -> bool {
    if CLOUD_HOOKS_INSTALLED.load(Ordering::Acquire) {
        return true;
    }
    let Some(rtti) = scan_entry_signature(ranges, CLOUD_RTTI_SIG) else {
        if attempt == 0 {
            write_event(&serde_json::json!({
                "event": "freebooter_cloud_hook_waiting",
                "reason": "CClientUnifiedServiceTransport RTTI not found",
            }));
        }
        return false;
    };
    let Some(name_ptr_addr) = cloud_find_u64(ranges, rtti, false) else {
        return false;
    };
    let Some(typeinfo) = name_ptr_addr.checked_sub(8) else {
        return false;
    };
    if cloud_read_u64(ranges, typeinfo + 8) != Some(rtti as u64) {
        return false;
    }
    let Some(typeinfo_ptr_addr) = cloud_find_u64(ranges, typeinfo, true) else {
        return false;
    };
    let vtable = typeinfo_ptr_addr + 8;
    let Some(orig5) = cloud_read_u64(ranges, vtable + 5 * 8).map(|v| v as usize) else {
        return false;
    };
    let Some(orig7) = cloud_read_u64(ranges, vtable + 7 * 8).map(|v| v as usize) else {
        return false;
    };
    let Some(orig8) = cloud_read_u64(ranges, vtable + 8 * 8).map(|v| v as usize) else {
        return false;
    };
    if cloud_module_bytes(ranges, orig5, 4).is_none()
        || cloud_module_bytes(ranges, orig7, 4).is_none()
        || cloud_module_bytes(ranges, orig8, 4).is_none()
    {
        return false;
    }
    let Some((parse_fn, serialize_fn)) = cloud_discover_codec(ranges, orig5) else {
        if attempt % 4 == 0 {
            write_event(&serde_json::json!({
                "event": "freebooter_cloud_hook_waiting",
                "reason": "protobuf codec callsites not found",
            }));
        }
        return false;
    };
    let local = if let Some(local) = CLOUD_LOCAL.get() {
        local.clone()
    } else {
        let Some(steam_dir) = std::env::var_os("FREEBOOTER_STEAM_DIR")
            .map(PathBuf::from)
            .or_else(|| config::default_steam_dir().ok())
        else {
            return false;
        };
        match cloud::LocalCloud::start(&steam_dir) {
            Ok(local) => {
                let _ = CLOUD_LOCAL.set(local.clone());
                local
            }
            Err(err) => {
                write_event(&serde_json::json!({
                    "event": "freebooter_cloud_hook_error",
                    "error": err.to_string(),
                }));
                return false;
            }
        }
    };
    let _ = CLOUD_PARSE_FN.set(parse_fn);
    let _ = CLOUD_SERIALIZE_FN.set(serialize_fn);
    let _ = CLOUD_ORIG_SLOT5.set(orig5);
    let _ = CLOUD_ORIG_SLOT7.set(orig7);
    let _ = CLOUD_ORIG_SLOT8.set(orig8);

    let slot5 = vtable + 5 * 8;
    let slot7 = vtable + 7 * 8;
    let slot8 = vtable + 8 * 8;
    let patched = unsafe {
        cloud_with_writable(slot5, 32, || {
            ptr::write(
                slot5 as *mut usize,
                hk_cloud_yield_send as *const () as usize,
            );
            ptr::write(
                slot7 as *mut usize,
                hk_cloud_notification as *const () as usize,
            );
            ptr::write(
                slot8 as *mut usize,
                hk_cloud_sync_send as *const () as usize,
            );
            true
        })
        .unwrap_or(false)
    };
    if !patched {
        write_event(&serde_json::json!({
            "event": "freebooter_cloud_hook_error",
            "error": "mprotect vtable page failed",
        }));
        return false;
    }
    CLOUD_HOOKS_INSTALLED.store(true, Ordering::Release);
    write_event(&serde_json::json!({
        "event": "freebooter_cloud_hook_installed",
        "vtable": format!("{vtable:#x}"),
        "slot5": format!("{orig5:#x}"),
        "slot7": format!("{orig7:#x}"),
        "slot8": format!("{orig8:#x}"),
        "parse_fn": format!("{parse_fn:#x}"),
        "serialize_fn": format!("{serialize_fn:#x}"),
        "cloud_root": local.root(),
        "cloud_port": local.url_host(),
        "steam_id": local.steam_id(),
    }));
    true
}

fn spawn_steam_cloud_hook_installer() {
    #[cfg(not(target_arch = "x86_64"))]
    {}
    #[cfg(target_arch = "x86_64")]
    {
        if CLOUD_HOOK_THREAD_STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::Builder::new()
            .name("freebooter-cloud-hooks".to_string())
            .spawn(move || {
                for attempt in 0..600 {
                    let ranges = steamclient_readable_ranges();
                    if !ranges.is_empty() && try_install_cloud_hooks(&ranges, attempt) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                write_event(&serde_json::json!({
                    "event": "freebooter_cloud_hook_error",
                    "error": "cloud hook install timed out",
                }));
            })
            .ok();
    }
}

static USER_APP_INFO_RESOLUTION: OnceLock<linux_resolve::UserAppInfoResolution> = OnceLock::new();

fn user_app_info_resolution() -> Option<linux_resolve::UserAppInfoResolution> {
    if let Some(resolved) = USER_APP_INFO_RESOLUTION.get() {
        return Some(resolved.clone());
    }
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let resolved = linux_resolve::resolve_user_app_info(&maps)?;
    let _ = USER_APP_INFO_RESOLUTION.set(resolved.clone());
    Some(resolved)
}

fn find_user_app_info_object() -> Option<usize> {
    if let Some(&cached) = USER_APP_INFO_THIS.get() {
        if cached != 0 {
            return Some(cached);
        }
    }
    let resolved = user_app_info_resolution()?;
    let needle = resolved.vtable.to_ne_bytes();
    let mem = std::fs::File::open("/proc/self/mem").ok()?;
    // Fast path: CUserAppInfo is embedded inside the CUser object whose `this`
    // we observe in GetSubscribedApps/CheckAppOwnership. Scan only that range.
    if let Some(engine_this) = ENGINE_THIS.get().copied() {
        if let Some(found) = safe_find_in_range(&mem, engine_this, 0x10000, &needle) {
            let _ = USER_APP_INFO_THIS.set(found);
            return Some(found);
        }
    }
    // Fallback: scan readable+writable mappings via /proc/self/mem (pread
    // returns EIO on an unmapped race instead of segfaulting).
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut parts = line.split_ascii_whitespace();
        let Some(range) = parts.next() else { continue };
        let Some(perms) = parts.next() else { continue };
        let _offset = parts.next();
        let _dev = parts.next();
        let _inode = parts.next();
        if !perms.contains('r') || !perms.contains('w') {
            continue;
        }
        let Some((start_s, end_s)) = range.split_once('-') else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            usize::from_str_radix(start_s, 16),
            usize::from_str_radix(end_s, 16),
        ) else {
            continue;
        };
        let len = end.saturating_sub(start);
        if !(8..=512 * 1024 * 1024).contains(&len) {
            continue;
        }
        if let Some(found) = safe_find_in_range(&mem, start, len, &needle) {
            let _ = USER_APP_INFO_THIS.set(found);
            return Some(found);
        }
    }
    None
}

/// Search `[start, start+len)` for `needle` using pread on /proc/self/mem.
/// Race-safe: concurrently unmapped pages yield EIO rather than SIGSEGV.
fn safe_find_in_range(
    mem: &std::fs::File,
    start: usize,
    len: usize,
    needle: &[u8],
) -> Option<usize> {
    use std::os::unix::fs::FileExt;
    const CHUNK: usize = 256 * 1024;
    let nlen = needle.len();
    let mut buf = vec![0u8; CHUNK + 16];
    let mut pos = 0usize;
    while pos + nlen <= len {
        let want = (len - pos).min(CHUNK + nlen);
        let mut got = 0usize;
        while got < want {
            match mem.read_at(&mut buf[got..want], (start + pos + got) as u64) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(_) => break,
            }
        }
        if got < nlen {
            // Skip a page and retry in case a region was unmapped mid-scan.
            pos += 4096;
            continue;
        }
        let mut i = 0usize;
        while i + nlen <= got {
            if &buf[i..i + nlen] == needle {
                return Some(start + pos + i);
            }
            i += 1;
        }
        if got <= nlen {
            pos += nlen;
        } else {
            pos += got - (nlen - 1);
        }
    }
    None
}

/// Ask Steam's IClientApps (CUserAppInfo) to invalidate appinfo/PICS cache for
/// these apps and refresh them. This is the live-reload hook that makes newly
/// added Lua games show up and download without restarting Steam.
fn request_app_info_update(app_ids: &[u32]) -> bool {
    if app_ids.is_empty() {
        return false;
    }
    let Some(this) = find_user_app_info_object() else {
        write_event(&serde_json::json!({
            "event": "freebooter_request_app_info_update_error",
            "error": "CUserAppInfo object not found",
            "app_ids": app_ids,
        }));
        return false;
    };
    let Some(resolved) = user_app_info_resolution() else {
        write_event(&serde_json::json!({
            "event": "freebooter_request_app_info_update_error",
            "error": "CUserAppInfo RTTI/vtable unresolved",
            "app_ids": app_ids,
        }));
        return false;
    };
    let Some(maps) = ModuleMaps::from_proc_maps("steamclient.so") else {
        return false;
    };
    let vptr = unsafe { *(this as *const usize) };
    if vptr != resolved.vtable {
        write_event(&serde_json::json!({
            "event": "freebooter_request_app_info_update_error",
            "error": "CUserAppInfo vptr mismatch",
            "app_ids": app_ids,
            "vptr": format!("{vptr:#x}"),
            "expected_vtable": format!("{:#x}", resolved.vtable),
        }));
        return false;
    }
    let slot = resolved.request_app_info_update_slot;
    let Some(slot_addr) = vptr.checked_add(slot * std::mem::size_of::<usize>()) else {
        return false;
    };
    let slot_fn = unsafe { *(slot_addr as *const usize) };
    if !maps.is_executable(slot_fn) {
        return false;
    }
    write_event(&serde_json::json!({
        "event": "freebooter_request_app_info_update_call",
        "app_ids": app_ids,
        "this": format!("{this:#x}"),
        "vptr": format!("{vptr:#x}"),
        "slot": slot,
        "slot_fn": format!("{slot_fn:#x}"),
        "engine_this": ENGINE_THIS.get().copied().map(|v| format!("{v:#x}")),
    }));
    let f: unsafe extern "C" fn(*mut c_void, *const u32, i32) -> i32 =
        unsafe { std::mem::transmute(slot_fn) };
    let result = unsafe { f(this as *mut c_void, app_ids.as_ptr(), app_ids.len() as i32) };
    write_event(&serde_json::json!({
        "event": "freebooter_request_app_info_update",
        "app_ids": app_ids,
        "this": format!("{this:#x}"),
        "result": result,
    }));
    true
}

fn hook_steam_dir() -> Option<PathBuf> {
    std::env::var_os("FREEBOOTER_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_steam_dir().ok())
}

unsafe extern "C" fn hk_read_depot_key(
    this: *mut c_void,
    depot_id: u32,
    out_buf: *mut c_void,
) -> bool {
    if let Some(index) = INDEX.get() {
        if let Some(key) = steam_adapter::prepare_depot_key(index, depot_id) {
            if !out_buf.is_null() {
                inject_key_into_utlbuf(out_buf, &key);
                write_event(&serde_json::json!({
                    "event": "freebooter_depot_key_injected",
                    "depot_id": depot_id,
                    "source": "lua",
                }));
                return true;
            }
        }
    }
    let Some(addr) = READ_DEPOT_KEY_TRAMP.get().copied() else {
        return false;
    };
    let tramp: ReadDepotKeyFn = std::mem::transmute(addr);
    tramp(this, depot_id, out_buf)
}

unsafe fn inject_key_into_utlbuf(out_buf: *mut c_void, key: &[u8]) {
    const DEPOT_KEY_LEN: usize = 32;
    // CUtlBuffer layout: pointer + allocation/grow/get/put/max-put.
    // i386 has a 4-byte pointer; x86_64 has an 8-byte pointer.
    #[cfg(target_arch = "x86_64")]
    const OFF_ALLOC: usize = 0x08;
    #[cfg(target_arch = "x86_64")]
    const OFF_GROW: usize = 0x0c;
    #[cfg(target_arch = "x86_64")]
    const OFF_GET: usize = 0x10;
    #[cfg(target_arch = "x86_64")]
    const OFF_PUT: usize = 0x14;
    #[cfg(target_arch = "x86_64")]
    const OFF_MAX_PUT: usize = 0x18;
    #[cfg(target_arch = "x86")]
    const OFF_ALLOC: usize = 0x04;
    #[cfg(target_arch = "x86")]
    const OFF_GROW: usize = 0x08;
    #[cfg(target_arch = "x86")]
    const OFF_GET: usize = 0x0c;
    #[cfg(target_arch = "x86")]
    const OFF_PUT: usize = 0x10;
    #[cfg(target_arch = "x86")]
    const OFF_MAX_PUT: usize = 0x14;

    let bytes = out_buf as *mut u8;
    let data_ptr_ptr = bytes as *mut *mut u8;
    let mut data_ptr = *data_ptr_ptr;
    if data_ptr.is_null() {
        let leaked = Box::into_raw(vec![0u8; DEPOT_KEY_LEN].into_boxed_slice()) as *mut u8;
        *data_ptr_ptr = leaked;
        *(bytes.add(OFF_ALLOC) as *mut i32) = DEPOT_KEY_LEN as i32;
        *(bytes.add(OFF_GROW) as *mut i32) = -1; // EXTERNAL_BUFFER_MARKER
        data_ptr = leaked;
    }
    std::ptr::copy_nonoverlapping(key.as_ptr(), data_ptr, DEPOT_KEY_LEN);
    *(bytes.add(OFF_GET) as *mut i32) = 0;
    *(bytes.add(OFF_PUT) as *mut i32) = DEPOT_KEY_LEN as i32;
    *(bytes.add(OFF_MAX_PUT) as *mut i32) = DEPOT_KEY_LEN as i32;
}

fn find_grow_from_load_package(load_pkg_addr: usize) -> Option<usize> {
    const SCAN_LEN: usize = 0x600;
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let bytes = maps.read_bytes(load_pkg_addr, SCAN_LEN)?;
    // `lea rdi, [rbx+0x40]; sub esi, eax; call CUtlMemory<int>::Grow`
    let needle = [0x48, 0x8d, 0x7b, 0x40, 0x29, 0xc6, 0xe8];
    if let Some(i) = bytes.windows(needle.len()).position(|w| w == needle) {
        let rel = i32::from_le_bytes(bytes.get(i + 7..i + 11)?.try_into().ok()?);
        let call_addr = load_pkg_addr + i + 6;
        let target = (call_addr as isize + 5 + rel as isize) as usize;
        if maps.is_executable(target) {
            return Some(target);
        }
    }
    None
}

fn proc_read_u32(mem: &std::fs::File, addr: usize) -> Option<u32> {
    use std::os::unix::fs::FileExt;
    let mut buf = [0u8; 4];
    let mut got = 0usize;
    while got < buf.len() {
        match mem.read_at(&mut buf[got..], addr.checked_add(got)? as u64) {
            Ok(0) => return None,
            Ok(n) => got += n,
            Err(_) => return None,
        }
    }
    Some(u32::from_ne_bytes(buf))
}

fn proc_read_u64(mem: &std::fs::File, addr: usize) -> Option<u64> {
    use std::os::unix::fs::FileExt;
    let mut buf = [0u8; 8];
    let mut got = 0usize;
    while got < buf.len() {
        match mem.read_at(&mut buf[got..], addr.checked_add(got)? as u64) {
            Ok(0) => return None,
            Ok(n) => got += n,
            Err(_) => return None,
        }
    }
    Some(u64::from_ne_bytes(buf))
}

/// Locate CPackageInfoCache through its RTTI vtable and return the anonymous
/// package (package_id == 0) CPackageInfo pointer. Needed because SteamRT3
/// loads packageinfo.vdf from disk before our LoadPackage detour is installed.
fn find_anonymous_package_via_engine() -> Option<usize> {
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let resolved = linux_resolve::resolve_package_info_cache(&maps)?;
    let cache = resolved.object?;
    let mem = std::fs::File::open("/proc/self/mem").ok()?;
    if proc_read_u64(&mem, cache)? != resolved.vtable as u64 {
        return None;
    }
    // CUtlMap internals of CPackageInfoCache. Verified against SteamRT3
    // 2026-12-16 and 2026-12-21 x86_64 builds (and the live Steam process).
    let map_mem = proc_read_u64(&mem, cache.checked_add(0x38)?)? as usize;
    let count = proc_read_u32(&mem, cache.checked_add(0x2c)?)? as usize;
    if map_mem == 0 || count == 0 || count > 10_000 {
        return None;
    }
    for i in 0..count {
        let node = map_mem.checked_add(i.checked_mul(0x20)?)?;
        let pinfo = proc_read_u64(&mem, node.checked_add(0x18)?)? as usize;
        if pinfo != 0 {
            let pkg_id = proc_read_u32(&mem, pinfo)?;
            if pkg_id == 0 {
                return Some(pinfo);
            }
        }
    }
    None
}

fn ensure_anonymous_pkg_extended() {
    let mut p = ANONYMOUS_PKG_INFO.load(Ordering::Acquire);
    if p == 0 {
        if let Some(found) = find_anonymous_package_via_engine() {
            ANONYMOUS_PKG_INFO.store(found, Ordering::Release);
            p = found;
        }
    }
    if p != 0 {
        unsafe { extend_anonymous_pkg(p as *mut c_void) };
    }
}

fn spawn_anonymous_pkg_extender() {
    if ANON_PKG_EXTENDER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::Builder::new()
        .name("freebooter-anonpkg".to_string())
        .spawn(|| {
            for _ in 0..120 {
                ensure_anonymous_pkg_extended();
                if ANONYMOUS_PKG_INFO.load(Ordering::Acquire) != 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        })
        .ok();
}

/// Ask Steam's own main loop to run `BCheckUserLicensesUpdate` (the
/// package/app-info license walk) on the next tick. This is required for
/// hot-added Lua apps to enter Steam's internal license/app maps, so depot
/// resolution (BuildDepotDependency) includes their own depots instead of
/// only shared redistributables.
fn license_flag_offset() -> Option<usize> {
    static OFFSET: OnceLock<usize> = OnceLock::new();
    if let Some(&offset) = OFFSET.get() {
        return Some(offset);
    }
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let resolved = linux_resolve::resolve_license_flag(&maps)?;
    let _ = OFFSET.set(resolved.flag_offset);
    Some(resolved.flag_offset)
}

fn request_steam_license_update_walk() {
    let cuser = CUSER_PTR.load(Ordering::Acquire);
    if cuser == 0 {
        return;
    }
    let Some(offset) = license_flag_offset() else {
        write_event(&serde_json::json!({
            "event": "freebooter_license_update_walk_error",
            "error": "CUser::RunPendingLicensesCheck flag unresolved",
        }));
        return;
    };
    let Some(flag_addr) = cuser.checked_add(offset) else {
        return;
    };
    // `CUser::RunPendingLicensesCheck` reads this byte, clears it, and calls
    // `BCheckUserLicensesUpdate` on the next client tick.
    unsafe {
        ptr::write_volatile(flag_addr as *mut u8, 1);
    }
    write_event(&serde_json::json!({
        "event": "freebooter_license_update_walk_requested",
        "cuser": format!("{cuser:#x}"),
        "flag_offset": format!("{offset:#x}"),
    }));
}

unsafe extern "C" fn hk_get_manifest_request_code(
    this: *mut c_void,
    app_id: u32,
    depot_id: u32,
    manifest_gid: u64,
    branch: *const c_char,
    out_request_code: *mut u64,
) -> u32 {
    let Some(addr) = GET_MANIFEST_REQUEST_CODE_TRAMP.get().copied() else {
        return 2;
    };
    let tramp: GetManifestRequestCodeFn = std::mem::transmute(addr);
    let Some(index) = INDEX.get() else {
        return tramp(
            this,
            app_id,
            depot_id,
            manifest_gid,
            branch,
            out_request_code,
        );
    };
    let intercept = index.depot_key(depot_id).is_some() || index.manifest_pin(depot_id).is_some();
    if !intercept || out_request_code.is_null() {
        return tramp(
            this,
            app_id,
            depot_id,
            manifest_gid,
            branch,
            out_request_code,
        );
    }
    let steam_result = tramp(
        this,
        app_id,
        depot_id,
        manifest_gid,
        branch,
        out_request_code,
    );
    let steam_code = *out_request_code;
    let has_local_manifest = hook_steam_dir()
        .map(|dir| {
            dir.join("depotcache")
                .join(format!("{depot_id}_{manifest_gid}.manifest"))
                .exists()
        })
        .unwrap_or(false);
    let (result, code, source) = if has_local_manifest {
        if steam_result == 1 && steam_code != 0 {
            (steam_result, steam_code, "steam-local-manifest")
        } else {
            (1, 0, "local-manifest")
        }
    } else if let Some(provider) = freebooter_core::requestcode::fetch_request_code(manifest_gid) {
        (1, provider, "provider")
    } else if steam_result == 1 && steam_code != 0 {
        (steam_result, steam_code, "steam")
    } else {
        (steam_result, steam_code, "steam-failure")
    };
    *out_request_code = code;
    write_event(&serde_json::json!({
        "event": "freebooter_manifest_request_code",
        "app_id": app_id,
        "depot_id": depot_id,
        "manifest_gid": manifest_gid,
        "result": result,
        "code": code,
        "source": source,
        "steam_result": steam_result,
        "steam_code": steam_code,
        "local_manifest": has_local_manifest,
    }));
    result
}

unsafe extern "C" fn hk_load_package(
    p_info: *mut c_void,
    sha1: *mut u8,
    cn: i32,
    kv_buf: *mut c_void,
) -> u8 {
    let Some(addr) = LOAD_PACKAGE_TRAMP.get().copied() else {
        return 0;
    };
    let tramp: LoadPackageFn = std::mem::transmute(addr);
    let ok = tramp(p_info, sha1, cn, kv_buf);
    if !p_info.is_null() {
        let pkg_id = *(p_info as *const u32);
        if ok != 0 && pkg_id == 0 {
            ANONYMOUS_PKG_INFO.store(p_info as usize, Ordering::Release);
            extend_anonymous_pkg(p_info);
        }
    }
    ok
}

/// Append managed/lua app ids into CPackageInfo::m_vecAppIDs (offset 0x40 on
/// x86_64). The vector's CUtlMemory<int>::Grow helper is resolved from the
/// LoadPackage call site.
unsafe fn extend_anonymous_pkg(p_info: *mut c_void) {
    let Some(index) = INDEX.get() else {
        return;
    };
    let Some(grow_addr) = CUTL_MEMORY_GROW_INT_ADDR.get().copied() else {
        return;
    };
    #[cfg(target_arch = "x86_64")]
    let (base_off, alloc_off, size_off) = (0x40usize, 0x48usize, 0x50usize);
    #[cfg(target_arch = "x86")]
    let (base_off, alloc_off, size_off) = (0x38usize, 0x3cusize, 0x44usize);
    let base = (p_info as *mut u8).add(base_off);
    let alloc_ptr = (p_info as *mut u8).add(alloc_off) as *mut i32;
    let size_ptr = (p_info as *mut u8).add(size_off) as *mut i32;
    let data_ptr_ptr = base as *mut *mut u32;
    let orig_size = *size_ptr;
    let data = *data_ptr_ptr;
    let mut existing: HashSet<u32> = HashSet::new();
    if !data.is_null() && orig_size > 0 {
        for i in 0..orig_size as usize {
            existing.insert(*data.add(i));
        }
    }
    let want: Vec<u32> = index
        .managed_app_ids()
        .into_iter()
        .filter(|id| *id != 0 && !existing.contains(id))
        .collect();
    if want.is_empty() {
        return;
    }
    let needed = orig_size + want.len() as i32;
    if needed > *alloc_ptr {
        let grow: CUtlMemoryGrowFn = std::mem::transmute(grow_addr);
        grow(base as *mut c_void, needed - *alloc_ptr);
    }
    let data = *data_ptr_ptr;
    if data.is_null() {
        return;
    }
    for id in &want {
        let idx = *size_ptr as usize;
        *data.add(idx) = *id;
        *size_ptr += 1;
    }
    write_event(&serde_json::json!({
        "event": "freebooter_anonymous_package_extended",
        "app_ids": want,
        "size_before": orig_size,
        "size_after": *size_ptr,
    }));
}

fn extend_anonymous_pkg_from_hot_reload() {
    ensure_anonymous_pkg_extended();
}

unsafe extern "C" fn hk_send_callback_to_pipe_common(
    this: *mut c_void,
    callback_id: u32,
    data: *mut u8,
    data_size: u32,
    flags: u32,
    tramp_slot: &OnceLock<usize>,
) {
    if !this.is_null() {
        LAST_CALLBACK_PIPE.store(this as usize, Ordering::Release);
    }
    if callback_id == 0xf90be && !data.is_null() && data_size >= 1 {
        // AppLicensesChanged_t::m_bReloadAll — make Steam UI re-evaluate all
        // library licenses/app overviews after a hot-reload.
        *data = 1;
    }
    let tid = current_tid();
    if !SEND_CALLBACK_SEEN.swap(true, Ordering::AcqRel) {
        write_event(&serde_json::json!({
            "event": "freebooter_send_callback_to_pipe_hook",
            "callback_id": callback_id,
            "data_size": data_size,
            "pipe": format!("{:#x}", this as usize),
            "tid": tid,
        }));
    }
    if let Some(addr) = tramp_slot.get().copied() {
        if IPC_THREAD_TID.load(Ordering::Relaxed) == 0 {
            IPC_THREAD_TID.store(tid as usize, Ordering::Release);
            IPC_TRAMP_ADDR.store(addr, Ordering::Release);
        }
        let tramp: SendCallbackToPipeFn = std::mem::transmute(addr);
        tramp(this, callback_id, data, data_size, flags);
        // Flush queued license refresh here: we are now on the exact thread
        // that owns this callback pipe, satisfying pipes.cpp's thread check.
        flush_pending_license_reload(this, addr);
    }
}

/// Send our queued AppLicensesChanged_t on `tid` only if it matches the
/// thread that owns the captured callback pipe.
unsafe fn flush_pending_license_reload(pipe: *mut c_void, tramp_addr: usize) {
    if !PENDING_LICENSE_RELOAD.load(Ordering::Acquire) {
        return;
    }
    if pipe.is_null() || tramp_addr == 0 {
        return;
    }
    let expected_tid = IPC_THREAD_TID.load(Ordering::Acquire);
    if expected_tid == 0 || expected_tid != current_tid() as usize {
        return;
    }
    if !PENDING_LICENSE_RELOAD.swap(false, Ordering::AcqRel) {
        return;
    }
    let tramp: SendCallbackToPipeFn = std::mem::transmute(tramp_addr);
    let mut payload = [0u8; 0x118];
    payload[0] = 1; // m_bReloadAll
    tramp(pipe, 0xf90be, payload.as_mut_ptr(), 0x118, 0);
    write_event(&serde_json::json!({
        "event": "freebooter_inject_app_licenses_changed",
        "pipe": format!("{:#x}", pipe as usize),
        "reload_all": true,
        "tid": current_tid(),
    }));
}

unsafe fn try_flush_pending_license_reload_from_other_hook() {
    if !PENDING_LICENSE_RELOAD.load(Ordering::Acquire) {
        return;
    }
    let pipe = LAST_CALLBACK_PIPE.load(Ordering::Acquire) as *mut c_void;
    let tramp = IPC_TRAMP_ADDR.load(Ordering::Acquire);
    flush_pending_license_reload(pipe, tramp);
}

fn current_tid() -> i64 {
    unsafe { libc::syscall(libc::SYS_gettid) as i64 }
}

unsafe extern "C" fn hk_send_callback_to_pipe_a(
    this: *mut c_void,
    callback_id: u32,
    data: *mut u8,
    data_size: u32,
    flags: u32,
) {
    hk_send_callback_to_pipe_common(
        this,
        callback_id,
        data,
        data_size,
        flags,
        &SEND_CALLBACK_TO_PIPE_TRAMP_A,
    );
}

unsafe extern "C" fn hk_send_callback_to_pipe_b(
    this: *mut c_void,
    callback_id: u32,
    data: *mut u8,
    data_size: u32,
    flags: u32,
) {
    hk_send_callback_to_pipe_common(
        this,
        callback_id,
        data,
        data_size,
        flags,
        &SEND_CALLBACK_TO_PIPE_TRAMP_B,
    );
}

fn find_depot_vector_grow(build_depot_addr: usize) -> Option<usize> {
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let bytes = maps.read_bytes(build_depot_addr, 0x1440)?;
    for i in 0..bytes.len().saturating_sub(5) {
        if bytes[i] != 0xe8 {
            continue;
        }
        let Ok(rel_bytes) = bytes[i + 1..i + 5].try_into() else {
            continue;
        };
        let rel = i32::from_le_bytes(rel_bytes);
        let target = ((build_depot_addr + i + 5) as isize + rel as isize) as usize;
        if !maps.is_executable(target) {
            continue;
        }
        // CUtlMemory<T>::Grow entry + baked element size at +0x24.
        let Some(head) = maps.read_bytes(target, 0x28) else {
            continue;
        };
        if head.starts_with(&[
            0x85, 0xf6, 0x41, 0x54, 0x41, 0x89, 0xf4, 0x55, 0x48, 0x8d, 0x2d,
        ]) && head.get(0x23) == Some(&0xb9)
            && u32::from_le_bytes(head[0x24..0x28].try_into().ok()?) == 0x20
        {
            return Some(target);
        }
    }
    None
}

fn fetch_appinfo_depots(app_id: u32) -> Option<Vec<freebooter_core::appinfo_vdf::DepotInfo>> {
    let this = find_user_app_info_object()?;
    let resolved = user_app_info_resolution()?;
    let maps = ModuleMaps::from_proc_maps("steamclient.so")?;
    let vptr = unsafe { *(this as *const usize) };
    if vptr != resolved.vtable {
        return None;
    }
    let slot = resolved.get_app_data_section_slot;
    let slot_addr = vptr.checked_add(slot * std::mem::size_of::<usize>())?;
    let slot_fn = unsafe { *(slot_addr as *const usize) };
    if !maps.is_executable(slot_fn) {
        return None;
    }
    let f: GetAppDataSectionFn = unsafe { std::mem::transmute(slot_fn) };
    let mut buf = vec![0u8; 512 * 1024];
    let n = unsafe {
        f(
            this as *mut c_void,
            app_id,
            7, // EAppInfoSection::Depots
            buf.as_mut_ptr(),
            buf.len() as u32,
            0,
        )
    } as usize;
    if n == 0 {
        return None;
    }
    let n = n.min(buf.len());
    freebooter_core::appinfo_vdf::parse_depots(&buf[..n])
}

unsafe fn append_depot_entry(
    vec_ptr: *mut CUtlVectorDepotEntry,
    grow: CUtlMemoryGrowFn,
    entry: DepotEntry,
) -> bool {
    let vec = &mut *vec_ptr;
    if vec.m_size < 0 || vec.m_alloc_count < 0 {
        return false;
    }
    let needed = vec.m_size.saturating_add(1);
    if needed > vec.m_alloc_count {
        grow(vec_ptr as *mut c_void, needed - vec.m_alloc_count);
    }
    let vec = &mut *vec_ptr;
    if vec.m_size < 0 || vec.m_size >= vec.m_alloc_count || vec.m_memory.is_null() {
        return false;
    }
    *vec.m_memory.add(vec.m_size as usize) = entry;
    vec.m_size += 1;
    true
}

/// Directly append managed depots that Steam's license cache omitted (common
/// right after a live Lua hot-add) using the appinfo depots section.
unsafe fn inject_missing_depots(
    index: &RuntimeIndex,
    app_id: u32,
    depot_info: *mut CUtlVectorDepotEntry,
    shared_depot_info: *mut CUtlVectorDepotEntry,
) {
    if !index.is_app_unlocked(app_id) {
        return;
    }
    let Some(grow_addr) = DEPOT_VECTOR_GROW_ADDR.get().copied() else {
        return;
    };
    let mut existing: HashSet<u32> = HashSet::new();
    for vec_ptr in [depot_info, shared_depot_info] {
        if vec_ptr.is_null() {
            continue;
        }
        let vec = &*vec_ptr;
        if !vec.m_memory.is_null() && vec.m_size > 0 {
            for i in 0..vec.m_size as usize {
                existing.insert((*vec.m_memory.add(i)).depot_id);
            }
        }
    }
    let Some(depots) = fetch_appinfo_depots(app_id) else {
        write_event(&serde_json::json!({
            "event": "freebooter_appinfo_depots_unavailable",
            "app_id": app_id,
        }));
        return;
    };
    let grow: CUtlMemoryGrowFn = std::mem::transmute(grow_addr);
    for d in depots {
        if existing.contains(&d.depot_id) {
            continue;
        }
        let managed =
            index.depot_key(d.depot_id).is_some() || index.manifest_pin(d.depot_id).is_some();
        if !managed {
            continue;
        }
        let pinned_gid = index.manifest_pin(d.depot_id).filter(|g| *g != 0);
        let gid = pinned_gid.unwrap_or(d.manifest_gid);
        let size = index
            .manifest_size(d.depot_id)
            .filter(|s| *s > 0)
            .or_else(|| {
                hook_steam_dir().and_then(|dir| {
                    freebooter_core::manifest::depotcache_manifest_size_at_path(
                        &dir, d.depot_id, gid,
                    )
                })
            })
            .unwrap_or(d.manifest_size);
        if gid == 0 && size == 0 {
            continue;
        }
        let from_app = d.from_app.unwrap_or(app_id);
        let target_vec = if d.from_app.is_some() && d.from_app != Some(app_id) {
            shared_depot_info
        } else {
            depot_info
        };
        if target_vec.is_null() {
            continue;
        }
        if append_depot_entry(
            target_vec,
            grow,
            DepotEntry {
                depot_id: d.depot_id,
                app_id: from_app,
                manifest_gid: gid,
                manifest_size: size,
                depot_from_app: 0,
                reserved: 0,
            },
        ) {
            existing.insert(d.depot_id);
            write_event(&serde_json::json!({
                "event": "freebooter_build_depot_injected",
                "app_id": app_id,
                "depot_id": d.depot_id,
                "from_app": from_app,
                "manifest_gid": gid,
                "manifest_size": size,
                "pinned": pinned_gid.is_some(),
            }));
        }
    }
}

unsafe extern "C" fn hk_build_depot_dependency(
    this: *mut c_void,
    app_id: u32,
    user_config: *mut c_void,
    depot_info: *mut CUtlVectorDepotEntry,
    shared_depot_info: *mut CUtlVectorDepotEntry,
    steam_app: *mut c_void,
    build_id: *mut u32,
    beta_fallback: *mut bool,
) -> bool {
    let Some(addr) = BUILD_DEPOT_DEPENDENCY_TRAMP.get().copied() else {
        return false;
    };
    let tramp: BuildDepotDependencyFn = std::mem::transmute(addr);
    let result = tramp(
        this,
        app_id,
        user_config,
        depot_info,
        shared_depot_info,
        steam_app,
        build_id,
        beta_fallback,
    );
    if !result {
        return result;
    }
    let Some(index) = INDEX.get() else {
        return result;
    };
    let steam_dir = hook_steam_dir();
    inject_missing_depots(index, app_id, depot_info, shared_depot_info);
    let mut patched = 0usize;
    let mut seen = 0usize;
    for vec_ptr in [depot_info, shared_depot_info] {
        if vec_ptr.is_null() {
            continue;
        }
        let vec = &mut *vec_ptr;
        if vec.m_memory.is_null() || vec.m_size <= 0 {
            continue;
        }
        let entries = slice::from_raw_parts_mut(vec.m_memory, vec.m_size as usize);
        let report = steam_adapter::patch_depot_entries(index, entries, steam_dir.as_deref());
        seen += report.entries_seen;
        patched += report.entries_patched;
    }
    if patched > 0 {
        write_event(&serde_json::json!({
            "event": "freebooter_build_depot_patched",
            "app_id": app_id,
            "entries_seen": seen,
            "entries_patched": patched,
        }));
    }
    result
}

fn spacewar_fix_enabled(app_id: u32) -> bool {
    if app_id == 0 || app_id == SPACEWAR_APP_ID {
        return false;
    }
    let Ok(path) = config::default_config_path() else {
        return false;
    };
    let Ok(cfg) = config::load_or_create(&path) else {
        return false;
    };
    cfg.entries.iter().any(|entry| match entry {
        config::Entry::Steam(entry) => entry.id == app_id && entry.spacewar_fix,
    })
}

struct SpawnEnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl SpawnEnvGuard {
    fn apply(app_id: u32) -> Self {
        let mut values: Vec<(&'static str, String)> = vec![
            ("SF_EPIC_FIX_APP_ID", app_id.to_string()),
            ("SF_EOS_HAS_DLL", "1".to_string()),
            ("SF_EPIC_FIX", "1".to_string()),
        ];
        if let Ok(config_dir) = config::config_dir() {
            values.push((
                "SF_EOS_PROXY_LOG",
                config_dir
                    .join("epic_fix")
                    .join(format!("eos-{app_id}.log"))
                    .to_string_lossy()
                    .into_owned(),
            ));
        }
        let mut saved = Vec::with_capacity(values.len());
        for (key, value) in values {
            saved.push((key, std::env::var_os(key)));
            std::env::set_var(key, value);
        }
        Self { saved }
    }
}

impl Drop for SpawnEnvGuard {
    fn drop(&mut self) {
        for (key, value) in self.saved.drain(..).rev() {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

unsafe extern "C" fn hk_spawn_process(
    this: *mut c_void,
    binary_path: *const c_char,
    command_line: *mut c_char,
    working_dir: *const c_char,
    game_id: *mut u64,
    steam_app_data: *const c_char,
    un_app_id: u32,
    un_flags: u32,
    launch_source: u32,
    un_unknown: u32,
    out_error_code: *mut u32,
) -> c_int {
    let Some(tramp_addr) = SPAWN_PROCESS_TRAMP.get().copied() else {
        return -1;
    };
    let tramp: SpawnProcessFn = std::mem::transmute(tramp_addr);
    let raw_game_id = if game_id.is_null() {
        0
    } else {
        unsafe { *game_id }
    };
    let mut effective_un_app_id = un_app_id;
    let mut env_guard = None;
    if !game_id.is_null() {
        let real_app_id = game_id_app_id(raw_game_id);
        if real_app_id != 0 && spacewar_fix_enabled(real_app_id) {
            let plan = plan_spawn_process_ids(true, raw_game_id, un_app_id);
            if plan.rewrite_to_spacewar {
                unsafe {
                    *game_id = plan.effective_game_id;
                }
                effective_un_app_id = plan.effective_un_app_id;
                SPAWNED_REAL_APP_ID.store(plan.real_app_id, Ordering::Release);
                let working_dir_text = cstr_to_string(working_dir).unwrap_or_default();
                let working_dir_path =
                    (!working_dir_text.is_empty()).then(|| PathBuf::from(&working_dir_text));
                let mut eos_roots: Vec<PathBuf> = Vec::new();
                if let Some(dir) = working_dir_path.as_ref() {
                    eos_roots.push(dir.clone());
                }
                if let Some(steam_dir) = hook_steam_dir() {
                    if let Some(dir) = steamstub::app_install_dir(&steam_dir, plan.real_app_id) {
                        if !eos_roots.contains(&dir) {
                            eos_roots.push(dir);
                        }
                    }
                }
                let eos_dll = eos_roots.iter().find_map(|root| find_eos_sdk_dll(root));
                if eos_dll.is_some() {
                    env_guard = Some(SpawnEnvGuard::apply(plan.real_app_id));
                }
                write_event(&serde_json::json!({
                    "event": "freebooter_spawn_process_rewrite",
                    "real_app_id": plan.real_app_id,
                    "game_id_before": raw_game_id,
                    "game_id_after": plan.effective_game_id,
                    "un_app_id_before": un_app_id,
                    "un_app_id_after": effective_un_app_id,
                    "binary": cstr_to_string(binary_path),
                    "working_dir": working_dir_text,
                    "eos_dll": eos_dll,
                }));
            } else if real_app_id == SPACEWAR_APP_ID {
                // Keep any earlier real id if Steam itself invokes 480.
            } else {
                SPAWNED_REAL_APP_ID.store(0, Ordering::Release);
            }
        } else if real_app_id != 0 {
            SPAWNED_REAL_APP_ID.store(0, Ordering::Release);
        }
    }
    let result = unsafe {
        tramp(
            this,
            binary_path,
            command_line,
            working_dir,
            game_id,
            steam_app_data,
            effective_un_app_id,
            un_flags,
            launch_source,
            un_unknown,
            out_error_code,
        )
    };
    drop(env_guard);
    result
}

unsafe extern "C" fn hk_check_app_ownership(
    this: *mut c_void,
    app_id: u32,
    info: *mut CAppOwnershipInfo,
) -> u32 {
    if !this.is_null() {
        let _ = CUSER_PTR.compare_exchange(0, this as usize, Ordering::AcqRel, Ordering::Acquire);
    }
    let Some(addr) = CHECK_APP_OWNERSHIP_TRAMP.get().copied() else {
        return 0;
    };
    let tramp: CheckAppOwnershipFn = std::mem::transmute(addr);
    let result = tramp(this, app_id, info);
    let Some(index) = INDEX.get() else {
        return result;
    };
    if info.is_null() {
        try_flush_pending_license_reload_from_other_hook();
        return result;
    }
    if !index.is_app_unlocked(app_id) {
        try_flush_pending_license_reload_from_other_hook();
        return result;
    }

    patch_app_ownership(info);
    write_event(&serde_json::json!({
        "event": "freebooter_check_app_ownership",
        "app_id": app_id,
        "original_result": result,
        "unlocked": true,
        "tid": current_tid(),
    }));
    try_flush_pending_license_reload_from_other_hook();
    1
}

unsafe fn patch_app_ownership(info: *mut CAppOwnershipInfo) {
    (*info).owner = 0;
    (*info).real_owner = 0;
    (*info).family_shared = false;
    (*info).license_permanent = true;
    (*info).retail_license = false;
    (*info).license_expired = false;
    (*info).license_pending = false;
    (*info).license_locked = false;
    (*info).release_state = 4;
    (*info).owns_license = true;
    (*info).low_violence = false;
    (*info).region_restricted = false;
    (*info).auto_grant = false;
    (*info).trial_time = 0;
    (*info).from_free_weekend = false;
    (*info).free_license = false;
    (*info).site_license = false;
}

#[cfg(target_arch = "x86_64")]
fn steamclient_readable_ranges() -> Vec<ModuleRange> {
    ModuleMaps::from_proc_maps("steamclient.so")
        .map(|maps| maps.readable)
        .unwrap_or_default()
}

#[cfg(target_arch = "x86_64")]
fn scan_entry_signature(ranges: &[ModuleRange], signature: &str) -> Option<usize> {
    let pattern = parse_signature(signature)?;
    for range in ranges {
        let len = range.end.checked_sub(range.start)?;
        if len < pattern.len() {
            continue;
        }
        // SAFETY: ranges come from readable /proc/self/maps entries for this process.
        let bytes = unsafe { slice::from_raw_parts(range.start as *const u8, len) };
        if let Some(offset) = scan_bytes(bytes, &pattern) {
            return Some(range.start + offset);
        }
    }
    None
}

#[cfg(target_arch = "x86_64")]
fn parse_signature(signature: &str) -> Option<Vec<Option<u8>>> {
    signature
        .split_ascii_whitespace()
        .map(|token| {
            if token == "?" || token == "??" {
                Some(None)
            } else {
                u8::from_str_radix(token, 16).ok().map(Some)
            }
        })
        .collect()
}

#[cfg(target_arch = "x86_64")]
fn scan_bytes(bytes: &[u8], pattern: &[Option<u8>]) -> Option<usize> {
    if pattern.is_empty() || bytes.len() < pattern.len() {
        return None;
    }
    bytes.windows(pattern.len()).position(|window| {
        window
            .iter()
            .zip(pattern)
            .all(|(actual, expected)| expected.map_or(true, |expected| *actual == expected))
    })
}

fn spawn_hubcap_precache(
    index: &'static RuntimeIndex,
    cfg: config::Config,
    lua_dir: PathBuf,
    steam_dir: PathBuf,
) {
    if !hubcap_precache_enabled() {
        return;
    }
    let Some(api_key) = config::hubcap_api_key(&cfg) else {
        return;
    };
    let app_ids = hubcap_apps_to_precache(&cfg, &lua_dir);
    if app_ids.is_empty() {
        return;
    }
    if HUBCAP_PRECACHE_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }

    std::thread::Builder::new()
        .name("freebooter-hubcap-precache".to_string())
        .spawn(move || {
            let provider =
                HubcapManifestProvider::new(ReqwestHubcapClient::new(HUBCAP_BASE_URL, api_key));
            for app_id in app_ids {
                match provider.ingest_app(index, app_id, &lua_dir, &steam_dir) {
                    Ok(report) => {
                        write_event(&serde_json::json!({
                            "event": "freebooter_hubcap_precache",
                            "app_id": report.app_id,
                            "wrote_lua": report.wrote_lua,
                            "manifests_written": report.manifests_written,
                            "unsafe_entries_ignored": report.unsafe_entries_ignored,
                            "runtime_items": report.runtime_items,
                            "manifest_error": report.manifest_error,
                            "managed_app_ids": index.managed_app_ids(),
                            "manifest_sizes": index.snapshot_manifest_sizes(),
                        }));
                        persist_depot_keys_event(index, &steam_dir, "hubcap_precache");
                        scan_steamstub_apps("hubcap_precache", &[report.app_id], &steam_dir);
                    }
                    Err(err) => {
                        write_event(&serde_json::json!({
                            "event": "freebooter_hubcap_precache_error",
                            "app_id": app_id,
                            "error": err.to_string(),
                        }));
                    }
                }
            }
        })
        .ok();
}

fn hubcap_precache_enabled() -> bool {
    std::env::var("FREEBOOTER_HUBCAP_PRECACHE")
        .map(|value| {
            matches!(
                value.trim(),
                "1" | "true" | "TRUE" | "yes" | "YES" | "on" | "ON"
            )
        })
        .unwrap_or(false)
}

fn hubcap_apps_to_precache(cfg: &config::Config, lua_dir: &Path) -> Vec<u32> {
    cfg.all_app_ids()
        .into_iter()
        .filter(|app_id| !lua_dir.join(format!("{app_id}.lua")).exists())
        .collect()
}

fn spawn_steamstub_sweep(app_ids: Vec<u32>, steam_dir: PathBuf) {
    if std::env::var("FREEBOOTER_STEAMSTUB").as_deref() == Ok("0") {
        return;
    }
    if STEAMSTUB_SWEEP_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }

    std::thread::Builder::new()
        .name("freebooter-steamstub-sweep".to_string())
        .spawn(move || run_steamstub_watcher(app_ids, steam_dir))
        .ok();
}

fn run_steamstub_watcher(initial_ids: Vec<u32>, steam_dir: PathBuf) {
    let mut seen: HashMap<u32, steamstub::AppInstallState> = HashMap::new();
    let mut pending_initial: HashSet<u32> = initial_ids.into_iter().collect();
    let mut first_pass = true;
    loop {
        let mut ids: Vec<u32> = INDEX
            .get()
            .map(|index| index.managed_app_ids())
            .unwrap_or_default();
        ids.extend(pending_initial.drain());
        let ids = sorted_unique(&ids);
        let mut active = HashSet::new();
        for app_id in ids {
            let Some(state) = steamstub::app_install_state(&steam_dir, app_id) else {
                continue;
            };
            if !state.fully_installed {
                continue;
            }
            active.insert(app_id);
            if seen.get(&app_id) == Some(&state) {
                continue;
            }
            let trigger = if first_pass {
                "startup"
            } else if seen.contains_key(&app_id) {
                "update"
            } else {
                "installed"
            };
            let report = steamstub::scan_app(&steam_dir, app_id);
            write_event(&serde_json::json!({
                "event": "freebooter_steamstub_scan",
                "trigger": trigger,
                "app_id": report.app_id,
                "install_dir": report.install_dir,
                "seen": report.seen,
                "unpacked": report.unpacked,
            }));
            if report.install_dir.is_some() {
                seen.insert(app_id, state);
            }
        }
        seen.retain(|app_id, _| active.contains(app_id));
        first_pass = false;
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn scan_steamstub_apps(trigger: &str, app_ids: &[u32], steam_dir: &Path) {
    if std::env::var("FREEBOOTER_STEAMSTUB").as_deref() == Ok("0") {
        return;
    }
    for app_id in sorted_unique(app_ids) {
        let report = steamstub::scan_app(steam_dir, app_id);
        write_event(&serde_json::json!({
            "event": "freebooter_steamstub_scan",
            "trigger": trigger,
            "app_id": report.app_id,
            "install_dir": report.install_dir,
            "seen": report.seen,
            "unpacked": report.unpacked,
        }));
    }
}

/// Strip SteamStub right before Steam launches a managed app so a fresh
/// install (or a post-update executable) is always unpacked before the game
/// process starts, even if the watcher has not scanned it yet.
fn maybe_scan_launch_steamstub(args: &[String]) {
    if std::env::var("FREEBOOTER_STEAMSTUB").as_deref() == Ok("0") {
        return;
    }
    let command_text = args.join(" ");
    if !command_text.contains("SteamLaunch") && !command_text.contains("AppId=") {
        return;
    }
    let Some(index) = INDEX.get() else {
        return;
    };
    let managed = index.managed_app_ids();
    if managed.is_empty() {
        return;
    }
    let mut app_ids = Vec::new();
    let mut rest = command_text.as_str();
    while let Some(pos) = rest.find("AppId=") {
        let after = &rest[pos + "AppId=".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = digits.parse::<u32>() {
            if id > 0 {
                app_ids.push(id);
            }
        }
        rest = after;
    }
    app_ids.sort_unstable();
    app_ids.dedup();
    if app_ids.is_empty() {
        return;
    }
    let steam_dir = std::env::var_os("FREEBOOTER_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_steam_dir().ok());
    let Some(steam_dir) = steam_dir else {
        return;
    };
    for app_id in app_ids {
        if !managed.contains(&app_id) {
            continue;
        }
        if !steamstub::app_fully_installed(&steam_dir, app_id) {
            continue;
        }
        let report = steamstub::scan_app(&steam_dir, app_id);
        write_event(&serde_json::json!({
            "event": "freebooter_steamstub_scan",
            "trigger": "launch",
            "app_id": report.app_id,
            "install_dir": report.install_dir,
            "seen": report.seen,
            "unpacked": report.unpacked,
        }));
    }
}

fn sorted_unique(values: &[u32]) -> Vec<u32> {
    let mut values = values.to_vec();
    values.sort_unstable();
    values.dedup();
    values
}

fn persist_depot_keys_event(index: &RuntimeIndex, steam_dir: &Path, trigger: &str) {
    if std::env::var("FREEBOOTER_PERSIST_STEAM").as_deref() == Ok("0") {
        return;
    }
    match steam_persistence::persist_runtime_state(index, steam_dir) {
        Ok(report) => {
            if report.changed() {
                write_event(&serde_json::json!({
                    "event": "freebooter_steam_persistence",
                    "trigger": trigger,
                    "steam_dir": steam_dir,
                    "depot_keys_added": report.depot_keys_added,
                    "depot_keys_updated": report.depot_keys_updated,
                    "compat_added": report.compat_added,
                    "compat_updated": report.compat_updated,
                    "platform_added": report.platform_added,
                    "platform_updated": report.platform_updated,
                    "managed_app_ids": index.managed_app_ids(),
                }));
            }
        }
        Err(err) => {
            write_event(&serde_json::json!({
                "event": "freebooter_steam_persistence_error",
                "trigger": trigger,
                "steam_dir": steam_dir,
                "error": err.to_string(),
            }));
        }
    }
}

fn write_event(event: &serde_json::Value) {
    let lock = EVENT_LOG_LOCK.get_or_init(|| Mutex::new(()));
    let Ok(_guard) = lock.lock() else {
        return;
    };
    let path = event_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let mut line = event.to_string();
        line.push('\n');
        let _ = file.write_all(line.as_bytes());
    }
}

fn event_log_path() -> PathBuf {
    std::env::var_os("FREEBOOTER_EVENT_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let state_home = std::env::var_os("XDG_STATE_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
                });
            state_home
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("steam-freebooter")
                .join("events.jsonl")
        })
}

fn proc_self_comm() -> String {
    std::fs::read_to_string("/proc/self/comm")
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn clear_process_ld_preload() {
    unsafe {
        unsafe_clear_env_key(b"LD_PRELOAD=");
    }
}

unsafe fn unsafe_clear_env_key(prefix: &[u8]) {
    extern "C" {
        static mut environ: *mut *mut c_char;
    }

    if environ.is_null() {
        return;
    }

    let mut read = environ;
    let mut write = environ;
    while !(*read).is_null() {
        if !env_entry_starts_with(*read, prefix) {
            if write != read {
                *write = *read;
            }
            write = write.add(1);
        }
        read = read.add(1);
    }
    *write = ptr::null_mut();
}

unsafe fn env_entry_starts_with(entry: *const c_char, prefix: &[u8]) -> bool {
    if entry.is_null() {
        return false;
    }
    for (offset, expected) in prefix.iter().enumerate() {
        if *(entry.add(offset)) as u8 != *expected {
            return false;
        }
    }
    true
}

unsafe fn process_exec(
    filename: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    mut on_next: impl FnMut(*const c_char, *const *const c_char, *const *const c_char) -> c_int,
) -> c_int {
    let path = cstr_to_string(filename);
    let args = cstr_array_to_vec(argv);
    let env = cstr_array_to_vec(envp);
    let ChildLaunchRewrite {
        args: next_args,
        env: next_env,
    } = rewrite_child_launch(path.as_deref(), &args, &env);

    let argv_storage;
    let argv_ptr = if let Some(args) = next_args.as_ref() {
        argv_storage = CStringArray::new(args);
        argv_storage.as_exec_ptr()
    } else {
        argv
    };

    let env_storage;
    let envp_ptr = if let Some(env) = next_env.as_ref() {
        env_storage = CStringArray::new(env);
        env_storage.as_exec_ptr()
    } else {
        envp
    };

    on_next(filename, argv_ptr, envp_ptr)
}

unsafe fn process_spawn(
    pid: *mut libc::pid_t,
    path_or_file: *const c_char,
    file_actions: *const libc::posix_spawn_file_actions_t,
    attrp: *const libc::posix_spawnattr_t,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
    mut on_next: impl FnMut(
        *mut libc::pid_t,
        *const c_char,
        *const libc::posix_spawn_file_actions_t,
        *const libc::posix_spawnattr_t,
        *const *mut c_char,
        *const *mut c_char,
    ) -> c_int,
) -> c_int {
    let path = cstr_to_string(path_or_file);
    let args = cstr_mut_array_to_vec(argv);
    let env = cstr_mut_array_to_vec(envp);
    let ChildLaunchRewrite {
        args: next_args,
        env: next_env,
    } = rewrite_child_launch(path.as_deref(), &args, &env);

    let argv_storage;
    let argv_ptr = if let Some(args) = next_args.as_ref() {
        argv_storage = CStringArray::new(args);
        argv_storage.as_spawn_ptr()
    } else {
        argv
    };

    let env_storage;
    let envp_ptr = if let Some(env) = next_env.as_ref() {
        env_storage = CStringArray::new(env);
        env_storage.as_spawn_ptr()
    } else {
        envp
    };

    on_next(pid, path_or_file, file_actions, attrp, argv_ptr, envp_ptr)
}

/// Execve interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// `filename`, `argv`, and `envp` must be valid NUL-terminated C strings and
/// pointer arrays for the duration of the call, following the POSIX contract.
#[no_mangle]
pub unsafe extern "C" fn execve(
    filename: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    let Some(next) = real_execve() else {
        return -1;
    };
    process_exec(filename, argv, envp, |f, a, e| next(f, a, e))
}

/// Execv interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// `filename` must be a valid NUL-terminated C string and `argv` a valid
/// NULL-terminated pointer array for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn execv(filename: *const c_char, argv: *const *const c_char) -> c_int {
    extern "C" {
        static mut environ: *const *const c_char;
    }
    let envp = environ;
    process_exec(filename, argv, envp, |f, a, e| {
        let Some(next) = real_execve() else {
            return -1;
        };
        next(f, a, e)
    })
}

/// Execvp interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// `filename` must be a valid NUL-terminated C string and `argv` a valid
/// NULL-terminated pointer array for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn execvp(filename: *const c_char, argv: *const *const c_char) -> c_int {
    extern "C" {
        static mut environ: *const *const c_char;
    }
    let envp = environ;
    process_exec(filename, argv, envp, |f, a, e| {
        if let Some(next_vpe) = real_execvpe() {
            next_vpe(f, a, e)
        } else {
            let Some(next_vp) = real_execvp() else {
                return -1;
            };
            let old_env = environ;
            environ = e;
            let ret = next_vp(f, a);
            environ = old_env;
            ret
        }
    })
}

/// Execvpe interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// `filename`, `argv`, and `envp` must be valid NUL-terminated C strings and
/// pointer arrays for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn execvpe(
    filename: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    let Some(next) = real_execvpe() else {
        return -1;
    };
    process_exec(filename, argv, envp, |f, a, e| next(f, a, e))
}

/// Posix_spawn interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// All pointer arguments must satisfy the POSIX `posix_spawn` contract for the
/// duration of the call.
#[no_mangle]
pub unsafe extern "C" fn posix_spawn(
    pid: *mut libc::pid_t,
    path: *const c_char,
    file_actions: *const libc::posix_spawn_file_actions_t,
    attrp: *const libc::posix_spawnattr_t,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> c_int {
    let Some(next) = real_posix_spawn() else {
        return libc::ENOSYS;
    };
    process_spawn(
        pid,
        path,
        file_actions,
        attrp,
        argv,
        envp,
        |p, f, fa, a, av, e| next(p, f, fa, a, av, e),
    )
}

/// Posix_spawnp interceptor used to rewrite managed-game launches.
///
/// # Safety
///
/// All pointer arguments must satisfy the POSIX `posix_spawnp` contract for the
/// duration of the call.
#[no_mangle]
pub unsafe extern "C" fn posix_spawnp(
    pid: *mut libc::pid_t,
    file: *const c_char,
    file_actions: *const libc::posix_spawn_file_actions_t,
    attrp: *const libc::posix_spawnattr_t,
    argv: *const *mut c_char,
    envp: *const *mut c_char,
) -> c_int {
    let Some(next) = real_posix_spawnp() else {
        return libc::ENOSYS;
    };
    process_spawn(
        pid,
        file,
        file_actions,
        attrp,
        argv,
        envp,
        |p, f, fa, a, av, e| next(p, f, fa, a, av, e),
    )
}

fn real_execve() -> Option<ExecveFn> {
    let addr = *EXECVE_NEXT.get_or_init(|| unsafe {
        let symbol = CString::new("execve").expect("static symbol has no nul");
        libc::dlsym(libc::RTLD_NEXT, symbol.as_ptr()) as usize
    });
    if addr == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, ExecveFn>(addr) })
    }
}

fn real_execvp() -> Option<ExecvpFn> {
    let addr = *EXECVP_NEXT.get_or_init(|| unsafe {
        let symbol = CString::new("execvp").expect("static symbol has no nul");
        libc::dlsym(libc::RTLD_NEXT, symbol.as_ptr()) as usize
    });
    if addr == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, ExecvpFn>(addr) })
    }
}

fn real_execvpe() -> Option<ExecvpeFn> {
    let addr = *EXECVPE_NEXT.get_or_init(|| unsafe {
        let symbol = CString::new("execvpe").expect("static symbol has no nul");
        libc::dlsym(libc::RTLD_NEXT, symbol.as_ptr()) as usize
    });
    if addr == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, ExecvpeFn>(addr) })
    }
}

fn real_posix_spawn() -> Option<PosixSpawnFn> {
    let addr = *POSIX_SPAWN_NEXT.get_or_init(|| unsafe {
        let symbol = CString::new("posix_spawn").expect("static symbol has no nul");
        libc::dlsym(libc::RTLD_NEXT, symbol.as_ptr()) as usize
    });
    if addr == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, PosixSpawnFn>(addr) })
    }
}

fn real_posix_spawnp() -> Option<PosixSpawnFn> {
    let addr = *POSIX_SPAWNP_NEXT.get_or_init(|| unsafe {
        let symbol = CString::new("posix_spawnp").expect("static symbol has no nul");
        libc::dlsym(libc::RTLD_NEXT, symbol.as_ptr()) as usize
    });
    if addr == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, PosixSpawnFn>(addr) })
    }
}

fn cstr_to_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_str()
            .ok()
            .map(str::to_owned)
    }
}

fn cstr_array_to_vec(mut ptr: *const *const c_char) -> Vec<String> {
    let mut out = Vec::new();
    if ptr.is_null() {
        return out;
    }

    unsafe {
        while !(*ptr).is_null() {
            if let Ok(s) = CStr::from_ptr(*ptr).to_str() {
                out.push(s.to_string());
            }
            ptr = ptr.add(1);
        }
    }
    out
}

fn cstr_mut_array_to_vec(ptr: *const *mut c_char) -> Vec<String> {
    cstr_array_to_vec(ptr as *const *const c_char)
}

struct CStringArray {
    _strings: Vec<CString>,
    ptrs: Vec<*mut c_char>,
}

impl CStringArray {
    fn new(values: &[String]) -> Self {
        let strings = values
            .iter()
            .filter_map(|value| CString::new(value.as_str()).ok())
            .collect::<Vec<_>>();
        let mut ptrs = strings
            .iter()
            .map(|value| value.as_ptr() as *mut c_char)
            .collect::<Vec<_>>();
        ptrs.push(ptr::null_mut());
        Self {
            _strings: strings,
            ptrs,
        }
    }

    fn as_exec_ptr(&self) -> *const *const c_char {
        self.ptrs.as_ptr() as *const *const c_char
    }

    fn as_spawn_ptr(&self) -> *const *mut c_char {
        self.ptrs.as_ptr()
    }
}

struct ChildLaunchRewrite {
    args: Option<Vec<String>>,
    env: Option<Vec<String>>,
}

/// Ensure a managed game launches with the Proton tool recorded in
/// `config.vdf`. Steam caches CompatToolMapping in memory and ignores mappings
/// written by the injector while Steam is already running; rewriting the
/// launch-client command/env makes the mapped tool effective immediately
/// without a Steam restart. Existing user choices in config.vdf win.
type CompatToolRewrite = (Vec<String>, Vec<String>, u32, String, String);

fn rewrite_compat_tool_for_launch(args: &[String], env: &[String]) -> Option<CompatToolRewrite> {
    let command_text = args.join(" ");
    if !command_text.contains("SteamLaunch") {
        return None;
    }
    let index = INDEX.get()?;
    let managed = index.managed_app_ids();
    if managed.is_empty() {
        return None;
    }
    let app_id = parse_launch_app_id(&command_text, env)?;
    if !managed.contains(&app_id) {
        return None;
    }
    let steam_dir = std::env::var_os("FREEBOOTER_STEAM_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_steam_dir().ok())?;
    let config_text = std::fs::read_to_string(steam_dir.join("config").join("config.vdf")).ok()?;
    let desired_name = steam_persistence::desired_compat_tool_for_app(&config_text, app_id)?;
    let desired_dir = resolve_compat_tool_dir(&steam_dir, &desired_name)?;
    let desired = desired_dir.to_string_lossy().to_string();
    let candidates = installed_compat_tool_dirs(&steam_dir);
    let mut old = None;
    'outer: for dir in &candidates {
        if *dir == desired_dir {
            continue;
        }
        let text = dir.to_string_lossy();
        if command_text.contains(text.as_ref()) {
            old = Some(dir.clone());
            break;
        }
        for entry in env {
            if entry.starts_with("STEAM_COMPAT_TOOL_PATHS=") && entry.contains(text.as_ref()) {
                old = Some(dir.clone());
                break 'outer;
            }
        }
    }
    let old_dir = old?;
    let old = old_dir.to_string_lossy().to_string();
    if old == desired {
        return None;
    }
    let new_args: Vec<String> = args.iter().map(|arg| arg.replace(&old, &desired)).collect();
    let new_env: Vec<String> = env
        .iter()
        .map(|entry| entry.replace(&old, &desired))
        .collect();
    if new_args == args && new_env == env {
        return None;
    }
    Some((new_args, new_env, app_id, old, desired))
}

fn parse_launch_app_id(command_text: &str, env: &[String]) -> Option<u32> {
    let mut rest = command_text;
    while let Some(pos) = rest.find("AppId=") {
        let after = &rest[pos + "AppId=".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = digits.parse::<u32>() {
            if id > 0 {
                return Some(id);
            }
        }
        rest = after;
    }
    env.iter().find_map(|entry| {
        entry
            .strip_prefix("STEAM_COMPAT_APP_ID=")
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|id| *id > 0)
    })
}

fn installed_compat_tool_dirs(steam_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut push = |dir: PathBuf| {
        if dir.join("proton").is_file() && !out.contains(&dir) {
            out.push(dir);
        }
    };
    let mut tool_roots = vec![
        steam_dir.join("compatibilitytools.d"),
        PathBuf::from("/usr/share/steam/compatibilitytools.d"),
        PathBuf::from("/usr/local/share/steam/compatibilitytools.d"),
    ];
    if let Ok(steam_real) = std::fs::canonicalize(steam_dir) {
        let alt = steam_real.join("compatibilitytools.d");
        if !tool_roots.contains(&alt) {
            tool_roots.push(alt);
        }
    }
    for root in tool_roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            dirs.sort();
            for dir in dirs {
                push(dir);
            }
        }
    }
    for root in steamstub::library_roots(steam_dir) {
        if let Ok(entries) = std::fs::read_dir(root.join("steamapps").join("common")) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            dirs.sort();
            for dir in dirs {
                push(dir);
            }
        }
    }
    out
}

fn resolve_compat_tool_dir(steam_dir: &Path, tool_name: &str) -> Option<PathBuf> {
    let dirs = installed_compat_tool_dirs(steam_dir);
    for dir in &dirs {
        if dir.file_name().and_then(|name| name.to_str()) == Some(tool_name) {
            return Some(dir.clone());
        }
        if let Ok(vdf) = std::fs::read_to_string(dir.join("compatibilitytool.vdf")) {
            if vdf.contains(&format!("\"{tool_name}\"")) {
                return Some(dir.clone());
            }
        }
    }
    let target: String = tool_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect();
    for dir in &dirs {
        let Some(name) = dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let normalized: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect();
        if normalized == target {
            return Some(dir.clone());
        }
    }
    None
}

fn rewrite_child_launch(path: Option<&str>, args: &[String], env: &[String]) -> ChildLaunchRewrite {
    maybe_scan_launch_steamstub(args);
    let mut next_args = None;
    let mut next_env = None;
    if is_steam_32_exec(path, args) {
        if let Ok(preload32) = std::env::var("SF_INJECTOR_PRELOAD_32") {
            next_env = Some(upsert_env(env.to_vec(), "LD_PRELOAD", &preload32));
        }
    } else if is_steamrt_container_exec(path, args) {
        if let Ok(preload64) = std::env::var("SF_INJECTOR_PRELOAD_64") {
            next_env = Some(upsert_env(env.to_vec(), "LD_PRELOAD", &preload64));
            write_event(&serde_json::json!({
                "event": "freebooter_container_preload_injected",
                "preload": preload64,
            }));
        }
    } else if is_steamrt_client_exec(path, args) {
        if let Ok(preload64) = std::env::var("SF_INJECTOR_PRELOAD_64") {
            next_env = Some(upsert_env(env.to_vec(), "LD_PRELOAD", &preload64));
            write_event(&serde_json::json!({
                "event": "freebooter_self_exec_preload_injected",
                "preload": preload64,
            }));
        }
    } else {
        let working_dir = launch_working_dir(path, args, env);
        let spawned_real = SPAWNED_REAL_APP_ID.load(Ordering::Acquire);
        if let Some((app_id, epic_forced)) =
            resolve_launch_context(args, env, working_dir.as_deref(), path, spawned_real)
        {
            let mut scan_roots: Vec<PathBuf> = Vec::new();
            if let Some(dir) = working_dir.as_ref() {
                scan_roots.push(dir.clone());
            }
            if let Some(steam_dir) = hook_steam_dir() {
                if let Some(dir) = steamstub::app_install_dir(&steam_dir, app_id) {
                    if !scan_roots.contains(&dir) {
                        scan_roots.push(dir);
                    }
                }
            }
            let eos_dll = scan_roots.iter().find_map(|root| find_eos_sdk_dll(root));
            let spawned_match =
                spawned_real != 0 && spawned_real != SPACEWAR_APP_ID && spawned_real == app_id;
            let spacewar_launch = spawned_match || env_mentions_spacewar(env);
            let apply_epic = eos_dll.is_some() || epic_forced;
            if spacewar_launch || apply_epic {
                let mut plan_env = env.to_vec();
                let (rewritten, mut changed) =
                    rewrite_spacewar_compat_env(plan_env, app_id, apply_epic);
                plan_env = rewritten;
                if apply_epic && eos_dll.is_some() {
                    for (key, value) in EOS_LAUNCH_ENV {
                        changed |= upsert_env_changed(&mut plan_env, key, value);
                    }
                    changed |= upsert_env_changed(
                        &mut plan_env,
                        "SF_EPIC_FIX_APP_ID",
                        &app_id.to_string(),
                    );
                    if let Ok(config_dir) = config::config_dir() {
                        let log_path = config_dir
                            .join("epic_fix")
                            .join(format!("eos-{app_id}.log"));
                        changed |= upsert_env_changed(
                            &mut plan_env,
                            "SF_EOS_PROXY_LOG",
                            &log_path.to_string_lossy(),
                        );
                    }
                }
                if spacewar_launch && !apply_epic {
                    // Steam normally writes 480 identity vars after SpawnProcess
                    // rewrites the CGameID. Native Linux launches can omit some
                    // vars, so fill only missing keys without overriding Steam.
                    let spacewar_id = SPACEWAR_APP_ID.to_string();
                    for key in ["SteamAppId", "SteamGameId", "SteamOverlayGameId"] {
                        if !env_has_key(&plan_env, key) {
                            changed |= upsert_env_changed(&mut plan_env, key, &spacewar_id);
                        }
                    }
                    if env_has_key(&plan_env, "STEAM_COMPAT_DATA_PATH")
                        && !env_has_key(&plan_env, "STEAM_COMPAT_APP_ID")
                    {
                        changed |=
                            upsert_env_changed(&mut plan_env, "STEAM_COMPAT_APP_ID", &spacewar_id);
                    }
                }
                if spawned_match {
                    let _ = SPAWNED_REAL_APP_ID.compare_exchange(
                        spawned_real,
                        0,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    );
                }
                if changed {
                    write_event(&serde_json::json!({
                        "event": "freebooter_launch_fix_applied",
                        "app_id": app_id,
                        "spacewar": spacewar_launch,
                        "epic": apply_epic,
                        "native_linux": !env_has_key(env, "STEAM_COMPAT_DATA_PATH"),
                        "spawned_real_app_id": spawned_match.then_some(spawned_real),
                        "automatic": true,
                        "eos_dll": eos_dll,
                    }));
                    next_env = Some(plan_env);
                }
            } else if spawned_match {
                let _ = SPAWNED_REAL_APP_ID.compare_exchange(
                    spawned_real,
                    0,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        }
    }

    if let Some((new_args, new_env, app_id, from_tool, to_tool)) =
        rewrite_compat_tool_for_launch(args, env)
    {
        write_event(&serde_json::json!({
            "event": "freebooter_compat_tool_rewritten",
            "app_id": app_id,
            "from": from_tool,
            "to": to_tool,
        }));
        next_args = Some(new_args);
        next_env = Some(new_env);
    }

    // Propagate the 64-bit injector into Proton/Wine game processes so EOS
    // hooks can be installed in the process that maps EOSSDK-Win64-Shipping.dll.
    let effective_env = next_env.clone().unwrap_or_else(|| env.to_vec());
    if env_has_key(&effective_env, "SF_EPIC_FIX_APP_ID")
        && env_has_key(&effective_env, "SF_EOS_HAS_DLL")
    {
        if let Ok(preload64) = std::env::var("SF_INJECTOR_PRELOAD_64") {
            let mut propagated = effective_env;
            propagated = prepend_ld_preload(propagated, &preload64);
            next_env = Some(propagated);
        }
    }

    ChildLaunchRewrite {
        args: next_args,
        env: next_env,
    }
}

fn is_steamrt_client_exec(path: Option<&str>, args: &[String]) -> bool {
    let matches = |value: &str| value.ends_with("/steamrt64/steam") || value == "steamrt64/steam";
    path.is_some_and(matches) || args.first().is_some_and(|arg| matches(arg))
}

fn app_id_from_args(args: &[String]) -> Option<u32> {
    for arg in args {
        for prefix in ["AppId=", "appid=", "steam://run/"] {
            if let Some(rest) = arg.strip_prefix(prefix) {
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(id) = digits.parse::<u32>() {
                    if id != 0 && id != 480 {
                        return Some(id);
                    }
                }
            }
        }
        if let Some(pos) = arg.find("AppId=") {
            let rest = &arg[pos + "AppId=".len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(id) = digits.parse::<u32>() {
                if id != 0 && id != 480 {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn env_real_app_id(env: &[String]) -> Option<u32> {
    for key in STEAM_IDENTITY_KEYS {
        let prefix = format!("{key}=");
        if let Some(entry) = env.iter().find(|entry| entry.starts_with(&prefix)) {
            if let Ok(id) = entry[prefix.len()..].trim().parse::<u32>() {
                if id != 0 && id != 480 {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn resolve_launch_context(
    args: &[String],
    env: &[String],
    working_dir: Option<&Path>,
    path: Option<&str>,
    spawned_real: u32,
) -> Option<(u32, bool)> {
    let config_path = config::default_config_path().ok()?;
    let cfg = config::load_or_create(&config_path).ok()?;
    let mut managed: Vec<u32> = cfg.all_app_ids();
    if let Some(index) = INDEX.get() {
        managed.extend(index.managed_app_ids());
    }
    managed.sort_unstable();
    managed.dedup();
    let is_managed = |id: u32| managed.contains(&id);
    let epic_forced = |id: u32| {
        cfg.entries.iter().any(|entry| match entry {
            config::Entry::Steam(entry) => entry.id == id && entry.epic_fix,
        })
    };
    if let Some(id) = app_id_from_args(args).or_else(|| env_real_app_id(env)) {
        if is_managed(id) {
            return Some((id, epic_forced(id)));
        }
    }
    if spawned_real != 0 && spawned_real != SPACEWAR_APP_ID && is_managed(spawned_real) {
        let dir = hook_steam_dir()
            .and_then(|steam_dir| steamstub::app_install_dir(&steam_dir, spawned_real));
        let dir_match = dir.as_ref().is_some_and(|dir| {
            let dir_text = dir.to_string_lossy();
            working_dir.is_some_and(|wd| wd.starts_with(dir))
                || path.is_some_and(|p| p.contains(dir_text.as_ref()))
                || args.iter().any(|arg| arg.contains(dir_text.as_ref()))
        });
        // Steam launches Proton through wrappers whose working dir/args may be
        // the compat tool rather than the game folder. In that case the 480
        // identity env still identifies the launch that SpawnProcess rewrote.
        if dir_match || env_mentions_spacewar(env) {
            return Some((spawned_real, epic_forced(spawned_real)));
        }
    }
    if env_mentions_spacewar(env) {
        let flagged: Vec<u32> = cfg
            .entries
            .iter()
            .filter_map(|entry| match entry {
                config::Entry::Steam(entry) if entry.epic_fix || entry.spacewar_fix => {
                    Some(entry.id)
                }
                _ => None,
            })
            .collect();
        if flagged.len() == 1 {
            let id = flagged[0];
            return Some((id, epic_forced(id)));
        }
        let steam_dir = hook_steam_dir()?;
        let mut matches = Vec::new();
        for id in &managed {
            if let Some(dir) = steamstub::app_install_dir(&steam_dir, *id) {
                if let Some(wd) = working_dir {
                    if wd.starts_with(&dir) {
                        matches.push(*id);
                    }
                }
                if matches.is_empty()
                    && args
                        .iter()
                        .any(|arg| arg.contains(&dir.to_string_lossy().to_string()))
                {
                    matches.push(*id);
                }
            }
        }
        if matches.len() == 1 {
            let id = matches[0];
            return Some((id, epic_forced(id)));
        }
        if !flagged.is_empty() || !managed.is_empty() {
            write_event(&serde_json::json!({
                "event": "freebooter_launch_fix_ambiguous",
                "reason": "could not resolve real app id for spacewar launch",
            }));
        }
    }
    None
}

fn upsert_env_changed(env: &mut Vec<String>, key: &str, value: &str) -> bool {
    let prefix = format!("{key}=");
    let item = format!("{key}={value}");
    if let Some(existing) = env.iter_mut().find(|entry| entry.starts_with(&prefix)) {
        if *existing != item {
            *existing = item;
            return true;
        }
        return false;
    }
    env.push(item);
    true
}

fn env_has_key(env: &[String], key: &str) -> bool {
    let prefix = format!("{key}=");
    env.iter().any(|entry| entry.starts_with(&prefix))
}

fn prepend_ld_preload(mut env: Vec<String>, path: &str) -> Vec<String> {
    if path.trim().is_empty() {
        return env;
    }
    let existing = env
        .iter()
        .find_map(|entry| entry.strip_prefix("LD_PRELOAD="))
        .unwrap_or_default();
    let mut parts = vec![path.to_string()];
    parts.extend(
        existing
            .split(':')
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != path)
            .map(str::to_string),
    );
    let value = parts.join(":");
    let _ = upsert_env_changed(&mut env, "LD_PRELOAD", &value);
    env
}

fn is_steamrt_container_exec(path: Option<&str>, args: &[String]) -> bool {
    let matches = |value: &str| {
        value.ends_with("/pv-run.sh")
            || value == "pv-run.sh"
            || value.ends_with("/srt-client-container")
            || value == "srt-client-container"
    };
    path.is_some_and(matches) || args.first().is_some_and(|arg| matches(arg))
}

fn is_steam_32_exec(path: Option<&str>, args: &[String]) -> bool {
    path.is_some_and(|path| path.contains("/ubuntu12_32/steam"))
        || args
            .first()
            .is_some_and(|arg| arg.contains("/ubuntu12_32/steam"))
}

fn env_mentions_spacewar(env: &[String]) -> bool {
    env.iter().any(|entry| {
        entry
            .strip_prefix("STEAM_COMPAT_DATA_PATH=")
            .is_some_and(path_ends_with_spacewar)
            || STEAM_IDENTITY_KEYS
                .iter()
                .any(|key| entry == &format!("{key}=480"))
    })
}

fn path_ends_with_spacewar(value: &str) -> bool {
    let value = value.trim_end_matches(['/', '\\']);
    value.ends_with("/480") || value.ends_with("\\480")
}

fn launch_working_dir(path: Option<&str>, args: &[String], env: &[String]) -> Option<PathBuf> {
    path.and_then(parent_dir)
        .or_else(|| args.first().and_then(|arg| parent_dir(arg)))
        .or_else(|| {
            env.iter()
                .find_map(|entry| entry.strip_prefix("PWD=").map(PathBuf::from))
        })
}

fn parent_dir(path: &str) -> Option<PathBuf> {
    Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

fn upsert_env(mut env: Vec<String>, key: &str, value: &str) -> Vec<String> {
    let prefix = format!("{key}=");
    let item = format!("{key}={value}");
    if let Some(existing) = env.iter_mut().find(|entry| entry.starts_with(&prefix)) {
        *existing = item;
    } else {
        env.push(item);
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CONFIG_ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn steam_32_launch_restores_preload_from_helper_env() {
        std::env::set_var("SF_INJECTOR_PRELOAD_32", "/opt/freebooter/lib32.so");
        let args = vec![
            "/home/user/.local/share/Steam/ubuntu12_32/steam".to_string(),
            "-silent".to_string(),
        ];
        let env = vec!["PATH=/usr/bin".to_string()];

        let rewrite = rewrite_child_launch(None, &args, &env);

        assert_eq!(
            rewrite.env,
            Some(vec![
                "PATH=/usr/bin".to_string(),
                "LD_PRELOAD=/opt/freebooter/lib32.so".to_string(),
            ])
        );
        std::env::remove_var("SF_INJECTOR_PRELOAD_32");
    }

    #[test]
    fn launch_fix_rewrites_configured_spacewar_env() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("spacewar");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 4704690
  spacewar_fix: true
Settings: {}
"#,
        );
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        let env = vec![
            "STEAM_COMPAT_APP_ID=480".to_string(),
            "STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/480/".to_string(),
        ];

        let rewrite = rewrite_child_launch(Some("/games/example/game.exe"), &[], &env);

        let env = rewrite
            .env
            .expect("spacewar launch env should be rewritten");
        assert!(env.contains(
            &"STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/4704690/".to_string()
        ));
        assert!(env.contains(&"STEAM_COMPAT_APP_ID=480".to_string()));
        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn launch_fix_rewrites_configured_epic_identity() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("epic");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 4704690
  epic_fix: true
Settings: {}
"#,
        );
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        let env = vec![
            "STEAM_COMPAT_APP_ID=480".to_string(),
            "SteamAppId=480".to_string(),
        ];

        let rewrite = rewrite_child_launch(Some("/games/example/game.exe"), &[], &env);

        let env = rewrite.env.expect("epic launch env should be rewritten");
        assert!(env.contains(&"STEAM_COMPAT_APP_ID=4704690".to_string()));
        assert!(env.contains(&"SteamAppId=4704690".to_string()));
        assert!(env.contains(&"SteamGameId=4704690".to_string()));
        assert!(!env.iter().any(|entry| entry == "SF_EOS_HAS_DLL=1"));
        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn launch_fix_skips_ambiguous_config() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("ambiguous");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 1
  spacewar_fix: true
- kind: steam
  id: 2
  epic_fix: true
Settings: {}
"#,
        );
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        let env = vec!["STEAM_COMPAT_APP_ID=480".to_string()];

        let rewrite = rewrite_child_launch(Some("/games/example/game.exe"), &[], &env);

        assert!(rewrite.env.is_none());
        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn launch_fix_auto_detects_eos_dll_without_flag() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("auto-eos");
        write_test_config(
            &dir,
            "Entries:\n- kind: steam\n  id: 4704690\nSettings: {}\n",
        );
        let game = dir.join("game");
        std::fs::create_dir_all(game.join("Engine/Binaries/Win64")).unwrap();
        std::fs::write(
            game.join("Engine/Binaries/Win64/EOSSDK-Win64-Shipping.dll"),
            [],
        )
        .unwrap();
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        std::env::set_var("FREEBOOTER_STEAM_DIR", &dir);
        std::env::set_var("SF_INJECTOR_PRELOAD_64", "/opt/vigilante/lib64.so");
        let path = game.join("Game.exe").to_string_lossy().to_string();
        let args = vec!["Game.exe".to_string(), "AppId=4704690".to_string()];
        let env = vec!["PATH=/usr/bin".to_string()];
        let rewrite = rewrite_child_launch(Some(&path), &args, &env);
        let env = rewrite.env.expect("auto EOS launch should rewrite env");
        assert!(env.iter().any(|e| e == "SF_EOS_HAS_DLL=1"));
        assert!(env.iter().any(|e| e == "SF_EPIC_FIX_APP_ID=4704690"));
        assert!(env.iter().any(|e| e == "SteamAppId=4704690"));
        assert!(env
            .iter()
            .any(|e| e.starts_with("LD_PRELOAD=") && e.contains("/opt/vigilante/lib64.so")));
        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        std::env::remove_var("FREEBOOTER_STEAM_DIR");
        std::env::remove_var("SF_INJECTOR_PRELOAD_64");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn steam_self_exec_reapplies_preload() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        std::env::set_var("SF_INJECTOR_PRELOAD_64", "/opt/vigilante/lib64.so");
        let args = vec!["/home/user/.local/share/Steam/steamrt64/steam".to_string()];
        let rewrite = rewrite_child_launch(Some(args[0].as_str()), &args, &[]);
        assert_eq!(
            rewrite.env,
            Some(vec!["LD_PRELOAD=/opt/vigilante/lib64.so".to_string()])
        );
        std::env::remove_var("SF_INJECTOR_PRELOAD_64");
    }

    #[test]
    fn hubcap_precache_only_selects_missing_lua_files() {
        let dir = test_config_dir("hubcap-precache");
        let lua_dir = dir.join("lua");
        std::fs::create_dir_all(&lua_dir).unwrap();
        std::fs::write(lua_dir.join("10.lua"), "addappid(10)").unwrap();
        let mut cfg = config::Config::default();
        cfg.add_app(10);
        cfg.add_app(11);

        assert_eq!(hubcap_apps_to_precache(&cfg, &lua_dir), vec![11]);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn hubcap_precache_is_opt_in() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        std::env::remove_var("FREEBOOTER_HUBCAP_PRECACHE");
        assert!(!hubcap_precache_enabled());

        std::env::set_var("FREEBOOTER_HUBCAP_PRECACHE", "0");
        assert!(!hubcap_precache_enabled());

        std::env::set_var("FREEBOOTER_HUBCAP_PRECACHE", "1");
        assert!(hubcap_precache_enabled());

        std::env::remove_var("FREEBOOTER_HUBCAP_PRECACHE");
    }

    #[test]
    fn sorted_unique_sorts_and_deduplicates_app_ids() {
        assert_eq!(sorted_unique(&[3, 1, 3, 2]), vec![1, 2, 3]);
    }

    #[cfg(target_arch = "x86")]
    #[test]
    fn locate_i386_pic_call_detects_eax_short_add() {
        let mut bytes = [0x90u8; 32];
        bytes[0] = 0xe8;
        bytes[5] = 0x05;

        assert_eq!(locate_i386_pic_call(&bytes), Some((0, MOV_EAX_IMM32)));
    }

    #[cfg(target_arch = "x86")]
    #[test]
    fn locate_i386_pic_call_detects_register_add_after_pushes() {
        let mut bytes = [0x90u8; 32];
        bytes[4] = 0xe8;
        bytes[9] = 0x81;
        bytes[10] = 0xc3;

        assert_eq!(locate_i386_pic_call(&bytes), Some((4, MOV_EBX_IMM32)));
    }

    #[test]
    fn lua_detection_is_case_insensitive() {
        assert!(is_lua_file(Path::new("game.lua")));
        assert!(is_lua_file(Path::new("GAME.LUA")));
        assert!(!is_lua_file(Path::new("game.txt")));
    }

    #[test]
    fn changed_lua_paths_include_edits_creates_and_deletes() {
        let unchanged = PathBuf::from("unchanged.lua");
        let edited = PathBuf::from("edited.lua");
        let deleted = PathBuf::from("deleted.lua");
        let created = PathBuf::from("created.lua");
        let t0 = SystemTime::UNIX_EPOCH;
        let t1 = t0 + Duration::from_secs(1);
        let mut before = HashMap::new();
        before.insert(
            unchanged.clone(),
            LuaFingerprint {
                modified: Some(t0),
                len: 1,
            },
        );
        before.insert(
            edited.clone(),
            LuaFingerprint {
                modified: Some(t0),
                len: 1,
            },
        );
        before.insert(
            deleted.clone(),
            LuaFingerprint {
                modified: Some(t0),
                len: 1,
            },
        );
        let mut after = HashMap::new();
        after.insert(
            unchanged,
            LuaFingerprint {
                modified: Some(t0),
                len: 1,
            },
        );
        after.insert(
            edited.clone(),
            LuaFingerprint {
                modified: Some(t1),
                len: 2,
            },
        );
        after.insert(
            created.clone(),
            LuaFingerprint {
                modified: Some(t1),
                len: 1,
            },
        );

        assert_eq!(
            changed_lua_paths(&before, &after),
            vec![created, deleted, edited]
        );
    }

    fn test_config_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("freebooter-injector-{name}-{}", std::process::id()))
    }

    fn write_test_config(dir: &Path, yaml: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("config.yaml"), yaml).unwrap();
    }
    unsafe extern "C" fn mock_spawn_process(
        _this: *mut c_void,
        _binary_path: *const c_char,
        _command_line: *mut c_char,
        _working_dir: *const c_char,
        game_id: *mut u64,
        _steam_app_data: *const c_char,
        un_app_id: u32,
        _un_flags: u32,
        _launch_source: u32,
        _un_unknown: u32,
        _out_error_code: *mut u32,
    ) -> c_int {
        MOCK_SPAWN_GAME_ID.store(
            if game_id.is_null() { 0 } else { *game_id },
            Ordering::Release,
        );
        MOCK_SPAWN_APP_ID.store(un_app_id, Ordering::Release);
        MOCK_SPAWN_CALLS.fetch_add(1, Ordering::AcqRel);
        0
    }

    static MOCK_SPAWN_GAME_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static MOCK_SPAWN_APP_ID: AtomicU32 = AtomicU32::new(0);
    static MOCK_SPAWN_CALLS: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn spawn_process_hook_rewrites_configured_app_to_480() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("spawn-hook");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 4704690
  spacewar_fix: true
Settings: {}
"#,
        );
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        let _ = SPAWN_PROCESS_TRAMP.set(mock_spawn_process as *const () as usize);
        MOCK_SPAWN_CALLS.store(0, Ordering::Release);
        SPAWNED_REAL_APP_ID.store(0, Ordering::Release);

        let raw = (0x04u64 << 24) | 4704690;
        let mut game_id = raw;
        unsafe {
            hk_spawn_process(
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                &mut game_id,
                std::ptr::null(),
                4704690,
                0,
                0,
                0,
                std::ptr::null_mut(),
            );
        }
        assert_eq!(MOCK_SPAWN_CALLS.load(Ordering::Acquire), 1);
        assert_eq!(game_id, (raw & !0x00FF_FFFF) | 480);
        assert_eq!(MOCK_SPAWN_GAME_ID.load(Ordering::Acquire), game_id);
        assert_eq!(MOCK_SPAWN_APP_ID.load(Ordering::Acquire), 480);
        assert_eq!(SPAWNED_REAL_APP_ID.load(Ordering::Acquire), 4704690);

        // 480 is never rewritten back to a real app ID.
        let mut already = 480u64;
        unsafe {
            hk_spawn_process(
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                &mut already,
                std::ptr::null(),
                480,
                0,
                0,
                0,
                std::ptr::null_mut(),
            );
        }
        assert_eq!(already, 480);
        assert_eq!(MOCK_SPAWN_APP_ID.load(Ordering::Acquire), 480);
        assert_eq!(SPAWNED_REAL_APP_ID.load(Ordering::Acquire), 0);

        // Unconfigured apps pass through untouched.
        let mut other = 12345u64;
        unsafe {
            hk_spawn_process(
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                &mut other,
                std::ptr::null(),
                12345,
                0,
                0,
                0,
                std::ptr::null_mut(),
            );
        }
        assert_eq!(other, 12345);
        assert_eq!(MOCK_SPAWN_APP_ID.load(Ordering::Acquire), 12345);
        assert_eq!(SPAWNED_REAL_APP_ID.load(Ordering::Acquire), 0);

        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn spawned_spacewar_native_linux_launch_fills_missing_identity_env() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("native-spacewar");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 4704690
  spacewar_fix: true
Settings: {}
"#,
        );
        let steam = dir.join("steam");
        let game = steam.join("steamapps/common/NativeGame");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(
            steam.join("steamapps/appmanifest_4704690.acf"),
            "\"AppState\"\n{\n\t\"installdir\"\t\t\"NativeGame\"\n}",
        )
        .unwrap();
        let exe = game.join("NativeGame");
        std::fs::write(&exe, []).unwrap();
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        std::env::set_var("FREEBOOTER_STEAM_DIR", &steam);
        std::env::remove_var("SF_INJECTOR_PRELOAD_64");
        SPAWNED_REAL_APP_ID.store(4704690, Ordering::Release);

        let path = exe.to_string_lossy().to_string();
        let env = vec!["PATH=/usr/bin".to_string(), "HOME=/home/u".to_string()];
        let rewrite = rewrite_child_launch(Some(&path), &[], &env);
        let env = rewrite.env.expect("native Spacewar env should be adjusted");
        assert!(env.contains(&"SteamAppId=480".to_string()));
        assert!(env.contains(&"SteamGameId=480".to_string()));
        assert!(env.contains(&"SteamOverlayGameId=480".to_string()));
        assert!(!env.iter().any(|e| e.starts_with("STEAM_COMPAT_APP_ID=")));
        assert!(!env.iter().any(|e| e.starts_with("SF_EOS_HAS_DLL=")));
        assert_eq!(SPAWNED_REAL_APP_ID.load(Ordering::Acquire), 0);

        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        std::env::remove_var("FREEBOOTER_STEAM_DIR");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn spawned_spacewar_proton_eos_launch_restores_real_identity() {
        let _lock = CONFIG_ENV_LOCK.lock().unwrap();
        let dir = test_config_dir("proton-eos-spacewar");
        write_test_config(
            &dir,
            r#"
Entries:
- kind: steam
  id: 4704690
  spacewar_fix: true
  epic_fix: true
Settings: {}
"#,
        );
        let steam = dir.join("steam");
        let game = steam.join("steamapps/common/Meccha");
        std::fs::create_dir_all(game.join("Binaries/Win64")).unwrap();
        std::fs::write(
            steam.join("steamapps/appmanifest_4704690.acf"),
            "\"AppState\"\n{\n\t\"installdir\"\t\t\"Meccha\"\n}",
        )
        .unwrap();
        std::fs::write(game.join("Binaries/Win64/EOSSDK-Win64-Shipping.dll"), []).unwrap();
        std::env::set_var("FREEBOOTER_CONFIG_DIR", &dir);
        std::env::set_var("FREEBOOTER_STEAM_DIR", &steam);
        std::env::set_var("SF_INJECTOR_PRELOAD_64", "/opt/vigilante/lib64.so");
        SPAWNED_REAL_APP_ID.store(4704690, Ordering::Release);

        let path = game.join("Binaries/Win64/Meccha.exe");
        let path = path.to_string_lossy().to_string();
        let env = vec![
            "STEAM_COMPAT_APP_ID=480".to_string(),
            "STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/480/".to_string(),
            "SteamAppId=480".to_string(),
            "SteamGameId=480".to_string(),
            "SteamOverlayGameId=480".to_string(),
        ];
        let rewrite = rewrite_child_launch(Some(&path), &[], &env);
        let env = rewrite
            .env
            .expect("Proton EOS Spacewar env should be rewritten");
        assert_eq!(
            env.iter()
                .find(|e| e.starts_with("STEAM_COMPAT_DATA_PATH="))
                .map(String::as_str),
            Some("STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/4704690/")
        );
        for key in STEAM_IDENTITY_KEYS {
            assert!(
                env.contains(&format!("{key}=4704690")),
                "missing real identity {key}: {env:?}"
            );
        }
        assert!(env.contains(&"SF_EPIC_FIX_APP_ID=4704690".to_string()));
        assert!(env.contains(&"SF_EOS_HAS_DLL=1".to_string()));
        assert!(env
            .iter()
            .any(|e| { e.starts_with("LD_PRELOAD=") && e.contains("/opt/vigilante/lib64.so") }));
        assert_eq!(SPAWNED_REAL_APP_ID.load(Ordering::Acquire), 0);

        std::env::remove_var("FREEBOOTER_CONFIG_DIR");
        std::env::remove_var("FREEBOOTER_STEAM_DIR");
        std::env::remove_var("SF_INJECTOR_PRELOAD_64");
        let _ = std::fs::remove_dir_all(dir);
    }
}
