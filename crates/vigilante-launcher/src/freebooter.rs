//! First-class integration with the user's native Linux loader/DRM remover,
//! steam-freebooter (`~/.config/steam-freebooter`, `~/.local/share/steam-freebooter`).
//!
//! This module owns:
//!   * layout detection (dev build `bin/freebooter-steam` + public fallback),
//!   * the active Lua folder (`config/lua`) and Steam launcher wrapper,
//!   * `config.yaml` Entries/Settings synchronization (games, Hubcap key),
//!   * cloud endpoint/config summary and SteamStub DRM removal via the copied
//!     minimal `steamstub` unpacker (from the user's steam-freebooter repo).

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::process::Command;
use std::sync::OnceLock;

use regex::Regex;

use crate::api::{self, GithubProxy};
use crate::core::AppCore;
use crate::models::GithubRelease;
use crate::paths;
use crate::settings::SettingsService;
use crate::steam;

const RELEASES_OWNER: &str = "vynxc";
const RELEASES_REPO: &str = "steam-freebooter-builds";
const VERSION_MARKER: &str = ".vigilante-version";
#[cfg(not(windows))]
const PUBLIC_LAUNCHER: &str = "steam-freebooter-steam";
#[cfg(not(windows))]
const DEV_LAUNCHER: &str = "bin/freebooter-steam";
#[cfg(not(windows))]
const BUNDLED_VERSION: &str = "vigilante-2026.12.25-rtti-resolver-clean-x86_64";
/// Updated 64-bit SteamRT3 injector bundled so the port works without
/// downloading the legacy 32-bit public release.
#[cfg(not(windows))]
const BUNDLED_INJECTOR_64: &[u8] =
    include_bytes!("../vendor/freebooter/lib64/libfreebooter_injector.so");

#[cfg(windows)]
const BUNDLED_WIN_LOADER: &[u8] = include_bytes!("../vendor/freebooter/win64/hid.dll");
#[cfg(windows)]
const BUNDLED_WIN_CORE: &[u8] = include_bytes!("../vendor/freebooter/win64/vigilante_core.dll");
#[cfg(windows)]
const BUNDLED_WIN_EOS: &[u8] = include_bytes!("../vendor/freebooter/win64/vigilante_eos.dll");
#[cfg(windows)]
const WINDOWS_VERSION: &str = "vigilante-2026.12.26-windows-x64";
#[cfg(windows)]
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FREEBOOTER_CONFIG_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    #[cfg(windows)]
    {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("steam-freebooter")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("steam-freebooter");
            }
        }
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/steam-freebooter")
    }
}

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("FREEBOOTER_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    #[cfg(windows)]
    {
        dirs::data_local_dir()
            .or_else(dirs::data_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("steam-freebooter")
    }
    #[cfg(not(windows))]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local/share/steam-freebooter")
    }
}

pub fn lua_dir() -> PathBuf {
    config_dir().join("lua")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.yaml")
}

pub fn log_path() -> PathBuf {
    #[cfg(windows)]
    {
        data_dir().join("logs").join("events.jsonl")
    }
    #[cfg(not(windows))]
    {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".steam-freebooter.log")
    }
}

pub fn lib64_injector_path() -> PathBuf {
    #[cfg(windows)]
    {
        steam::detect_steam_path()
            .unwrap_or_else(data_dir)
            .join("vigilante_core.dll")
    }
    #[cfg(not(windows))]
    {
        data_dir().join("lib64/libfreebooter_injector.so")
    }
}

pub fn lib32_injector_path() -> PathBuf {
    #[cfg(windows)]
    {
        steam::detect_steam_path()
            .unwrap_or_else(data_dir)
            .join("vigilante_eos.dll")
    }
    #[cfg(not(windows))]
    {
        data_dir().join("lib32/libfreebooter_injector.so")
    }
}

#[cfg(windows)]
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(windows)]
fn is_our_loader(path: &Path) -> bool {
    fs::read(path)
        .map(|bytes| contains_bytes(&bytes, b"FreebooterLoaderVersion"))
        .unwrap_or(false)
}

#[cfg(windows)]
fn windows_steam_root() -> Option<PathBuf> {
    steam::detect_steam_path()
}

#[cfg(windows)]
fn windows_runtime_installed() -> bool {
    let Some(root) = windows_steam_root() else {
        return false;
    };
    let loader = root.join("hid.dll");
    config_dir().join(VERSION_MARKER).exists()
        && loader.is_file()
        && is_our_loader(&loader)
        && root.join("vigilante_core.dll").is_file()
}

pub fn managed_runtime_present() -> bool {
    #[cfg(windows)]
    {
        windows_runtime_installed()
    }
    #[cfg(not(windows))]
    {
        config_dir().join(VERSION_MARKER).exists() && lib64_injector_path().is_file()
    }
}

/// External/source-tree steam-freebooter build. A Vigilante-managed bundled
/// runtime carries `.vigilante-version` and is not treated as an external dev
/// build, so it can be updated or uninstalled from the app.
#[cfg(not(windows))]
fn legacy_generated_launcher_present() -> bool {
    let data = data_dir();
    let launcher = data.join(DEV_LAUNCHER);
    let Ok(text) = fs::read_to_string(&launcher) else {
        return false;
    };
    text.contains("SF_INJECTOR_PRELOAD_64")
        && text.contains("libfreebooter_injector.so")
        && data.join("lib64/libfreebooter_injector.so").is_file()
}

pub fn dev_layout_present() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        if managed_runtime_present() || legacy_generated_launcher_present() {
            return false;
        }
        let data = data_dir();
        data.join(DEV_LAUNCHER).exists()
            || data.join("lib32/libfreebooter_injector.so").exists()
            || data.join("lib64/libfreebooter_injector.so").exists()
    }
}

pub fn public_layout_present() -> bool {
    #[cfg(windows)]
    {
        false
    }
    #[cfg(not(windows))]
    {
        let data = data_dir();
        data.join("lib32/sf-injector.so").exists() || data.join(PUBLIC_LAUNCHER).exists()
    }
}

/// True when an actual injector/launcher layout is present. A leftover
/// `config.yaml` or `lua/` folder alone is not enough to treat steam-freebooter
/// as actively installed.
pub fn installed() -> bool {
    #[cfg(windows)]
    {
        windows_runtime_installed()
    }
    #[cfg(not(windows))]
    {
        dev_layout_present()
            || managed_runtime_present()
            || public_layout_present()
            || launcher_path().is_some()
    }
}

pub fn installed_version() -> Option<String> {
    fs::read_to_string(config_dir().join(VERSION_MARKER))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Preferred launcher: the user's dev `bin/freebooter-steam`, then public
/// wrapper script, then legacy public install script name.
pub fn launcher_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let root = windows_steam_root()?;
        let exe = root.join("Steam.exe");
        exe.is_file().then_some(exe)
    }
    #[cfg(not(windows))]
    {
        let data = data_dir();
        [
            data.join(DEV_LAUNCHER),
            data.join(PUBLIC_LAUNCHER),
            data.join("steam-freebooter-steam"),
        ]
        .into_iter()
        .find(|p| p.is_file())
    }
}

#[cfg(not(windows))]
fn public_launcher_path() -> PathBuf {
    data_dir().join(PUBLIC_LAUNCHER)
}

/// True when Lua files should be installed into steam-freebooter's watched
/// `config/lua` folder instead of `Steam/config/stplug-in`.
pub fn uses_freebooter(settings: &SettingsService, steam_root: Option<&Path>) -> bool {
    match settings.selected_mode().as_deref() {
        Some("SteamFreebooter") => true,
        Some(_) => false,
        None => {
            steam::detect_loader_hint(steam_root) == steam::LoaderHint::SteamFreebooter
                && installed()
        }
    }
}

pub fn cloud_endpoint() -> String {
    if let Ok(base) = std::env::var("SF_CLOUD_BASE_URL") {
        let trimmed = base.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(dir) = std::env::var("SF_CLOUD_LOCAL_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return format!("local: {trimmed}");
        }
    }
    let local = config_dir().join("cloudsave");
    format!("local: {}", local.display())
}

#[derive(Debug, Clone, Default)]
pub struct ConfigSummary {
    pub steam_entries: usize,
    pub non_steam_entries: usize,
    pub disable_family_share_lock: bool,
    pub play_not_owned_games: bool,
    pub extended_logging: bool,
    pub log_level: u8,
    pub has_hubcap_key: bool,
    pub has_ryuu_key: bool,
}

pub fn read_config_summary() -> ConfigSummary {
    let text = fs::read_to_string(config_path()).unwrap_or_default();
    let mut summary = ConfigSummary {
        disable_family_share_lock: true,
        log_level: 2,
        ..Default::default()
    };
    for block in entry_blocks(&text) {
        if block_is_non_steam(&block) {
            summary.non_steam_entries += 1;
        } else {
            summary.steam_entries += 1;
        }
    }
    for line in settings_lines(&text) {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':') {
            let k = k.trim();
            let v = v.trim().trim_matches('"');
            match k {
                "disable_family_share_lock" => summary.disable_family_share_lock = v == "true",
                "play_not_owned_games" => summary.play_not_owned_games = v == "true",
                "extended_logging" => summary.extended_logging = v == "true",
                "log_level" => summary.log_level = v.parse().unwrap_or(2),
                "hubcap_api_key" => summary.has_hubcap_key = !v.is_empty() && v != "null",
                "ryuu_api_key" => summary.has_ryuu_key = !v.is_empty() && v != "null",
                _ => {}
            }
        }
    }
    summary
}

#[derive(Debug, Clone, Default)]
pub struct FreebooterStatus {
    pub installed: bool,
    pub dev_layout: bool,
    pub managed: bool,
    pub has_injector_64: bool,
    pub has_injector_32: bool,
    pub version: Option<String>,
    pub latest: Option<String>,
    pub update_available: bool,
    pub offline: bool,
    pub launcher: Option<PathBuf>,
    pub config: ConfigSummary,
}

pub async fn fetch_latest(gh: &GithubProxy) -> Option<GithubRelease> {
    api::fetch_latest_release(gh, RELEASES_OWNER, RELEASES_REPO).await
}

pub async fn get_status(gh: &GithubProxy) -> FreebooterStatus {
    let installed = installed();
    let dev = dev_layout_present();
    let version = installed_version();
    let latest_rel = fetch_latest(gh).await;
    let (latest, offline) = match &latest_rel {
        Some(rel) => (Some(rel.tag_name.clone()), false),
        None => (None, true),
    };
    let update_available = !cfg!(windows)
        && installed
        && !dev
        && public_layout_present()
        && match (&version, &latest) {
            (Some(v), Some(l)) => v != l,
            _ => false,
        };
    #[cfg(windows)]
    let (has_injector_64, has_injector_32) = {
        let root = windows_steam_root();
        let core = root
            .as_ref()
            .map(|r| r.join("vigilante_core.dll").is_file())
            .unwrap_or(false);
        let helper = root
            .as_ref()
            .map(|r| {
                r.join("vigilante_eos.dll").is_file() || r.join("vigilante_core.dll").is_file()
            })
            .unwrap_or(false);
        (core, helper)
    };
    #[cfg(not(windows))]
    let (has_injector_64, has_injector_32) = (
        lib64_injector_path().is_file(),
        lib32_injector_path().is_file(),
    );
    FreebooterStatus {
        installed,
        dev_layout: dev,
        managed: managed_runtime_present(),
        has_injector_64,
        has_injector_32,
        version,
        latest,
        update_available,
        offline,
        launcher: launcher_path(),
        config: read_config_summary(),
    }
}

/// Installs the bundled runtime for the current platform.
pub async fn install_public(core: &AppCore) -> Result<FreebooterStatus, String> {
    #[cfg(windows)]
    {
        return install_windows(core).await;
    }
    #[cfg(not(windows))]
    {
        install_linux(core).await
    }
}

#[cfg(windows)]
async fn install_windows(core: &AppCore) -> Result<FreebooterStatus, String> {
    let root = steam::detect_steam_path().ok_or_else(|| {
        "Steam installation was not found. Set the Steam folder in Settings.".to_string()
    })?;
    let steam_exe = root.join("Steam.exe");
    if !steam_exe.is_file() && !root.join("steam.exe").is_file() {
        return Err(format!("Steam.exe was not found in {}", root.display()));
    }
    let steam_exe = if steam_exe.is_file() {
        steam_exe
    } else {
        root.join("steam.exe")
    };
    if root.join("winmm.dll").is_file() {
        return Err(
            "A legacy winmm.dll proxy (such as an old LuaLoader) is present in the Steam folder. Remove it before installing Vigilante Launcher."
                .into(),
        );
    }
    if root.join("version.dll").is_file() {
        return Err(
            "A third-party version.dll proxy is present in the Steam folder. Remove it before installing Vigilante Launcher."
                .into(),
        );
    }
    let loader = root.join("hid.dll");
    if loader.exists() && !is_our_loader(&loader) {
        return Err(
            "An existing third-party hid.dll is present in the Steam folder. Back it up and remove it before installing Vigilante Launcher."
                .into(),
        );
    }
    let backup_dir = data_dir().join("backup");
    let backup = backup_dir.join("hid.dll");
    if loader.exists() && !backup.exists() {
        let _ = fs::create_dir_all(&backup_dir);
        let _ = fs::copy(&loader, &backup);
    }
    let core_path = root.join("vigilante_core.dll");
    let eos_path = root.join("vigilante_eos.dll");
    paths::atomic_write_bytes(&loader, BUNDLED_WIN_LOADER).map_err(|e| {
        format!(
            "Couldn't write {} (run as administrator?): {e}",
            loader.display()
        )
    })?;
    paths::atomic_write_bytes(&core_path, BUNDLED_WIN_CORE).map_err(|e| {
        format!(
            "Couldn't write {} (run as administrator?): {e}",
            core_path.display()
        )
    })?;
    paths::atomic_write_bytes(&eos_path, BUNDLED_WIN_EOS).map_err(|e| {
        format!(
            "Couldn't write {} (run as administrator?): {e}",
            eos_path.display()
        )
    })?;

    let run_key = RUN_KEY;
    let steam_command = format!("\"{}\" -silent", steam_exe.display());
    let steam_own_entry = freebooter_core::windows_support::read_string(run_key, "Steam")
        .map(|value| value.to_ascii_lowercase().contains("steam.exe"))
        .unwrap_or(false);
    if steam_own_entry {
        let _ = freebooter_core::windows_support::delete_value(run_key, "VigilanteLauncher");
    } else {
        freebooter_core::windows_support::write_string(
            run_key,
            "VigilanteLauncher",
            &steam_command,
        )
        .map_err(|e| format!("Couldn't register Windows autostart: {e}"))?;
    }

    fs::create_dir_all(lua_dir()).map_err(|e| e.to_string())?;
    if !config_path().exists() {
        let _ = fs::write(
            config_path(),
            "Entries: []\n\nSettings:\n  disable_family_share_lock: true\n  play_not_owned_games: true\n  log_level: 2\n  extended_logging: false\n",
        );
    }
    let cfg_dir = config_dir();
    fs::create_dir_all(&cfg_dir).map_err(|e| e.to_string())?;
    let _ = fs::write(cfg_dir.join(VERSION_MARKER), format!("{WINDOWS_VERSION}\n"));
    let _ = fs::remove_file(data_dir().join("cef-debug-port"));
    sync_hubcap_key(core.settings.hubcap_api_key().as_deref());
    Ok(get_status(&core.github).await)
}

#[cfg(not(windows))]
async fn install_linux(core: &AppCore) -> Result<FreebooterStatus, String> {
    if dev_layout_present() {
        return Err(
            "An existing steam-freebooter dev build was found; refusing to overwrite it.".into(),
        );
    }
    let data = data_dir();
    let lib64 = data.join("lib64");
    fs::create_dir_all(&lib64).map_err(|e| e.to_string())?;
    let dst = lib64.join("libfreebooter_injector.so");
    paths::atomic_write_bytes(&dst, BUNDLED_INJECTOR_64)
        .map_err(|e| format!("Couldn't write {}: {e}", dst.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
    }
    // Remove legacy public fallback payloads that only injected the old
    // 32-bit client.
    let _ = fs::remove_file(data.join("lib32/sf-injector.so"));
    let _ = fs::remove_file(data.join(PUBLIC_LAUNCHER));
    let _ = fs::remove_file(data.join("steam-freebooter-steam"));

    let bin_dir = data.join("bin");
    fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    let launcher = bin_dir.join("freebooter-steam");
    fs::write(&launcher, bundled_launcher_script()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755));
    }
    if let Some(home) = dirs::home_dir() {
        let _ = fs::remove_file(home.join(".config/environment.d/10-steam-freebooter.conf"));
    }
    wrap_steam_desktop(&launcher);
    install_autostart(&launcher);
    cleanup_legacy_cef_files();
    fs::create_dir_all(lua_dir()).map_err(|e| e.to_string())?;
    if !config_path().exists() {
        let _ = fs::write(
            config_path(),
            "Entries: []\n\nSettings:\n  disable_family_share_lock: true\n  play_not_owned_games: true\n  log_level: 2\n  extended_logging: false\n",
        );
    }
    let _ = fs::write(
        config_dir().join(VERSION_MARKER),
        format!("{BUNDLED_VERSION}\n"),
    );
    sync_hubcap_key(core.settings.hubcap_api_key().as_deref());
    Ok(get_status(&core.github).await)
}

#[cfg(not(windows))]
fn bundled_launcher_script() -> String {
    r#"#!/usr/bin/env bash
set -euo pipefail
data_dir="${FREEBOOTER_DATA_DIR:-${HOME}/.local/share/steam-freebooter}"
preload64="${data_dir}/lib64/libfreebooter_injector.so"
preload32="${data_dir}/lib32/libfreebooter_injector.so"
if [[ -n "${FREEBOOTER_STEAM_BIN:-}" ]]; then
  steam_bin="$FREEBOOTER_STEAM_BIN"
elif [[ -x "$HOME/.local/share/Steam/steam.sh" ]]; then
  steam_bin="$HOME/.local/share/Steam/steam.sh"
elif [[ -x "$HOME/.steam/steam/steam.sh" ]]; then
  steam_bin="$HOME/.steam/steam/steam.sh"
else
  steam_bin="/usr/bin/steam"
fi
export FREEBOOTER_EVENT_LOG="${FREEBOOTER_EVENT_LOG:-${XDG_STATE_HOME:-$HOME/.local/state}/steam-freebooter/events.jsonl}"
export SF_INJECTOR_PRELOAD_64="$preload64"
export SF_INJECTOR_PRELOAD_32="$preload32"
steam_root=""
if [[ "$steam_bin" == *.sh && -f "$steam_bin" ]]; then
  steam_root="$(cd "$(dirname "$steam_bin")" && pwd -P)"
fi
if [[ -n "$steam_root" && -x "$steam_root/steamrt64/steam" && ! -e "$steam_root/.steam-disable-steamrt64-client" ]]; then
  [[ -f "$preload64" ]] && export LD_PRELOAD="$preload64"
elif [[ -f "$preload32" ]]; then
  export DEBUGGER=env
  export DEBUGGER_ARGS="LD_PRELOAD=$preload32"
fi
exec "$steam_bin" "$@"
"#
    .to_string()
}

#[cfg(not(windows))]
fn desktop_quote_exec(path: &Path) -> String {
    let raw = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{raw}\"")
}

#[cfg(not(windows))]
fn desktop_file_edit_set_exec(path: &Path, exec: &str) -> bool {
    Command::new("desktop-file-edit")
        .arg("--set-key=Exec")
        .arg(format!("--set-value={exec}"))
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn desktop_file_validate(path: &Path) -> bool {
    Command::new("desktop-file-validate")
        .arg(path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn install_desktop_file_atomic(
    dir: &Path,
    target_name: &str,
    temp: &Path,
    backup_suffix: &str,
) -> bool {
    let _ = fs::create_dir_all(dir);
    let target = dir.join(target_name);
    if target.exists() {
        let backup = dir.join(format!("{target_name}.{backup_suffix}.bak"));
        if !backup.exists() {
            let _ = fs::copy(&target, &backup);
        }
    }
    match fs::rename(temp, &target) {
        Ok(()) => true,
        Err(_) => {
            let _ = fs::copy(temp, &target);
            let _ = fs::remove_file(temp);
            target.exists()
        }
    }
}

#[cfg(not(windows))]
fn effective_desktop_text(home: &Path) -> Option<String> {
    let user = home.join(".local/share/applications/steam.desktop");
    if let Ok(text) = fs::read_to_string(&user) {
        return Some(text);
    }
    fs::read_to_string("/usr/share/applications/steam.desktop").ok()
}

#[cfg(not(windows))]
fn main_exec_line(text: &str) -> Option<String> {
    let mut in_desktop_entry = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if in_desktop_entry {
            if let Some(rest) = line.strip_prefix("Exec=") {
                return Some(rest.trim().to_string());
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn wrap_steam_desktop(launcher: &Path) {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let desktop_dir = home.join(".local/share/applications");
    let launcher_text = launcher.to_string_lossy();
    let effective = effective_desktop_text(&home).unwrap_or_default();
    if effective.contains(launcher_text.as_ref())
        || effective.contains("bin/freebooter-steam")
        || effective.contains("steam-freebooter-steam")
    {
        return;
    }

    let Some(exec) = main_exec_line(&effective) else {
        return;
    };
    // Only replace a stock Steam command. If another tool has wrapped Steam in a
    // custom way (for example a bridge launcher), do not clobber its chain.
    if !(exec.starts_with("/usr/bin/steam") || exec.starts_with("steam ")) {
        return;
    }

    let _ = fs::create_dir_all(&desktop_dir);
    let tmp = desktop_dir.join(".vigilante-tmp-steam.desktop");
    if fs::write(&tmp, format!("{}\n", effective.trim_end())).is_err() {
        return;
    }
    let quoted = desktop_quote_exec(launcher);
    if !desktop_file_edit_set_exec(&tmp, &format!("{quoted} %U")) {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if !desktop_file_validate(&tmp) {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if !install_desktop_file_atomic(&desktop_dir, "steam.desktop", &tmp, "vigilante-launcher") {
        let _ = fs::remove_file(&tmp);
        return;
    }
    let _ = Command::new("update-desktop-database")
        .arg(&desktop_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn autostart_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return Some(PathBuf::from(xdg).join("autostart"));
        }
    }
    dirs::home_dir().map(|h| h.join(".config/autostart"))
}

#[cfg(not(windows))]
fn install_autostart(launcher: &Path) {
    let Some(dir) = autostart_dir() else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    let target = dir.join("steam.desktop");
    let launcher_text = launcher.to_string_lossy();
    if let Ok(existing) = fs::read_to_string(&target) {
        if existing.contains(launcher_text.as_ref()) {
            return;
        }
    }
    let tmp = dir.join(".vigilante-tmp-steam.desktop");
    let quoted = desktop_quote_exec(launcher);
    let template = format!(
        "[Desktop Entry]\nType=Application\nName=Steam\nComment=Start Steam through Vigilante Launcher\nExec={quoted} -silent\nIcon=steam\nTerminal=false\nCategories=Network;FileTransfer;Game;\nX-GNOME-Autostart-enabled=true\n"
    );
    if fs::write(&tmp, template).is_err() {
        return;
    }
    if !desktop_file_edit_set_exec(&tmp, &format!("{quoted} -silent")) {
        let _ = fs::remove_file(&tmp);
        return;
    }
    if !desktop_file_validate(&tmp) {
        let _ = fs::remove_file(&tmp);
        return;
    }
    let _ = install_desktop_file_atomic(&dir, "steam.desktop", &tmp, "vigilante-launcher");
}

#[cfg(not(windows))]
fn cleanup_legacy_cef_files() {
    if let Some(home) = dirs::home_dir() {
        for path in [
            home.join(".steam/steam/.cef-enable-remote-debugging"),
            home.join(".local/share/Steam/.cef-enable-remote-debugging"),
        ] {
            if let Ok(text) = fs::read_to_string(&path) {
                if text.is_empty() || text.contains("freebooter") || text.contains("vigilante") {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
    let _ = fs::remove_file(data_dir().join("cef-debug-port"));
}

pub fn uninstall_public() -> Result<(), String> {
    #[cfg(windows)]
    {
        uninstall_windows()
    }
    #[cfg(not(windows))]
    {
        uninstall_linux()
    }
}

#[cfg(windows)]
fn uninstall_windows() -> Result<(), String> {
    let Some(root) = windows_steam_root() else {
        return Err("Steam installation was not found.".into());
    };
    let loader = root.join("hid.dll");
    if loader.exists() {
        if is_our_loader(&loader) {
            let _ = fs::remove_file(&loader);
            let backup = data_dir().join("backup").join("hid.dll");
            if backup.is_file() && is_our_loader(&backup) {
                let _ = fs::remove_file(&backup);
            } else if backup.is_file() {
                let _ = fs::copy(&backup, &loader);
            }
        } else {
            return Err(
                "The Steam hid.dll is not a Vigilante Launcher loader; refusing to remove it."
                    .into(),
            );
        }
    }
    let _ = fs::remove_file(root.join("vigilante_core.dll"));
    let _ = fs::remove_file(root.join("vigilante_eos.dll"));
    let _ = freebooter_core::windows_support::delete_value(RUN_KEY, "VigilanteLauncher");
    let _ = fs::remove_file(config_dir().join(VERSION_MARKER));
    let _ = fs::remove_file(data_dir().join("cef-debug-port"));
    Ok(())
}

#[cfg(not(windows))]
fn uninstall_linux() -> Result<(), String> {
    if dev_layout_present() {
        return Err("A steam-freebooter dev build is installed; refusing to remove it.".into());
    }
    let data = data_dir();
    let launcher = data.join(DEV_LAUNCHER);
    let _ = fs::remove_file(lib64_injector_path());
    let _ = fs::remove_file(data.join("lib32/sf-injector.so"));
    let _ = fs::remove_file(public_launcher_path());
    let _ = fs::remove_file(data.join("steam-freebooter-steam"));
    let _ = fs::remove_file(&launcher);
    let _ = fs::remove_file(config_dir().join(VERSION_MARKER));
    if let Some(dir) = autostart_dir() {
        let autostart = dir.join("steam.desktop");
        if let Ok(text) = fs::read_to_string(&autostart) {
            if text.contains("freebooter-steam") {
                let _ = fs::remove_file(&autostart);
            }
        }
    }
    cleanup_legacy_cef_files();
    if let Some(home) = dirs::home_dir() {
        let _ = fs::remove_file(home.join(".config/environment.d/10-steam-freebooter.conf"));
        let desktop_dir = home.join(".local/share/applications");
        let desktop = desktop_dir.join("steam.desktop");
        let backup = desktop_dir.join("steam.desktop.vigilante-launcher.bak");
        if let Ok(text) = fs::read_to_string(&desktop) {
            if text.contains(&launcher.to_string_lossy().to_string())
                || text.contains(&public_launcher_path().to_string_lossy().to_string())
            {
                if backup.exists() {
                    let _ = fs::rename(&backup, &desktop);
                } else {
                    let _ = fs::remove_file(&desktop);
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// config.yaml editing (line-based, preserves unrelated content/formatting)
// ---------------------------------------------------------------------------

fn entry_blocks(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim_end() == "Entries:") else {
        return Vec::new();
    };
    let mut blocks: Vec<String> = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in lines.iter().skip(start + 1) {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with("- ") && !trimmed.starts_with('-') {
            break;
        }
        if trimmed.starts_with("- ") || trimmed == "-" {
            if let Some(b) = current.take() {
                blocks.push(b.join("\n"));
            }
            current = Some(vec![line.to_string()]);
        } else if let Some(b) = current.as_mut() {
            b.push(line.to_string());
        }
    }
    if let Some(b) = current.take() {
        blocks.push(b.join("\n"));
    }
    blocks
}

fn settings_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines.iter().position(|l| l.trim_end() == "Settings:") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in lines.iter().skip(start + 1) {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with('-') {
            break;
        }
        out.push(*line);
    }
    out
}

fn block_is_non_steam(block: &str) -> bool {
    block
        .lines()
        .next()
        .map(|l| l.trim().starts_with("- kind: non_steam"))
        .unwrap_or(false)
}

fn block_id(block: &str) -> Option<i64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\s*id:\s*(\d+)\s*$").unwrap());
    block
        .lines()
        .find_map(|l| re.captures(l)?.get(1)?.as_str().parse().ok())
}

fn block_name(block: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"^\s*name:\s*"?(.*?)"?\s*$"#).unwrap());
    block.lines().find_map(|l| {
        let cap = re.captures(l)?;
        let value = cap[1].trim().trim_matches('"').trim();
        if value.is_empty() {
            None
        } else {
            Some(value.to_string())
        }
    })
}

fn yaml_quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Adds a `SteamEntry` to `config.yaml` `Entries` if not already present.
/// Existing entries (and their flags like `spacewar_fix` / `epic_fix` /
/// `force_offline`) are never rewritten.
pub fn add_entry(app_id: i64, name: Option<&str>) -> bool {
    if !installed() && !uses_freebooter(&SettingsService::load(), None) {
        return false;
    }
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let original = fs::read_to_string(&path).unwrap_or_default();
    let blocks = entry_blocks(&original);
    if let Some(block) = blocks.iter().find(|b| block_id(b) == Some(app_id)) {
        if block_name(block).is_none() {
            if let Some(name) = name.map(|n| n.trim()).filter(|n| !n.is_empty()) {
                if let Some(updated) = fill_entry_name(&original, app_id, name) {
                    let _ = paths::atomic_write_text(&path, &updated);
                    return true;
                }
            }
        }
        return false;
    }
    let updated = append_entry(
        &original,
        app_id,
        name.map(|s| s.trim()).filter(|s| !s.is_empty()),
    );
    let _ = fs::create_dir_all(lua_dir());
    let _ = paths::atomic_write_text(&path, &updated);
    true
}

fn fill_entry_name(text: &str, app_id: i64, name: &str) -> Option<String> {
    static ENTRY_ID_RE: OnceLock<Regex> = OnceLock::new();
    let entry_id_re = ENTRY_ID_RE.get_or_init(|| Regex::new(r"^\s*id:\s*(\d+)\s*$").unwrap());
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|l| l.trim_end() == "Entries:")?;
    let mut in_entry = false;
    let mut out: Vec<String> = Vec::new();
    let mut inserted = false;
    for (i, line) in lines.iter().enumerate() {
        if i <= start {
            out.push(line.to_string());
            continue;
        }
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with("- ") && !trimmed.starts_with('-') {
            if in_entry && !inserted {
                // Should not happen without id, but keep structure safe.
            }
            in_entry = false;
            out.push(line.to_string());
            continue;
        }
        if trimmed.starts_with("- ") || trimmed == "-" {
            in_entry = false;
        }
        if !in_entry {
            out.push(line.to_string());
            if trimmed.starts_with("- ") {
                // Look ahead to see if this block has our id and lacks a name.
                let mut j = i + 1;
                let mut block_id_match = false;
                let mut has_name = false;
                while j < lines.len() {
                    let l2 = lines[j];
                    let t2 = l2.trim();
                    let top2 = !l2.starts_with(' ') && !l2.starts_with('\t') && !t2.is_empty();
                    if top2 || t2.starts_with("- ") {
                        break;
                    }
                    if let Some(cap) = entry_id_re.captures(l2) {
                        if cap[1].parse::<i64>().ok() == Some(app_id) {
                            block_id_match = true;
                        }
                    }
                    if t2.starts_with("name:") {
                        has_name = true;
                    }
                    j += 1;
                }
                if block_id_match && !has_name {
                    out.push(format!("  name: \"{}\"", yaml_quote(name)));
                    inserted = true;
                } else if block_id_match {
                    in_entry = true;
                }
            }
        }
    }
    if inserted {
        Some(out.join("\n") + if text.ends_with('\n') { "\n" } else { "" })
    } else {
        None
    }
}

fn append_entry(text: &str, app_id: i64, name: Option<&str>) -> String {
    let entry_lines = {
        let mut v = vec!["- kind: steam".to_string(), format!("  id: {app_id}")];
        if let Some(name) = name {
            v.push(format!("  name: \"{}\"", yaml_quote(name)));
        }
        v
    };
    let mut lines: Vec<String> = if text.is_empty() {
        vec!["Entries:".to_string()]
    } else {
        text.lines().map(|s| s.to_string()).collect()
    };
    if let Some(entries_idx) = lines.iter().position(|l| {
        let t = l.trim_end();
        t == "Entries:" || t == "Entries: []"
    }) {
        if lines[entries_idx].trim_end() == "Entries: []" {
            lines[entries_idx] = "Entries:".to_string();
        }
        let mut end = lines.len();
        for (i, line) in lines.iter().enumerate().skip(entries_idx + 1) {
            let trimmed = line.trim();
            let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
            if is_top && !trimmed.starts_with("- ") && !trimmed.starts_with('-') {
                end = i;
                break;
            }
        }
        // Insert before trailing blank separator, if any.
        let mut insert_at = end;
        while insert_at > entries_idx + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        for (offset, l) in entry_lines.into_iter().enumerate() {
            lines.insert(insert_at + offset, l);
        }
    } else {
        lines.insert(0, "Entries:".to_string());
        for (offset, l) in entry_lines.into_iter().enumerate() {
            lines.insert(1 + offset, l);
        }
    }
    lines.join("\n") + "\n"
}

/// Removes the `kind: steam` entry for `app_id` from `config.yaml`.
pub fn remove_entry(app_id: i64) -> bool {
    let path = config_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    let Some(start) = lines
        .iter()
        .position(|l| l.trim_end() == "Entries:" || l.trim_end() == "Entries: []")
    else {
        return false;
    };
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut removed = false;
    while i < lines.len() {
        if i <= start {
            out.push(lines[i].to_string());
            i += 1;
            continue;
        }
        let line = lines[i];
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with("- ") && !trimmed.starts_with('-') {
            out.extend(lines[i..].iter().map(|s| s.to_string()));
            break;
        }
        if trimmed.starts_with("- ") || trimmed == "-" {
            let block_start = i;
            let mut j = i + 1;
            while j < lines.len() {
                let l2 = lines[j];
                let t2 = l2.trim();
                let top2 = !l2.starts_with(' ') && !l2.starts_with('\t') && !t2.is_empty();
                if top2 || t2.starts_with("- ") {
                    break;
                }
                j += 1;
            }
            let block = lines[block_start..j].join("\n");
            if !block_is_non_steam(&block) && block_id(&block) == Some(app_id) {
                removed = true;
                // Skip trailing blank line if it separated entries and next is boundary.
                i = j;
                continue;
            }
            out.extend(lines[block_start..j].iter().map(|s| s.to_string()));
            i = j;
            continue;
        }
        out.push(line.to_string());
        i += 1;
    }
    if !removed {
        return false;
    }
    // Collapse duplicate/leading blank lines around the removed slot conservatively.
    let mut cleaned: Vec<String> = Vec::new();
    for line in out {
        if line.trim().is_empty() && cleaned.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
            continue;
        }
        cleaned.push(line);
    }
    let updated = cleaned.join("\n") + "\n";
    let _ = paths::atomic_write_text(&path, &updated);
    true
}

#[derive(Debug, Clone, Default)]
pub struct EntryInfo {
    pub id: i64,
    pub name: Option<String>,
    pub is_steam: bool,
    pub force_offline: bool,
    pub spacewar_fix: bool,
    pub epic_fix: bool,
}

fn block_flag(block: &str, key: &str) -> bool {
    block.lines().any(|l| {
        let t = l.trim();
        t.strip_prefix(&format!("{key}:"))
            .map(|v| v.trim().trim_matches('"').eq_ignore_ascii_case("true"))
            .unwrap_or(false)
    })
}

/// Parses `config.yaml` `Entries` into lightweight structs for display.
pub fn read_entries() -> Vec<EntryInfo> {
    let text = fs::read_to_string(config_path()).unwrap_or_default();
    entry_blocks(&text)
        .into_iter()
        .filter_map(|block| {
            let non_steam = block_is_non_steam(&block);
            let id = block_id(&block)?;
            Some(EntryInfo {
                id,
                name: block_name(&block),
                is_steam: !non_steam,
                force_offline: block_flag(&block, "force_offline"),
                spacewar_fix: block_flag(&block, "spacewar_fix"),
                epic_fix: block_flag(&block, "epic_fix"),
            })
        })
        .collect()
}

fn find_steam_entry_range(lines: &[String], app_id: i64) -> Option<(usize, usize)> {
    let start = lines
        .iter()
        .position(|l| l.trim_end() == "Entries:" || l.trim_end() == "Entries: []")?;
    let mut i = start + 1;
    while i < lines.len() {
        let line = &lines[i];
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with('-') {
            break;
        }
        if trimmed.starts_with("- ") || trimmed == "-" {
            let block_start = i;
            let mut j = i + 1;
            while j < lines.len() {
                let l2 = &lines[j];
                let t2 = l2.trim();
                let top2 = !l2.starts_with(' ') && !l2.starts_with('\t') && !t2.is_empty();
                if top2 || t2.starts_with("- ") || t2 == "-" {
                    break;
                }
                j += 1;
            }
            let block = lines[block_start..j].join("\n");
            if !block_is_non_steam(&block) && block_id(&block) == Some(app_id) {
                return Some((block_start, j));
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

/// Toggles one of `force_offline`, `spacewar_fix`, `epic_fix` on a steam entry.
/// Returns false when the entry is missing or the key is not one of those flags.
pub fn set_entry_flag(app_id: i64, key: &str, enabled: bool) -> bool {
    if !matches!(key, "force_offline" | "spacewar_fix" | "epic_fix") {
        return false;
    }
    let path = config_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return false;
    };
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let Some((start, end)) = find_steam_entry_range(&lines, app_id) else {
        return false;
    };
    let key_prefix = format!("{key}:");
    let existing = (start + 1..end).find(|&i| lines[i].trim_start().starts_with(&key_prefix));
    match (existing, enabled) {
        (Some(i), true) => {
            let indent: String = lines[i]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            lines[i] = format!("{indent}{key}: true");
        }
        (Some(i), false) => {
            lines.remove(i);
        }
        (None, true) => {
            let indent = lines
                .get(start + 1)
                .map(|l| {
                    l.chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .collect::<String>()
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "  ".to_string());
            lines.insert(end, format!("{indent}{key}: true"));
            let _ = end;
        }
        (None, false) => return true,
    }
    let updated = lines.join("\n") + "\n";
    paths::atomic_write_text(&path, &updated).is_ok()
}

/// Adds entries for Lua files that don't yet have a `config.yaml` entry.
pub fn sync_entries_from_luas(items: &[(i64, Option<String>)]) {
    if !installed() {
        return;
    }
    for (app_id, name) in items {
        add_entry(*app_id, name.as_deref());
    }
}

pub fn sync_hubcap_key(key: Option<&str>) {
    let Some(key) = key.map(str::trim).filter(|k| !k.is_empty()) else {
        // Never erase a key the user configured directly in steam-freebooter.
        return;
    };
    write_hubcap_key(Some(key));
}

/// Explicitly clears the Hubcap key from steam-freebooter's config.
pub fn clear_hubcap_key() {
    write_hubcap_key(None);
}

fn write_hubcap_key(key: Option<&str>) {
    if !installed() {
        return;
    }
    let cfg_path = config_path();
    if let Some(parent) = cfg_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = fs::read_to_string(&cfg_path).unwrap_or_default();
    let updated = set_yaml_setting(&text, "Settings", "hubcap_api_key", key);
    if updated != text || !cfg_path.exists() {
        let _ = paths::atomic_write_text(&cfg_path, &updated);
    }
    // Newer dev builds also accept env vars via `.env`; mirror only if it exists.
    let env_path = config_dir().join(".env");
    if env_path.exists() {
        if let Ok(env_text) = fs::read_to_string(&env_path) {
            let new_env = set_env_line(&env_text, "FREEBOOTER_HUBCAP_API_KEY", key);
            if new_env != env_text {
                let _ = paths::atomic_write_text(&env_path, &new_env);
            }
        }
    }
}

pub fn set_yaml_setting(text: &str, table: &str, key: &str, value: Option<&str>) -> String {
    let rendered = value
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("\"{}\"", yaml_quote(v.trim())));
    set_yaml_setting_rendered(text, table, key, rendered)
}

fn set_yaml_setting_rendered(
    text: &str,
    table: &str,
    key: &str,
    rendered: Option<String>,
) -> String {
    let mut lines: Vec<String> = if text.is_empty() {
        vec!["Entries: []".into()]
    } else {
        text.lines().map(|s| s.to_string()).collect()
    };
    let table_header = format!("{table}:");
    let header_idx = lines.iter().position(|l| l.trim_end() == table_header);
    let Some(header_idx) = header_idx else {
        if let Some(v) = rendered {
            if !lines.is_empty() && !lines.last().unwrap().trim().is_empty() {
                lines.push(String::new());
            }
            lines.push(table_header);
            lines.push(format!("  {key}: {v}"));
        }
        return lines.join("\n") + "\n";
    };
    let mut end = lines.len();
    for (i, line) in lines.iter().enumerate().skip(header_idx + 1) {
        let trimmed = line.trim();
        let is_top = !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty();
        if is_top && !trimmed.starts_with('-') {
            end = i;
            break;
        }
    }
    let existing = (header_idx + 1..end).find(|&i| {
        let t = lines[i].trim_start();
        t.starts_with(&format!("{key}:"))
    });
    match (existing, rendered) {
        (Some(i), Some(v)) => lines[i] = format!("  {key}: {v}"),
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(v)) => lines.insert(header_idx + 1, format!("  {key}: {v}")),
        (None, None) => {}
    }
    lines.join("\n") + "\n"
}

/// Writes or clears a string setting into `config.yaml` `Settings`.
pub fn set_setting_string(key: &str, value: Option<&str>) -> bool {
    let path = config_path();
    let text = fs::read_to_string(&path).unwrap_or_default();
    let updated = set_yaml_setting(&text, "Settings", key, value);
    if updated == text && path.exists() {
        return false;
    }
    paths::atomic_write_text(&path, &updated).is_ok()
}

/// Writes a boolean setting into `config.yaml` `Settings` (unquoted YAML bool).
pub fn set_setting_bool(key: &str, value: bool) -> bool {
    let path = config_path();
    let text = fs::read_to_string(&path).unwrap_or_default();
    let updated = set_yaml_setting_rendered(&text, "Settings", key, Some(value.to_string()));
    if updated == text && path.exists() {
        return false;
    }
    paths::atomic_write_text(&path, &updated).is_ok()
}

/// Writes an integer setting into `config.yaml` `Settings`.
pub fn set_setting_int(key: &str, value: i64) -> bool {
    let path = config_path();
    let text = fs::read_to_string(&path).unwrap_or_default();
    let updated = set_yaml_setting_rendered(&text, "Settings", key, Some(value.to_string()));
    if updated == text && path.exists() {
        return false;
    }
    paths::atomic_write_text(&path, &updated).is_ok()
}

/// Recursively counts `.steamstub-backup` files left after DRM removal.
pub fn count_steamstub_backups(dir: &Path) -> usize {
    fn walk(dir: &Path) -> usize {
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut count = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += walk(&path);
            } else if path.to_string_lossy().ends_with(".steamstub-backup") {
                count += 1;
            }
        }
        count
    }
    if dir.is_dir() {
        walk(dir)
    } else {
        0
    }
}

fn set_env_line(text: &str, name: &str, value: Option<&str>) -> String {
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.starts_with(&format!("{name}=")) && !t.starts_with(&format!("export {name}="))
        })
        .map(|s| s.to_string())
        .collect();
    if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
        lines.push(format!("{name}={}", v.trim()));
    }
    lines.join("\n") + if lines.is_empty() { "" } else { "\n" }
}

// ---------------------------------------------------------------------------
// SteamStub DRM removal (copied minimal crate from steam-freebooter)
// ---------------------------------------------------------------------------

pub fn remove_steamstub_in_dir(install_dir: &Path) -> Result<steamstub_drm::ScanReport, String> {
    if !install_dir.is_dir() {
        return Err("Game folder not found. Is it installed?".into());
    }
    Ok(steamstub_drm::scan_directory(install_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_roundtrip_preserves_flags_and_other_entries() {
        let src = "Entries:\n- kind: steam\n  id: 4704690\n  name: \"MECCHA CHAMELEON\"\n  spacewar_fix: true\n  epic_fix: true\n- kind: non_steam\n  name: \"My Game\"\n  install_path: \"/games/foo\"\n  exe: \"./run.sh\"\n\nSettings:\n  disable_family_share_lock: true\n  play_not_owned_games: true\n";
        let added = append_entry(src, 2592160, Some("Dispatch"));
        assert!(added.contains("- kind: steam\n  id: 2592160\n  name: \"Dispatch\""));
        assert!(added.contains("  spacewar_fix: true"));
        assert!(added.contains("  play_not_owned_games: true"));
        // Adding an existing id is handled by add_entry; here verify parser.
        let blocks = entry_blocks(&added);
        assert_eq!(blocks.len(), 3);
        assert_eq!(block_id(&blocks[2]), Some(2592160));
        assert_eq!(block_name(&blocks[2]).as_deref(), Some("Dispatch"));
        // Appended entry lands before the blank line separating Entries/Settings.
        assert!(added.contains("- kind: steam\n  id: 2592160\n  name: \"Dispatch\"\n\nSettings:"));
    }

    #[test]
    fn yaml_hubcap_key_roundtrip() {
        let src = "Entries: []\n\nSettings:\n  play_not_owned_games: true\n  log_level: 2\n";
        let with = set_yaml_setting(src, "Settings", "hubcap_api_key", Some("smm_abc"));
        assert!(with.contains("Entries: []"));
        assert!(with.contains("  hubcap_api_key: \"smm_abc\"\n"));
        let changed = set_yaml_setting(&with, "Settings", "hubcap_api_key", Some("smm_def"));
        assert!(changed.contains("hubcap_api_key: \"smm_def\""));
        let removed = set_yaml_setting(&changed, "Settings", "hubcap_api_key", None);
        assert!(!removed.contains("hubcap_api_key"));
        assert!(removed.contains("  log_level: 2"));
        let booled = set_yaml_setting_rendered(
            src,
            "Settings",
            "play_not_owned_games",
            Some("false".into()),
        );
        assert!(booled.contains("  play_not_owned_games: false\n"));
        assert!(booled.contains("  log_level: 2\n"));
    }
}
