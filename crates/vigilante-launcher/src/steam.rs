//! Linux Steam discovery, library inspection and process control.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;

use crate::settings::SettingsService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledGame {
    pub app_id: i64,
    pub name: String,
    pub install_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoaderHint {
    #[default]
    SteamFreebooter,
    SlsSteam,
    None,
}

/// Auto-detects a native Steam install.
pub fn detect_steam_path() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for var in [
        "STEAM_DIR",
        "STEAM_ROOT",
        "STEAM_COMPAT_CLIENT_INSTALL_PATH",
        "VIGILANTE_STEAM_DIR",
    ] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                candidates.push(PathBuf::from(v));
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(path) = freebooter_core::windows_support::steam_path_from_registry() {
            candidates.push(path);
        }
        for (var, suffix) in [
            ("ProgramFiles(x86)", "Steam"),
            ("ProgramFiles", "Steam"),
            ("LOCALAPPDATA", "Steam"),
        ] {
            if let Ok(base) = std::env::var(var) {
                if !base.trim().is_empty() {
                    candidates.push(PathBuf::from(base).join(suffix));
                }
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        #[cfg(not(windows))]
        {
            candidates.push(home.join(".local/share/Steam"));
            candidates.push(home.join(".steam/steam"));
            candidates.push(home.join(".steam/root"));
            candidates.push(home.join(".var/app/com.valvesoftware.Steam/data/Steam"));
            candidates.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        }
        #[cfg(windows)]
        {
            candidates.push(home.join("AppData/Local/Steam"));
            candidates.push(home.join("Program Files (x86)/Steam"));
        }
    }
    if let Ok(data) = std::env::var("XDG_DATA_HOME") {
        candidates.push(PathBuf::from(data).join("Steam"));
    }
    candidates
        .into_iter()
        .map(|p| normalize_path(&p))
        .find(|p| is_valid_steam(p))
}

pub fn normalize_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    // Expand a leading ~ for user-supplied paths.
    if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    let resolved = fs::canonicalize(trimmed).unwrap_or_else(|_| PathBuf::from(trimmed));
    #[cfg(windows)]
    {
        let text = resolved.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
    }
    resolved
}

pub fn effective_steam_path(settings: &SettingsService) -> Option<PathBuf> {
    match settings.steam_path_override() {
        Some(p) => Some(normalize_path(Path::new(&p))),
        None => detect_steam_path(),
    }
}

pub fn steam_launcher_path(root: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        return root.join("Steam.exe");
    }
    #[cfg(not(windows))]
    {
        let sh = root.join("steam.sh");
        if sh.exists() {
            return sh;
        }
        let bin = root.join("steam");
        if bin.exists() {
            return bin;
        }
        sh
    }
}

pub fn is_valid_steam(root: &Path) -> bool {
    if !root.is_dir() {
        return false;
    }
    #[cfg(windows)]
    {
        root.join("Steam.exe").exists()
            || root.join("steam.exe").exists()
            || root.join("steamclient64.dll").exists()
    }
    #[cfg(not(windows))]
    {
        root.join("steam.sh").exists()
            || root.join("steam").exists()
            || (root.join("linux64/steamclient.so").exists() && root.join("steamapps").is_dir())
    }
}

pub fn st_plug_in_dir(root: &Path) -> PathBuf {
    root.join("config").join("stplug-in")
}

pub fn depot_cache_dir(root: &Path) -> PathBuf {
    root.join("depotcache")
}

pub fn legacy_depot_cache_dir(root: &Path) -> PathBuf {
    root.join("config").join("depotcache")
}

pub fn config_vdf_path(root: &Path) -> PathBuf {
    root.join("config").join("config.vdf")
}

pub fn steamui_dir(root: &Path) -> PathBuf {
    root.join("steamui")
}

pub fn steam_freebooter_data_dir() -> PathBuf {
    crate::freebooter::data_dir()
}

pub fn steam_freebooter_lua_dir() -> PathBuf {
    crate::freebooter::lua_dir()
}

pub fn steam_freebooter_config_path() -> PathBuf {
    crate::freebooter::config_path()
}

/// Detects whether steam-freebooter is present at all (legacy public build or
/// the newer `bin/freebooter-steam` layout).
pub fn has_steam_freebooter() -> bool {
    crate::freebooter::installed()
}

/// Detects which Linux unlocker backend is present.
pub fn detect_loader_hint(root: Option<&Path>) -> LoaderHint {
    if has_steam_freebooter() {
        return LoaderHint::SteamFreebooter;
    }
    if let Some(home) = dirs::home_dir() {
        if home.join(".local/share/SLSsteam").exists() {
            return LoaderHint::SlsSteam;
        }
    }
    if let Some(root) = root {
        if root.join("SLSsteam").exists() || root.join("libSLSsteam.so").exists() {
            return LoaderHint::SlsSteam;
        }
    }
    LoaderHint::None
}

fn path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"path"\s*"([^"]+)""#).unwrap())
}
fn install_dir_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"installdir"\s*"([^"]+)""#).unwrap())
}
fn app_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"appid"\s*"(\d+)""#).unwrap())
}
fn name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)"name"\s*"([^"]*)""#).unwrap())
}

fn unescape_vdf(s: &str) -> String {
    s.replace("\\\\", "\\")
}

/// Returns the Steam root plus every library root from libraryfolders.vdf.
pub fn library_roots(steam_root: &Path) -> Vec<PathBuf> {
    let mut roots = vec![steam_root.to_path_buf()];
    let candidates = [
        steam_root.join("steamapps").join("libraryfolders.vdf"),
        steam_root.join("config").join("libraryfolders.vdf"),
    ];
    for path in candidates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for cap in path_re().captures_iter(&text) {
            let raw = unescape_vdf(&cap[1]);
            let p = PathBuf::from(&raw);
            if p != steam_root && p.is_dir() && !roots.iter().any(|r| r == &p) {
                roots.push(p);
            }
        }
    }
    roots
}

pub fn enumerate_installed(steam_root: &Path) -> Vec<InstalledGame> {
    let mut out = Vec::new();
    for root in library_roots(steam_root) {
        let steamapps = root.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Some(appid_cap) = app_id_re().captures(&text) else {
                continue;
            };
            let Ok(app_id) = appid_cap[1].parse::<i64>() else {
                continue;
            };
            let Some(dir_cap) = install_dir_re().captures(&text) else {
                continue;
            };
            let install = steamapps.join("common").join(unescape_vdf(&dir_cap[1]));
            if !install.is_dir() {
                continue;
            }
            let game_name = name_re()
                .captures(&text)
                .map(|c| c[1].to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| app_id.to_string());
            out.push(InstalledGame {
                app_id,
                name: game_name,
                install_dir: install,
            });
        }
    }
    out
}

pub fn get_install_dir(steam_root: &Path, app_id: i64) -> Option<PathBuf> {
    for root in library_roots(steam_root) {
        let steamapps = root.join("steamapps");
        let acf = steamapps.join(format!("appmanifest_{app_id}.acf"));
        let Ok(text) = fs::read_to_string(&acf) else {
            continue;
        };
        if let Some(cap) = install_dir_re().captures(&text) {
            let dir = steamapps.join("common").join(unescape_vdf(&cap[1]));
            if dir.is_dir() {
                return Some(dir);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppInstallFingerprint {
    pub fully_installed: bool,
    pub manifest_len: u64,
    pub manifest_modified_nanos: u128,
}

/// Snapshot of an appmanifest's installed state/fingerprint so background
/// DRM-removal watchers can scan once a Steam download completes or updates.
pub fn app_install_state(steam_root: &Path, app_id: i64) -> Option<AppInstallFingerprint> {
    for root in library_roots(steam_root) {
        let acf = root
            .join("steamapps")
            .join(format!("appmanifest_{app_id}.acf"));
        let Ok(text) = fs::read_to_string(&acf) else {
            continue;
        };
        let flags = text
            .lines()
            .find_map(|line| {
                let trimmed = line.trim_start();
                if !trimmed.starts_with("\"StateFlags\"") {
                    return None;
                }
                let rest = &trimmed["\"StateFlags\"".len()..];
                let q1 = rest.find('"')?;
                let q2 = rest[q1 + 1..].find('"')?;
                rest[q1 + 1..q1 + 1 + q2].trim().parse::<u32>().ok()
            })
            .unwrap_or(0);
        let meta = fs::metadata(&acf).ok();
        let manifest_len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let manifest_modified_nanos = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        return Some(AppInstallFingerprint {
            fully_installed: flags & 4 != 0,
            manifest_len,
            manifest_modified_nanos,
        });
    }
    None
}

#[cfg(not(windows))]
pub fn is_steam_running() -> bool {
    let Ok(entries) = fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let comm_path = entry.path().join("comm");
        if let Ok(comm) = fs::read_to_string(comm_path) {
            let comm = comm.trim();
            if comm == "steam" {
                return true;
            }
        }
        if let Ok(cmd) = fs::read(entry.path().join("cmdline")) {
            // Only match the main Steam client, not wine/proton helpers.
            let first = cmd.split(|b| *b == 0).next().unwrap_or_default();
            if let Ok(first) = std::str::from_utf8(first) {
                if Path::new(first).file_name().and_then(|s| s.to_str()) == Some("steam") {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(windows)]
fn windows_steam_pids() -> Vec<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == -1isize as *mut std::ffi::c_void {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case("steam.exe")
                    && entry.th32ProcessID != std::process::id()
                {
                    out.push(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    out
}

#[cfg(windows)]
pub fn is_steam_running() -> bool {
    !windows_steam_pids().is_empty()
}

#[cfg(not(windows))]
pub fn stop_steam() {
    let _ = Command::new("pkill")
        .args(["-TERM", "-x", "steam"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) && is_steam_running() {
        std::thread::sleep(Duration::from_millis(200));
    }
    if is_steam_running() {
        let _ = Command::new("pkill")
            .args(["-KILL", "-x", "steam"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(windows)]
fn windows_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(program);
    // CREATE_NO_WINDOW: GUI builds should not flash console windows.
    cmd.creation_flags(0x0800_0000);
    cmd
}

#[cfg(windows)]
pub fn stop_steam() {
    // Ask Steam windows to close first; taskkill without /F posts WM_CLOSE.
    let _ = windows_command("taskkill")
        .args(["/IM", "steam.exe", "/T"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) && is_steam_running() {
        std::thread::sleep(Duration::from_millis(200));
    }
    if is_steam_running() {
        let _ = windows_command("taskkill")
            .args(["/F", "/IM", "steam.exe", "/T"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) && is_steam_running() {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

#[cfg(not(windows))]
pub fn start_steam(root: &Path) -> bool {
    // Prefer the steam-freebooter launcher so Steam always starts injected.
    if let Some(launcher) = crate::freebooter::launcher_path() {
        if Command::new(&launcher)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return true;
        }
    }
    let launcher = steam_launcher_path(root);
    if !launcher.exists() {
        return false;
    }
    Command::new(&launcher)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(windows)]
pub fn start_steam(root: &Path) -> bool {
    let launcher = root.join("Steam.exe");
    if !launcher.is_file() {
        return false;
    }
    use std::os::windows::process::CommandExt;
    Command::new(&launcher)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0000_0008) // DETACHED_PROCESS: let Steam own its window lifetime
        .spawn()
        .is_ok()
}

pub fn restart_steam(root: &Path) -> bool {
    stop_steam();
    start_steam(root)
}

pub fn open_url(url: &str) -> bool {
    open::that_detached(url).is_ok()
}

pub fn reveal_in_file_manager(path: &Path) -> bool {
    if path.is_file() {
        // Prefer selecting the file where supported, otherwise open parent.
        if let Some(parent) = path.parent() {
            return open::that_detached(parent).is_ok();
        }
    }
    open::that_detached(path).is_ok()
}

/// Extract `appid -> DecryptionKey` pairs from Steam's config.vdf.
/// Mirrors `DonateKeysService.ExtractKeys`.
pub fn extract_decryption_keys(content: &str) -> Vec<(String, String)> {
    #[derive(Debug)]
    enum Node {
        Leaf(String),
        Table(std::collections::BTreeMap<String, Node>),
    }
    fn is_valid_pair(appid: &str, key: &str) -> bool {
        let appid_ok =
            !appid.is_empty() && appid.len() <= 10 && appid.bytes().all(|b| b.is_ascii_digit());
        let key_ok = key.len() == 64 && key.bytes().all(|b| b.is_ascii_alphanumeric());
        appid_ok && key_ok
    }
    fn insert(
        root: &mut std::collections::BTreeMap<String, Node>,
        path: &[String],
        key: String,
        node: Node,
    ) {
        let mut cur = root;
        for p in path {
            let entry = cur
                .entry(p.clone())
                .or_insert_with(|| Node::Table(std::collections::BTreeMap::new()));
            if let Node::Table(t) = entry {
                cur = t;
            } else {
                return;
            }
        }
        cur.insert(key, node);
    }
    fn walk(node: &std::collections::BTreeMap<String, Node>, out: &mut Vec<(String, String)>) {
        for (name, value) in node {
            if let Node::Table(t) = value {
                if let Some(Node::Leaf(key)) = t.get("DecryptionKey") {
                    if is_valid_pair(name, key) {
                        out.push((name.clone(), key.clone()));
                    }
                } else {
                    walk(t, out);
                }
            }
        }
    }

    let mut root: std::collections::BTreeMap<String, Node> = std::collections::BTreeMap::new();
    let mut path: Vec<String> = Vec::new();
    let bytes = content.as_bytes();
    let mut i = 0usize;
    let mut pending: Option<String> = None;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i = content[i..]
                .find('\n')
                .map(|p| i + p + 1)
                .unwrap_or(bytes.len());
            continue;
        }
        match c {
            '"' => {
                let Some(end_rel) = content[i + 1..].find('"') else {
                    break;
                };
                let end = i + 1 + end_rel;
                let token = content[i + 1..end].to_string();
                i = end + 1;
                if let Some(key) = pending.take() {
                    insert(&mut root, &path, key, Node::Leaf(token));
                } else {
                    pending = Some(token);
                }
            }
            '{' => {
                if let Some(key) = pending.take() {
                    path.push(key);
                }
                i += 1;
            }
            '}' => {
                path.pop();
                i += 1;
            }
            _ => i += 1,
        }
    }
    let mut out = Vec::new();
    walk(&root, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_depot_keys_from_config_vdf() {
        let key = "a".repeat(64);
        let vdf = format!(
            "\"InstallConfigStore\"\n{{\n\t\"Software\"\n\t{{\n\t\t\"Valve\"\n\t\t{{\n\t\t\t\"Steam\"\n\t\t\t{{\n\t\t\t\t\"depots\"\n\t\t\t\t{{\n\t\t\t\t\t\"123456\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"{key}\"\n\t\t\t\t\t}}\n\t\t\t\t}}\n\t\t\t}}\n\t\t}}\n\t}}\n}}\n"
        );
        let keys = extract_decryption_keys(&vdf);
        assert_eq!(keys, vec![("123456".to_string(), key)]);
    }
}
