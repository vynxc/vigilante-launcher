use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSteamStubReport {
    pub app_id: u32,
    pub install_dir: Option<PathBuf>,
    pub seen: u32,
    pub unpacked: u32,
}

/// Snapshot of an app's appmanifest install state. Used by the injector to
/// detect when a download completes or Steam updates the app, so SteamStub
/// removal can run automatically without waiting for a Steam restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppInstallState {
    pub fully_installed: bool,
    pub manifest_len: u64,
    pub manifest_modified_nanos: u128,
}

pub fn app_install_state(steam_dir: &Path, app_id: u32) -> Option<AppInstallState> {
    for root in library_roots(steam_dir) {
        let acf = root.join(format!("steamapps/appmanifest_{app_id}.acf"));
        let Ok(text) = fs::read_to_string(&acf) else {
            continue;
        };
        let flags = read_state_flags(&text).unwrap_or(0);
        let meta = fs::metadata(&acf).ok();
        let manifest_len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let manifest_modified_nanos = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        return Some(AppInstallState {
            fully_installed: flags & 4 != 0,
            manifest_len,
            manifest_modified_nanos,
        });
    }
    None
}

pub fn app_fully_installed(steam_dir: &Path, app_id: u32) -> bool {
    app_install_state(steam_dir, app_id).is_some_and(|state| state.fully_installed)
}

fn read_state_flags(text: &str) -> Option<u32> {
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("\"StateFlags\"") {
            continue;
        }
        let value = second_quoted_value(trimmed, "\"StateFlags\"")?;
        return value.trim().parse::<u32>().ok();
    }
    None
}

pub fn scan_app(steam_dir: &Path, app_id: u32) -> AppSteamStubReport {
    let Some(install_dir) = app_install_dir(steam_dir, app_id) else {
        return AppSteamStubReport {
            app_id,
            install_dir: None,
            seen: 0,
            unpacked: 0,
        };
    };
    let report = steamstub_drm::scan_directory(&install_dir);
    AppSteamStubReport {
        app_id,
        install_dir: Some(install_dir),
        seen: report.seen,
        unpacked: report.unpacked,
    }
}

pub fn app_install_dir(steam_dir: &Path, app_id: u32) -> Option<PathBuf> {
    for root in library_roots(steam_dir) {
        let acf = root.join(format!("steamapps/appmanifest_{app_id}.acf"));
        if !acf.is_file() {
            continue;
        }
        let install_dir = read_install_dir(&acf)?;
        let game_dir = root.join("steamapps/common").join(install_dir);
        if game_dir.is_dir() {
            return Some(game_dir);
        }
    }
    None
}

pub fn library_roots(steam_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![steam_dir.to_path_buf()];
    let vdf_path = steam_dir.join("steamapps/libraryfolders.vdf");
    let Ok(text) = fs::read_to_string(vdf_path) else {
        return roots;
    };
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("\"path\"") {
            continue;
        }
        let Some(value) = second_quoted_value(trimmed, "\"path\"") else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        let path = PathBuf::from(value);
        if path != steam_dir && !roots.contains(&path) {
            roots.push(path);
        }
    }
    roots
}

pub fn read_install_dir(acf: &Path) -> Option<String> {
    let text = fs::read_to_string(acf).ok()?;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("\"installdir\"") {
            continue;
        }
        let value = second_quoted_value(trimmed, "\"installdir\"")?;
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

fn second_quoted_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let after_key = line.find(key)? + key.len();
    let rest = &line[after_key..];
    let q1 = rest.find('"')?;
    let q2 = rest[q1 + 1..].find('"')?;
    Some(&rest[q1 + 1..q1 + 1 + q2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_roots_reads_extra_vdf_paths() {
        let root = tempfile::tempdir().unwrap();
        let extra = tempfile::tempdir().unwrap();
        let steamapps = root.path().join("steamapps");
        std::fs::create_dir_all(&steamapps).unwrap();
        std::fs::write(
            steamapps.join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}",
                extra.path().display()
            ),
        )
        .unwrap();

        assert_eq!(
            library_roots(root.path()),
            vec![root.path().to_path_buf(), extra.path().to_path_buf()]
        );
    }

    #[test]
    fn app_install_dir_resolves_manifest_installdir() {
        let root = tempfile::tempdir().unwrap();
        let steamapps = root.path().join("steamapps");
        let game = steamapps.join("common/Game Dir");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(
            steamapps.join("appmanifest_2592160.acf"),
            "\"AppState\"\n{\n\t\"installdir\"\t\t\"Game Dir\"\n}",
        )
        .unwrap();

        assert_eq!(app_install_dir(root.path(), 2592160), Some(game));
    }

    #[test]
    fn app_install_state_tracks_fully_installed_flag() {
        let root = tempfile::tempdir().unwrap();
        let steamapps = root.path().join("steamapps");
        std::fs::create_dir_all(&steamapps).unwrap();
        let acf = steamapps.join("appmanifest_1903340.acf");
        std::fs::write(
            &acf,
            "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"1026\"\n\t\"installdir\"\t\t\"Game\"\n}",
        )
        .unwrap();
        assert!(!app_fully_installed(root.path(), 1903340));

        std::fs::write(
            &acf,
            "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Game\"\n}",
        )
        .unwrap();
        let state = app_install_state(root.path(), 1903340).unwrap();
        assert!(state.fully_installed);
        assert_eq!(state.manifest_len, std::fs::metadata(&acf).unwrap().len());
    }
}
