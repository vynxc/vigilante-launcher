use std::path::{Path, PathBuf};

pub const STEAM_IDENTITY_KEYS: [&str; 5] = [
    "STEAM_COMPAT_APP_ID",
    "SteamAppId",
    "STEAMAPPID",
    "SteamGameId",
    "SteamOverlayGameId",
];

/// Default EOS handoff variables. AccountPortal forcing is intentionally not
/// enabled by default: online-fix-style compatibility uses the Device ID
/// Connect fallback and leaves a game's Steam ExternalAuth login intact.
pub const EOS_LAUNCH_ENV: [(&str, &str); 2] = [("SF_EOS_HAS_DLL", "1"), ("SF_EPIC_FIX", "1")];

const EOS_DLL_NAMES: [&str; 3] = [
    "EOSSDK-Win64-Shipping.dll",
    "EOSSDK-Win32-Shipping.dll",
    "libEOSSDK-Linux-Shipping.so",
];
const EOS_SCAN_MAX_DEPTH: usize = 10;
const EOS_SCAN_MAX_DIRS: usize = 4096;

pub const SPACEWAR_APP_ID: u32 = 480;

pub fn game_id_app_id(raw: u64) -> u32 {
    (raw as u32) & 0x00FF_FFFF
}

pub fn rewrite_game_id_app_id(raw: u64, app_id: u32) -> u64 {
    (raw & !0x00FF_FFFFu64) | u64::from(app_id & 0x00FF_FFFF)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnProcessIds {
    pub real_app_id: u32,
    pub original_game_id: u64,
    pub effective_game_id: u64,
    pub effective_un_app_id: u32,
    pub rewrite_to_spacewar: bool,
}

/// Shared Linux/Windows `CUser::SpawnProcess` rewrite semantics: real app ID
/// becomes Spacewar (480); 480 is never rewritten back to a real app ID.
pub fn plan_spawn_process_ids(
    spacewar_fix: bool,
    raw_game_id: u64,
    un_app_id: u32,
) -> SpawnProcessIds {
    let game_id_app = game_id_app_id(raw_game_id);
    let real_app_id = if game_id_app != 0 {
        game_id_app
    } else {
        un_app_id
    };
    let rewrite_to_spacewar = spacewar_fix && real_app_id != SPACEWAR_APP_ID;
    SpawnProcessIds {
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
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
    Steam,
    Epic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchFixPlan {
    pub env: Vec<String>,
    pub changed: bool,
    pub eos_dll: Option<PathBuf>,
}

pub fn plan_launch_fix(
    env: Vec<String>,
    real_app_id: u32,
    kind: LaunchKind,
    working_dir: Option<&Path>,
) -> LaunchFixPlan {
    let rewrite_identity_vars = matches!(kind, LaunchKind::Epic);
    let (mut env, mut changed) =
        rewrite_spacewar_compat_env(env, real_app_id, rewrite_identity_vars);
    let mut eos_dll = None;

    if matches!(kind, LaunchKind::Epic) && real_app_id != 0 {
        eos_dll = working_dir.and_then(find_eos_sdk_dll);
        if eos_dll.is_some() {
            for (key, value) in EOS_LAUNCH_ENV {
                changed |= set_env_pair(&mut env, key, value);
            }
            changed |= set_env_pair(&mut env, "SF_EPIC_FIX_APP_ID", &real_app_id.to_string());
        }
    }

    LaunchFixPlan {
        env,
        changed,
        eos_dll,
    }
}

pub fn rewrite_spacewar_compat_env(
    env: Vec<String>,
    real_app_id: u32,
    rewrite_identity_vars: bool,
) -> (Vec<String>, bool) {
    let mut changed = false;
    let mut seen_identity = [false; STEAM_IDENTITY_KEYS.len()];
    let mut rewritten = Vec::with_capacity(env.len() + STEAM_IDENTITY_KEYS.len());

    for entry in env {
        if let Some(value) = entry.strip_prefix("STEAM_COMPAT_DATA_PATH=") {
            let mut path = value;
            let has_slash = if path.ends_with('/') {
                path = &path[..path.len() - 1];
                true
            } else {
                false
            };
            if path.ends_with("/480") || path.ends_with("\\480") {
                let prefix = &path[..path.len() - 3];
                changed = true;
                rewritten.push(format!(
                    "STEAM_COMPAT_DATA_PATH={prefix}{real_app_id}{}",
                    if has_slash { "/" } else { "" }
                ));
                continue;
            }
        }

        if rewrite_identity_vars {
            let mut matched_identity = false;
            for (idx, key) in STEAM_IDENTITY_KEYS.iter().enumerate() {
                let prefix = format!("{key}=");
                if let Some(value) = entry.strip_prefix(&prefix) {
                    seen_identity[idx] = true;
                    matched_identity = true;
                    let real_app_id = real_app_id.to_string();
                    if value != real_app_id {
                        changed = true;
                        rewritten.push(format!("{key}={real_app_id}"));
                    } else {
                        rewritten.push(entry.clone());
                    }
                    break;
                }
            }
            if matched_identity {
                continue;
            }
        }

        rewritten.push(entry);
    }

    if rewrite_identity_vars {
        for (idx, key) in STEAM_IDENTITY_KEYS.iter().enumerate() {
            if !seen_identity[idx] {
                changed = true;
                rewritten.push(format!("{key}={real_app_id}"));
            }
        }
    }

    (rewritten, changed)
}

pub fn find_eos_sdk_dll(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }

    let mut visited_dirs = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];

    while let Some((dir, depth)) = stack.pop() {
        visited_dirs += 1;
        if visited_dirs > EOS_SCAN_MAX_DIRS {
            return None;
        }

        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if EOS_DLL_NAMES
                .iter()
                .any(|candidate| name.eq_ignore_ascii_case(candidate))
            {
                return Some(path);
            }

            if depth < EOS_SCAN_MAX_DEPTH
                && entry.file_type().is_ok_and(|file_type| file_type.is_dir())
            {
                stack.push((path, depth + 1));
            }
        }
    }

    None
}

fn set_env_pair(env: &mut Vec<String>, key: &str, value: &str) -> bool {
    let prefix = format!("{key}=");
    for entry in env.iter_mut() {
        if entry.starts_with(&prefix) {
            let new_entry = format!("{key}={value}");
            if *entry != new_entry {
                *entry = new_entry;
                return true;
            }
            return false;
        }
    }
    env.push(format!("{key}={value}"));
    true
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn steam_launch_rewrites_spacewar_compat_dir_without_identity_changes() {
        let env = vec![
            "STEAM_COMPAT_APP_ID=480".to_string(),
            "STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/480/".to_string(),
            "SteamGameId=480".to_string(),
            "OTHER=1".to_string(),
        ];

        let plan = plan_launch_fix(env, 12345, LaunchKind::Steam, None);

        assert!(plan.changed);
        assert!(plan.env.contains(
            &"STEAM_COMPAT_DATA_PATH=/home/u/.steam/steamapps/compatdata/12345/".to_string()
        ));
        assert!(plan.env.contains(&"STEAM_COMPAT_APP_ID=480".to_string()));
        assert!(plan.env.contains(&"SteamGameId=480".to_string()));
        assert_eq!(plan.eos_dll, None);
    }

    #[test]
    fn epic_launch_restores_identity_vars_and_sets_eos_handoff() {
        let root = tempdir().unwrap();
        let dll = root
            .path()
            .join("Engine")
            .join("Binaries")
            .join("ThirdParty")
            .join("EOSSDK")
            .join("Win64")
            .join("eossdk-win64-shipping.dll");
        std::fs::create_dir_all(dll.parent().unwrap()).unwrap();
        std::fs::write(&dll, []).unwrap();
        let env = vec![
            "STEAM_COMPAT_APP_ID=0".to_string(),
            "STEAM_COMPAT_DATA_PATH=C:\\Steam\\steamapps\\compatdata\\480".to_string(),
            "SteamAppId=480".to_string(),
            "OTHER=1".to_string(),
        ];

        let plan = plan_launch_fix(env, 12345, LaunchKind::Epic, Some(root.path()));

        assert!(plan.changed);
        assert_eq!(plan.eos_dll, Some(dll));
        for key in STEAM_IDENTITY_KEYS {
            assert!(plan.env.contains(&format!("{key}=12345")));
        }
        assert!(plan.env.contains(&"SF_EPIC_FIX_APP_ID=12345".to_string()));
        assert!(plan.env.contains(&"SF_EOS_HAS_DLL=1".to_string()));
    }

    #[test]
    fn epic_launch_without_eos_dll_only_rewrites_existing_steam_identity() {
        let root = tempdir().unwrap();
        let env = vec!["STEAM_COMPAT_APP_ID=480".to_string()];

        let plan = plan_launch_fix(env, 12345, LaunchKind::Epic, Some(root.path()));

        assert!(plan.changed);
        assert_eq!(plan.eos_dll, None);
        assert!(plan.env.contains(&"STEAM_COMPAT_APP_ID=12345".to_string()));
        assert!(!plan.env.contains(&"SF_EOS_HAS_DLL=1".to_string()));
    }

    #[test]
    fn eos_scan_finds_linux_shipping_library_case_insensitively() {
        let root = tempdir().unwrap();
        let dll = root
            .path()
            .join("Game")
            .join("Binaries")
            .join("Linux")
            .join("libeossdk-linux-shipping.so");
        std::fs::create_dir_all(dll.parent().unwrap()).unwrap();
        std::fs::write(&dll, []).unwrap();
        assert_eq!(find_eos_sdk_dll(root.path()), Some(dll));
    }

    #[test]
    fn eos_scan_stops_at_depth_limit() {
        let root = tempdir().unwrap();
        let mut dir = root.path().to_path_buf();
        for idx in 0..=EOS_SCAN_MAX_DEPTH {
            dir = dir.join(format!("d{idx}"));
        }
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("EOSSDK-Win64-Shipping.dll"), []).unwrap();

        assert_eq!(find_eos_sdk_dll(root.path()), None);
    }
    #[test]
    fn spawn_process_ids_rewrite_real_to_480_and_never_back() {
        let raw = (0x03u64 << 24) | 4704690;
        let plan = plan_spawn_process_ids(true, raw, 4704690);
        assert_eq!(plan.real_app_id, 4704690);
        assert!(plan.rewrite_to_spacewar);
        assert_eq!(game_id_app_id(plan.effective_game_id), 480);
        assert_eq!(plan.effective_game_id >> 24, raw >> 24);
        assert_eq!(plan.effective_un_app_id, 480);

        let already = plan_spawn_process_ids(true, 480, 480);
        assert_eq!(already.real_app_id, 480);
        assert!(!already.rewrite_to_spacewar);
        assert_eq!(already.effective_game_id, 480);
        assert_eq!(already.effective_un_app_id, 480);

        let disabled = plan_spawn_process_ids(false, raw, 4704690);
        assert!(!disabled.rewrite_to_spacewar);
        assert_eq!(disabled.effective_game_id, raw);
        assert_eq!(disabled.effective_un_app_id, 4704690);
    }

    #[test]
    fn spawn_process_ids_fall_back_to_un_app_id_for_empty_game_id() {
        let plan = plan_spawn_process_ids(true, 0, 4704690);
        assert_eq!(plan.real_app_id, 4704690);
        assert!(plan.rewrite_to_spacewar);
        assert_eq!(plan.effective_game_id, 480);
        assert_eq!(plan.effective_un_app_id, 480);
    }
}
