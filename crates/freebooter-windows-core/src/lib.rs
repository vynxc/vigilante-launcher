//! Vigilante Launcher core DLL for Windows Steam.
//!
//! Loaded by the `hid.dll` proxy only inside `steam.exe`. `DllMain` starts a
//! worker thread; all filesystem, network and hook work happens there, never
//! under the loader lock. Every failure path fails open so Steam still starts.

#![cfg(windows)]

mod detour;
mod hooks;
mod patterns;
mod proto;

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use freebooter_core::config;
use freebooter_core::hot_reload::apply_lua_file_change;
use freebooter_core::hubcapmanifest::{
    HubcapManifestProvider, ReqwestHubcapClient, HUBCAP_BASE_URL,
};
use freebooter_core::steam_persistence;
use freebooter_core::steamstub;
use freebooter_core::RuntimeIndex;

use windows_sys::Win32::Foundation::{HMODULE, TRUE};
use windows_sys::Win32::System::LibraryLoader::{
    DisableThreadLibraryCalls, GetModuleFileNameW, GetModuleHandleW,
};
use windows_sys::Win32::System::Threading::CreateThread;

pub(crate) static INDEX: OnceLock<RuntimeIndex> = OnceLock::new();
static LUA_WATCH_STARTED: AtomicBool = AtomicBool::new(false);
static HUBCAP_PRECACHE_STARTED: AtomicBool = AtomicBool::new(false);
static STEAMSTUB_SWEEP_STARTED: AtomicBool = AtomicBool::new(false);
static EVENT_LOG_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static CORE_INIT_STARTED: AtomicBool = AtomicBool::new(false);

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
        unsafe {
            DisableThreadLibraryCalls(module);
            let _ = CreateThread(
                std::ptr::null(),
                0,
                Some(init_thread),
                module as *const c_void,
                0,
                std::ptr::null_mut(),
            );
        }
    }
    TRUE
}

unsafe extern "system" fn init_thread(module: *mut c_void) -> u32 {
    let _ = std::panic::catch_unwind(|| initialize(module as HMODULE));
    0
}

pub(crate) fn write_event(event: &serde_json::Value) {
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
    config::event_log_path().unwrap_or_else(|_| {
        config::data_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("logs")
            .join("events.jsonl")
    })
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn crash_guard_should_skip() -> bool {
    let Ok(dir) = config::state_dir() else {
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
            "event": "freebooter_windows_crash_guard_active",
            "rapid_starts": rapid_starts,
        }));
        return true;
    }
    let reset_path = path.clone();
    let _ = std::thread::Builder::new()
        .name("vigilante-crash-guard".to_string())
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

fn cleanup_stale_cef_files(steam_dir: &Path) {
    for path in [
        steam_dir.join(".cef-enable-remote-debugging"),
        steam_dir.join("steam").join(".cef-enable-remote-debugging"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if text.trim().is_empty() || text.contains("freebooter") || text.contains("vigilante") {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    if let Ok(data_dir) = config::data_dir() {
        let _ = std::fs::remove_file(data_dir.join("cef-debug-port"));
    }
}

fn module_path(module: HMODULE) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    buf.truncate(len);
    Some(PathBuf::from(std::ffi::OsString::from_wide(&buf)))
}

fn resolve_steam_dir(module: HMODULE) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_STEAM_DIR") {
        return Some(PathBuf::from(dir));
    }
    if let Some(core_path) = module_path(module) {
        if let Some(dir) = core_path.parent() {
            if dir.join("steamclient64.dll").is_file() || dir.join("Steam.exe").is_file() {
                return Some(dir.to_path_buf());
            }
        }
    }
    config::default_steam_dir().ok()
}

fn initialize(module: HMODULE) {
    if CORE_INIT_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    hooks::set_core_module(module);
    let steam_dir = resolve_steam_dir(module);
    if let Some(dir) = steam_dir.as_ref() {
        if std::env::var_os("FREEBOOTER_STEAM_DIR").is_none() {
            std::env::set_var("FREEBOOTER_STEAM_DIR", dir);
        }
    }
    if crash_guard_should_skip() {
        return;
    }
    if let Some(dir) = steam_dir.as_ref() {
        cleanup_stale_cef_files(dir);
    }
    let index = INDEX.get_or_init(RuntimeIndex::new);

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
        Err(err) => config_error = Some(err.to_string()),
    }

    let lua_dir = std::env::var_os("FREEBOOTER_LUA_DIR")
        .map(PathBuf::from)
        .or_else(|| config::default_lua_dir().ok());
    let mut lua_files = 0usize;
    let mut manifest_sizes = 0usize;
    if let Some(lua_dir) = lua_dir.clone() {
        let (files, sizes) = scan_lua_dir(index, &lua_dir, steam_dir.as_deref());
        lua_files = files;
        manifest_sizes = sizes;
        spawn_lua_watcher(index, lua_dir.clone(), steam_dir.clone());
        if let Some(steam_dir) = steam_dir.as_ref() {
            persist_depot_keys_event(index, steam_dir, "startup");
            spawn_steamstub_sweep(index.managed_app_ids(), steam_dir.clone());
        }
        if let (Some(cfg), Some(steam_dir)) = (loaded_config, steam_dir.clone()) {
            spawn_hubcap_precache(index, cfg, lua_dir, steam_dir);
        }
    }

    write_event(&serde_json::json!({
        "event": "freebooter_windows_core_loaded",
        "pid": std::process::id(),
        "steam_dir": steam_dir,
        "config_loaded": config_loaded,
        "config_path": config_path,
        "config_error": config_error,
        "lua_files": lua_files,
        "managed_app_ids": index.managed_app_ids(),
        "manifest_size_count": manifest_sizes,
    }));

    let Some(steam_dir) = steam_dir else {
        write_event(&serde_json::json!({
            "event": "freebooter_windows_hook_error",
            "error": "Steam directory could not be resolved",
        }));
        return;
    };
    let client_name: Vec<u16> = "steamclient64.dll\0".encode_utf16().collect();
    for attempt in 0..2400u32 {
        let handle = unsafe { GetModuleHandleW(client_name.as_ptr()) };
        if !handle.is_null() {
            let base = handle as usize;
            if hooks::install_all(base) {
                write_event(&serde_json::json!({
                    "event": "freebooter_windows_core_ready",
                    "attempt": attempt,
                    "steamclient_base": format!("{base:#x}"),
                    "steam_dir": steam_dir,
                }));
                return;
            }
            if attempt % 4 == 0 {
                write_event(&serde_json::json!({
                    "event": "freebooter_windows_hooks_waiting",
                    "attempt": attempt,
                    "steamclient_base": format!("{base:#x}"),
                }));
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    write_event(&serde_json::json!({
        "event": "freebooter_windows_hook_error",
        "error": "timed out waiting for steamclient64.dll hooks",
    }));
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
            Ok(_) => files += 1,
            Err(err) => write_event(&serde_json::json!({
                "event": "freebooter_lua_parse_error",
                "path": path,
                "error": err.to_string(),
            })),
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
    if LUA_WATCH_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("vigilante-lua-watch".to_string())
        .spawn(move || run_lua_watcher(index, lua_dir, steam_dir));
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
                    hooks::refresh_license_after_lua_change();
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
                    "managed_app_ids": index.managed_app_ids(),
                }));
            }
        }
        Err(err) => write_event(&serde_json::json!({
            "event": "freebooter_steam_persistence_error",
            "trigger": trigger,
            "steam_dir": steam_dir,
            "error": err.to_string(),
        })),
    }
}

fn spawn_steamstub_sweep(app_ids: Vec<u32>, steam_dir: PathBuf) {
    if std::env::var("FREEBOOTER_STEAMSTUB").as_deref() == Ok("0") {
        return;
    }
    if STEAMSTUB_SWEEP_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("vigilante-steamstub".to_string())
        .spawn(move || run_steamstub_watcher(app_ids, steam_dir));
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
    let app_ids: Vec<u32> = cfg
        .all_app_ids()
        .into_iter()
        .filter(|app_id| !lua_dir.join(format!("{app_id}.lua")).exists())
        .collect();
    if app_ids.is_empty() || HUBCAP_PRECACHE_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("vigilante-hubcap".to_string())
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
                        }));
                        persist_depot_keys_event(index, &steam_dir, "hubcap_precache");
                        scan_steamstub_apps("hubcap_precache", &[report.app_id], &steam_dir);
                    }
                    Err(err) => write_event(&serde_json::json!({
                        "event": "freebooter_hubcap_precache_error",
                        "app_id": app_id,
                        "error": err.to_string(),
                    })),
                }
            }
        });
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
