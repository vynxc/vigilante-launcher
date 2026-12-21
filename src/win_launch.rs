//! Pure Windows launch-fix planning shared by the client hooks and tests.
//!
//! Windows has no Proton compatibility prefix, so `spacewar_fix` works the
//! same way as the native Linux core's `CUser::SpawnProcess` hook: the real
//! app ID is rewritten to Spacewar (480) before Steam spawns the process so
//! the game's Steamworks pipe uses Spacewar for multiplayer. When an EOS SDK
//! DLL is present the real app ID is restored in the child environment and the
//! EOS in-memory hook DLL is injected into the game process.

use std::path::{Path, PathBuf};

use crate::config::{Config, Entry};

pub const SPACEWAR_APP_ID: u32 = 480;
const EOS_DLL_NAMES: [&str; 2] = ["EOSSDK-Win64-Shipping.dll", "EOSSDK-Win32-Shipping.dll"];
const EOS_SCAN_MAX_DEPTH: usize = 10;
const EOS_SCAN_MAX_DIRS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowsLaunchPlan {
    pub real_app_id: u32,
    pub spacewar_fix: bool,
    pub epic_fix: bool,
    /// Rewrite `CGameID` low 24 bits from the real app ID to 480.
    pub rewrite_game_id_to_spacewar: bool,
    pub eos_dll: Option<PathBuf>,
    /// EOS env vars and injection are enabled (an EOS SDK DLL was found).
    pub apply_epic_env: bool,
    /// Rewrite Steam identity env vars (`SteamAppId`, `SteamGameId`, ...) to
    /// the real app ID. On Linux this happens for EOS launches, or when
    /// `epic_fix` is forced.
    pub rewrite_identity_vars: bool,
    /// Inject the 64-bit EOS hook DLL into the spawned process.
    pub inject_eos_win64: bool,
    pub game_name: Option<String>,
}

/// Result of planning a `CUser::SpawnProcess` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnProcessPlan {
    pub real_app_id: u32,
    pub original_game_id: u64,
    pub effective_game_id: u64,
    pub effective_un_app_id: u32,
    pub rewrite_to_spacewar: bool,
    pub launch: WindowsLaunchPlan,
}

pub fn game_id_app_id(raw: u64) -> u32 {
    (raw as u32) & 0x00FF_FFFF
}

pub fn rewrite_game_id_app_id(raw: u64, app_id: u32) -> u64 {
    (raw & !0x00FF_FFFFu64) | u64::from(app_id & 0x00FF_FFFF)
}

fn steam_entry(cfg: &Config, app_id: u32) -> Option<&crate::config::SteamEntry> {
    cfg.entries.iter().find_map(|entry| match entry {
        Entry::Steam(entry) if entry.id == app_id => Some(entry),
        _ => None,
    })
}

pub fn is_spacewar_fix(cfg: &Config, app_id: u32) -> bool {
    steam_entry(cfg, app_id).is_some_and(|entry| entry.spacewar_fix)
}

pub fn is_epic_fix(cfg: &Config, app_id: u32) -> bool {
    steam_entry(cfg, app_id).is_some_and(|entry| entry.epic_fix)
}

pub fn configured_game_name(cfg: &Config, app_id: u32) -> Option<String> {
    steam_entry(cfg, app_id)
        .and_then(|entry| entry.name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

pub fn plan_windows_launch(
    cfg: &Config,
    real_app_id: u32,
    working_dir: Option<&Path>,
    extra_install_dir: Option<&Path>,
) -> WindowsLaunchPlan {
    let spacewar_fix = real_app_id != 0 && is_spacewar_fix(cfg, real_app_id);
    let epic_fix = real_app_id != 0 && is_epic_fix(cfg, real_app_id);
    let eos_dll = working_dir
        .and_then(find_eos_sdk_dll_preferring_win64)
        .or_else(|| extra_install_dir.and_then(find_eos_sdk_dll_preferring_win64));
    let apply_epic_env = real_app_id != 0 && eos_dll.is_some();
    let rewrite_identity_vars = apply_epic_env || epic_fix;
    let inject_eos_win64 = apply_epic_env
        && eos_dll.as_ref().is_some_and(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.to_ascii_lowercase().contains("win64"))
        });
    WindowsLaunchPlan {
        real_app_id,
        spacewar_fix,
        epic_fix,
        rewrite_game_id_to_spacewar: spacewar_fix && real_app_id != SPACEWAR_APP_ID,
        eos_dll,
        apply_epic_env,
        rewrite_identity_vars,
        inject_eos_win64,
        game_name: configured_game_name(cfg, real_app_id),
    }
}

/// Plan the authoritative Spacewar `SpawnProcess` behavior: a configured real
/// app id is rewritten to 480 (never 480 -> real), `un_app_id` is set to 480,
/// and the real app id is preserved for EOS launch environment and IPC.
pub fn plan_spawn_process(
    cfg: &Config,
    raw_game_id: u64,
    un_app_id: u32,
    working_dir: Option<&Path>,
    extra_install_dir: Option<&Path>,
) -> SpawnProcessPlan {
    let game_id_app = game_id_app_id(raw_game_id);
    let real_app_id = if game_id_app != 0 {
        game_id_app
    } else {
        un_app_id
    };
    let launch = plan_windows_launch(cfg, real_app_id, working_dir, extra_install_dir);
    let rewrite_to_spacewar = launch.spacewar_fix && real_app_id != SPACEWAR_APP_ID;
    SpawnProcessPlan {
        real_app_id,
        original_game_id: raw_game_id,
        effective_game_id: if rewrite_to_spacewar {
            rewrite_game_id_app_id(raw_game_id, SPACEWAR_APP_ID)
        } else {
            raw_game_id
        },
        effective_un_app_id: if rewrite_to_spacewar {
            SPACEWAR_APP_ID
        } else {
            un_app_id
        },
        rewrite_to_spacewar,
        launch,
    }
}

/// Case-insensitive environment lookup matching Windows semantics.
pub fn env_value<'a>(entries: &'a [String], key: &str) -> Option<&'a str> {
    entries.iter().find_map(|entry| {
        let (name, value) = entry.split_once('=')?;
        (!name.is_empty() && name.eq_ignore_ascii_case(key)).then_some(value)
    })
}

pub fn has_env_key(entries: &[String], key: &str) -> bool {
    env_value(entries, key).is_some()
}

/// Case-insensitive environment upsert (Windows env names are case-insensitive).
pub fn upsert_env(entries: &mut Vec<String>, key: &str, value: &str) {
    let item = format!("{key}={value}");
    if let Some(existing) = entries.iter_mut().find(|entry| {
        entry
            .split_once('=')
            .is_some_and(|(name, _)| !name.is_empty() && name.eq_ignore_ascii_case(key))
    }) {
        *existing = item;
    } else {
        entries.push(item);
    }
}

/// The environment variables that carry the EOS launch handoff.
pub fn epic_env_pairs(
    plan: &WindowsLaunchPlan,
    eos_log_path: Option<&Path>,
) -> Vec<(&'static str, String)> {
    let mut pairs = vec![
        ("SF_EPIC_FIX_APP_ID", plan.real_app_id.to_string()),
        ("SF_EOS_HAS_DLL", "1".to_string()),
        ("SF_EOS_FORCE_ACCOUNT_PORTAL", "1".to_string()),
        ("SF_EOS_CONNECT_ACCOUNT_PORTAL_FALLBACK", "1".to_string()),
        ("SF_EPIC_FIX", "1".to_string()),
    ];
    if let Some(log_path) = eos_log_path {
        pairs.push(("SF_EOS_PROXY_LOG", log_path.to_string_lossy().into_owned()));
    }
    pairs
}

/// Apply the Windows launch environment rewrite.
///
/// `SteamAppId` and `STEAMAPPID` are the same variable on Windows (environment
/// names are case-insensitive), so the canonical key is updated in place and
/// never duplicated. `STEAM_COMPAT_APP_ID` is Proton-only and only updated
/// when it was already present.
pub fn apply_windows_launch_env(
    entries: &mut Vec<String>,
    plan: &WindowsLaunchPlan,
    eos_log_path: Option<&Path>,
) {
    if plan.rewrite_identity_vars && plan.real_app_id != 0 {
        let app_id = plan.real_app_id.to_string();
        for key in ["SteamAppId", "SteamGameId", "SteamOverlayGameId"] {
            upsert_env(entries, key, &app_id);
        }
        if has_env_key(entries, "STEAM_COMPAT_APP_ID") {
            upsert_env(entries, "STEAM_COMPAT_APP_ID", &app_id);
        }
    }
    if plan.apply_epic_env && plan.real_app_id != 0 {
        for (key, value) in epic_env_pairs(plan, eos_log_path) {
            upsert_env(entries, key, &value);
        }
    }
}

pub fn has_windows_launch_env_changes(plan: &WindowsLaunchPlan) -> bool {
    plan.real_app_id != 0 && (plan.rewrite_identity_vars || plan.apply_epic_env)
}

/// Locate `EOSSDK-Win64-Shipping.dll` (preferred) or the Win32 DLL beneath a
/// game directory. Case-insensitive on all platforms, matching Windows file
/// semantics.
pub fn find_eos_sdk_dll_preferring_win64(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let mut win32 = None;
    let mut visited = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        visited += 1;
        if visited > EOS_SCAN_MAX_DIRS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children = Vec::new();
        for entry in entries.flatten() {
            children.push(entry);
        }
        // Sort so traversal is deterministic across filesystems.
        children.sort_by_key(|entry| entry.file_name());
        for entry in children {
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.eq_ignore_ascii_case(EOS_DLL_NAMES[0]) {
                return Some(path);
            }
            if name.eq_ignore_ascii_case(EOS_DLL_NAMES[1]) && win32.is_none() {
                win32 = Some(path.clone());
            }
            if depth < EOS_SCAN_MAX_DEPTH && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push((path, depth + 1));
            }
        }
    }
    win32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Entry, SteamEntry};
    use crate::launch_fix::STEAM_IDENTITY_KEYS;

    fn config(entries: &[(u32, bool, bool, Option<&str>)]) -> Config {
        Config {
            entries: entries
                .iter()
                .map(|(id, spacewar, epic, name)| {
                    Entry::Steam(SteamEntry {
                        id: *id,
                        name: name.map(str::to_string),
                        force_offline: false,
                        spacewar_fix: *spacewar,
                        epic_fix: *epic,
                    })
                })
                .collect(),
            ..Config::default()
        }
    }

    fn temp_game(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "freebooter-win-launch-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_eos(root: &Path, relative: &str) -> PathBuf {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, []).unwrap();
        path
    }

    #[test]
    fn game_id_low_24_bits_are_rewritten_preserving_type() {
        let raw = (0xABu64 << 56) | (0x02u64 << 24) | 4704690;
        assert_eq!(game_id_app_id(raw), 4704690);
        let rewritten = rewrite_game_id_app_id(raw, SPACEWAR_APP_ID);
        assert_eq!(game_id_app_id(rewritten), 480);
        assert_eq!(rewritten >> 24, raw >> 24);
    }

    #[test]
    fn spacewar_fix_rewrites_real_app_to_480_and_keeps_identity_vars_480() {
        let cfg = config(&[(4704690, true, false, Some("MECCHA CHAMELEON"))]);
        let root = temp_game("spacewar-no-eos");
        let mut plan = plan_windows_launch(&cfg, 4704690, Some(&root), None);
        assert!(plan.spacewar_fix);
        assert!(plan.rewrite_game_id_to_spacewar);
        assert!(!plan.apply_epic_env);
        assert!(!plan.rewrite_identity_vars);
        assert!(!plan.inject_eos_win64);
        assert_eq!(plan.game_name.as_deref(), Some("MECCHA CHAMELEON"));

        let mut env = vec![
            "SteamAppId=480".to_string(),
            "SteamGameId=480".to_string(),
            "OTHER=1".to_string(),
        ];
        apply_windows_launch_env(&mut env, &plan, None);
        assert_eq!(env_value(&env, "SteamAppId"), Some("480"));
        assert_eq!(env_value(&env, "SteamGameId"), Some("480"));
        assert!(!env.iter().any(|e| e.starts_with("SF_EOS_HAS_DLL=")));
        // already 480: no second rewrite
        plan.real_app_id = 480;
        assert!(!plan_windows_launch(&cfg, 480, Some(&root), None).rewrite_game_id_to_spacewar);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn spacewar_plus_auto_eos_restores_real_identity_and_sets_eos_env() {
        let cfg = config(&[(4704690, true, true, Some("MECCHA CHAMELEON"))]);
        let root = temp_game("spacewar-eos");
        let eos_dll = write_eos(&root, "Engine/Binaries/Win64/EOSSDK-Win64-Shipping.dll");
        let plan = plan_windows_launch(&cfg, 4704690, Some(&root), None);
        assert!(plan.rewrite_game_id_to_spacewar);
        assert_eq!(plan.eos_dll.as_deref(), Some(eos_dll.as_path()));
        assert!(plan.apply_epic_env);
        assert!(plan.rewrite_identity_vars);
        assert!(plan.inject_eos_win64);

        let mut env = vec![
            "STEAM_COMPAT_APP_ID=480".to_string(),
            "SteamAppId=480".to_string(),
            "SteamGameId=480".to_string(),
            "SteamOverlayGameId=480".to_string(),
            "OTHER=1".to_string(),
        ];
        let log =
            Path::new("C:/Users/Test/AppData/Roaming/steam-freebooter/epic_fix/eos-4704690.log");
        apply_windows_launch_env(&mut env, &plan, Some(log));
        for key in STEAM_IDENTITY_KEYS {
            assert_eq!(
                env_value(&env, key),
                Some("4704690"),
                "missing {key} in {env:?}"
            );
        }
        // No duplicate SteamAppId/STEAMAPPID entries on Windows.
        assert_eq!(
            env.iter()
                .filter(|entry| entry
                    .split_once('=')
                    .is_some_and(|(k, _)| k.eq_ignore_ascii_case("SteamAppId")))
                .count(),
            1,
            "duplicate SteamAppId entries: {env:?}"
        );
        assert_eq!(env_value(&env, "SF_EPIC_FIX_APP_ID"), Some("4704690"));
        assert_eq!(env_value(&env, "SF_EOS_HAS_DLL"), Some("1"));
        assert_eq!(env_value(&env, "SF_EOS_FORCE_ACCOUNT_PORTAL"), Some("1"));
        assert_eq!(
            env_value(&env, "SF_EOS_CONNECT_ACCOUNT_PORTAL_FALLBACK"),
            Some("1")
        );
        assert_eq!(env_value(&env, "SF_EPIC_FIX"), Some("1"));
        assert_eq!(
            env_value(&env, "SF_EOS_PROXY_LOG"),
            Some(log.to_string_lossy().as_ref())
        );
        assert!(env.contains(&"OTHER=1".to_string()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn auto_eos_without_flags_still_enables_epic_fix() {
        let cfg = config(&[(123, false, false, None)]);
        let root = temp_game("auto-eos");
        let eos = write_eos(&root, "Deep/Path/EOSSDK-Win64-Shipping.dll");
        let plan = plan_windows_launch(&cfg, 123, Some(&root), None);
        assert!(!plan.rewrite_game_id_to_spacewar);
        assert!(plan.apply_epic_env);
        assert!(plan.rewrite_identity_vars);
        assert!(plan.inject_eos_win64);
        assert_eq!(plan.eos_dll.as_deref(), Some(eos.as_path()));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn epic_fix_without_eos_dll_rewrites_identity_but_does_not_inject() {
        let cfg = config(&[(123, false, true, None)]);
        let root = temp_game("epic-no-dll");
        let plan = plan_windows_launch(&cfg, 123, Some(&root), None);
        assert!(!plan.apply_epic_env);
        assert!(plan.rewrite_identity_vars);
        assert!(!plan.inject_eos_win64);
        assert!(!plan.rewrite_game_id_to_spacewar);
        let mut env = vec!["SteamAppId=480".to_string()];
        apply_windows_launch_env(&mut env, &plan, None);
        assert_eq!(env_value(&env, "SteamAppId"), Some("123"));
        assert_eq!(env_value(&env, "SteamGameId"), Some("123"));
        assert_eq!(env_value(&env, "SteamOverlayGameId"), Some("123"));
        assert!(!env.iter().any(|e| e.starts_with("SF_EOS_HAS_DLL=")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn win64_eos_is_preferred_over_win32_and_win32_never_injects_64bit_dll() {
        let cfg = config(&[(50, false, false, None)]);
        let root = temp_game("eos-win32");
        let win32 = write_eos(&root, "Binaries/Win32/EOSSDK-Win32-Shipping.dll");
        let win64 = write_eos(&root, "Binaries/Win64/EOSSDK-Win64-Shipping.dll");
        let plan = plan_windows_launch(&cfg, 50, Some(&root), None);
        assert_eq!(plan.eos_dll.as_deref(), Some(win64.as_path()));
        assert!(plan.inject_eos_win64);
        let _ = std::fs::remove_dir_all(root);

        let root = temp_game("eos-win32-only");
        let win32_only = write_eos(&root, "Binaries/Win32/eossdk-win32-shipping.dll");
        assert_ne!(win32, win32_only);
        let plan = plan_windows_launch(&cfg, 50, Some(&root), None);
        assert_eq!(plan.eos_dll.as_deref(), Some(win32_only.as_path()));
        assert!(plan.apply_epic_env);
        assert!(!plan.inject_eos_win64);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn spawn_process_rewrites_real_to_480_and_sets_env_handoff() {
        let cfg = config(&[(4704690, true, false, Some("MECCHA CHAMELEON"))]);
        let root = temp_game("spawn-spacewar-eos");
        let _eos = write_eos(&root, "Binaries/Win64/EOSSDK-Win64-Shipping.dll");
        let raw_game_id = (0x03u64 << 24) | 4704690;
        let plan = plan_spawn_process(&cfg, raw_game_id, 4704690, Some(&root), None);
        assert_eq!(plan.real_app_id, 4704690);
        assert!(plan.rewrite_to_spacewar);
        assert_eq!(game_id_app_id(plan.effective_game_id), 480);
        assert_eq!(plan.effective_game_id >> 24, raw_game_id >> 24);
        assert_eq!(plan.effective_un_app_id, 480);
        assert!(plan.launch.apply_epic_env);
        assert_eq!(plan.launch.real_app_id, 4704690);
        assert_eq!(
            plan.launch.eos_dll.as_deref(),
            Some(
                root.join("Binaries/Win64/EOSSDK-Win64-Shipping.dll")
                    .as_path()
            )
        );
        let pairs = epic_env_pairs(&plan.launch, None);
        let map: std::collections::HashMap<_, _> = pairs.into_iter().collect();
        assert_eq!(
            map.get("SF_EPIC_FIX_APP_ID").map(String::as_str),
            Some("4704690")
        );
        assert_eq!(map.get("SF_EOS_HAS_DLL").map(String::as_str), Some("1"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn spawn_process_does_not_rewrite_480_to_real() {
        let cfg = config(&[(4704690, true, false, Some("MECCHA CHAMELEON"))]);
        let root = temp_game("spawn-480");
        let plan = plan_spawn_process(&cfg, 480, 480, Some(&root), None);
        assert_eq!(plan.real_app_id, 480);
        assert!(!plan.rewrite_to_spacewar);
        assert_eq!(plan.effective_game_id, 480);
        assert_eq!(plan.effective_un_app_id, 480);
        assert!(!plan.launch.spacewar_fix);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn spawn_process_without_spacewar_keeps_original_ids() {
        let cfg = config(&[(123, false, true, None)]);
        let root = temp_game("spawn-no-spacewar");
        let raw = (0x01u64 << 24) | 123;
        let plan = plan_spawn_process(&cfg, raw, 123, Some(&root), None);
        assert_eq!(plan.real_app_id, 123);
        assert!(!plan.rewrite_to_spacewar);
        assert_eq!(plan.effective_game_id, raw);
        assert_eq!(plan.effective_un_app_id, 123);
        // epic_fix flag alone rewrites identity env but sends no EOS handoff.
        assert!(plan.launch.rewrite_identity_vars);
        assert!(!plan.launch.apply_epic_env);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn spawn_process_falls_back_to_un_app_id_when_game_id_empty() {
        let cfg = config(&[(4704690, true, false, None)]);
        let root = temp_game("spawn-un-app-fallback");
        let plan = plan_spawn_process(&cfg, 0, 4704690, Some(&root), None);
        assert_eq!(plan.real_app_id, 4704690);
        assert!(plan.rewrite_to_spacewar);
        // The empty CGameID is rewritten to Spacewar 480 and un_app_id is
        // rewritten to 480 for the original call.
        assert_eq!(plan.effective_game_id, 480);
        assert_eq!(plan.effective_un_app_id, 480);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn env_upsert_is_case_insensitive_and_preserves_other_entries() {
        let mut env = vec![
            "steamappid=480".to_string(),
            "PATH=C:\\Steam".to_string(),
            "=C:=C:\\".to_string(),
        ];
        upsert_env(&mut env, "SteamAppId", "42");
        assert_eq!(env_value(&env, "SteamAppId"), Some("42"));
        assert!(!env.iter().any(|e| e == "steamappid=480"));
        assert!(env.contains(&"PATH=C:\\Steam".to_string()));
        assert!(env.contains(&"=C:=C:\\".to_string()));
    }

    #[test]
    fn config_lookup_matches_app_flags() {
        let cfg = config(&[(10, true, false, None), (20, false, true, None)]);
        assert!(is_spacewar_fix(&cfg, 10));
        assert!(!is_epic_fix(&cfg, 10));
        assert!(is_epic_fix(&cfg, 20));
        assert!(!is_spacewar_fix(&cfg, 20));
        assert!(!is_spacewar_fix(&cfg, 30));
    }
}
