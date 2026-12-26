use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::RuntimeIndex;

pub const DEFAULT_CONFIG: &str = include_str!("../assets/default.yaml");
pub const LUA_SUBDIR: &str = "lua";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(rename = "Entries", default)]
    pub entries: Vec<Entry>,
    #[serde(rename = "Settings", default)]
    pub settings: Settings,
}

impl Config {
    pub fn apply_to_index(&self, index: &RuntimeIndex) {
        index.set_configured_apps(self.all_app_ids());
    }

    pub fn all_app_ids(&self) -> Vec<u32> {
        let mut out: Vec<_> = self
            .entries
            .iter()
            .map(|entry| match entry {
                Entry::Steam(entry) => entry.id,
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn has_app_id(&self, app_id: u32) -> bool {
        self.entries.iter().any(|entry| match entry {
            Entry::Steam(entry) => entry.id == app_id,
        })
    }

    pub fn add_app(&mut self, app_id: u32) {
        if !self.has_app_id(app_id) {
            self.entries.push(Entry::Steam(SteamEntry::new(app_id)));
        }
    }

    pub fn remove_app(&mut self, app_id: u32) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| match entry {
            Entry::Steam(entry) => entry.id != app_id,
        });
        self.entries.len() != before
    }

    pub fn set_force_offline(&mut self, app_id: u32, value: bool) {
        self.steam_entry_mut(app_id).force_offline = value;
    }

    pub fn set_spacewar_fix(&mut self, app_id: u32, value: bool) {
        self.steam_entry_mut(app_id).spacewar_fix = value;
    }

    pub fn set_epic_fix(&mut self, app_id: u32, value: bool) {
        self.steam_entry_mut(app_id).epic_fix = value;
    }

    pub fn set_app_name(&mut self, app_id: u32, value: impl Into<String>) {
        self.steam_entry_mut(app_id).name = Some(value.into());
    }

    fn steam_entry_mut(&mut self, app_id: u32) -> &mut SteamEntry {
        if let Some(index) = self.entries.iter().position(|entry| match entry {
            Entry::Steam(entry) => entry.id == app_id,
        }) {
            match &mut self.entries[index] {
                Entry::Steam(entry) => return entry,
            }
        }

        self.entries.push(Entry::Steam(SteamEntry::new(app_id)));
        let Some(Entry::Steam(entry)) = self.entries.last_mut() else {
            unreachable!("just pushed steam entry");
        };
        entry
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    Steam(SteamEntry),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SteamEntry {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force_offline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spacewar_fix: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub epic_fix: bool,
}

impl SteamEntry {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_true")]
    pub disable_family_share_lock: bool,
    #[serde(default)]
    pub play_not_owned_games: bool,
    #[serde(default = "default_log_level")]
    pub log_level: u8,
    #[serde(default)]
    pub extended_logging: bool,
    #[serde(default, skip_serializing)]
    pub hubcap_api_key: Option<String>,
    #[serde(default, skip_serializing)]
    pub ryuu_api_key: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            disable_family_share_lock: true,
            play_not_owned_games: true,
            log_level: default_log_level(),
            extended_logging: false,
            hubcap_api_key: None,
            ryuu_api_key: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    #[error("yaml parse error: {0}")]
    Yaml(#[from] serde_yaml::Error),
    #[error("could not determine home directory")]
    NoHome,
}

pub fn default_config() -> Config {
    serde_yaml::from_str(DEFAULT_CONFIG).expect("embedded default config must parse")
}

pub fn load_or_create(path: &Path) -> Result<Config, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(serde_yaml::from_str(&text)?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            atomic_write(path, DEFAULT_CONFIG.as_bytes())?;
            Ok(default_config())
        }
        Err(err) => Err(err.into()),
    }
}

pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError> {
    let yaml = serde_yaml::to_string(config)?;
    atomic_write(path, yaml.as_bytes())?;
    Ok(())
}

pub fn config_dir() -> Result<PathBuf, ConfigError> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_CONFIG_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("APPDATA") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        let home = std::env::var_os("USERPROFILE").ok_or(ConfigError::NoHome)?;
        return Ok(PathBuf::from(home)
            .join("AppData")
            .join("Roaming")
            .join("steam-freebooter"));
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        let home = std::env::var_os("HOME").ok_or(ConfigError::NoHome)?;
        Ok(PathBuf::from(home).join(".config/steam-freebooter"))
    }
}

pub fn data_dir() -> Result<PathBuf, ConfigError> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        if let Some(dir) = std::env::var_os("APPDATA") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        let home = std::env::var_os("USERPROFILE").ok_or(ConfigError::NoHome)?;
        return Ok(PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("steam-freebooter"));
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        let home = std::env::var_os("HOME").ok_or(ConfigError::NoHome)?;
        Ok(PathBuf::from(home).join(".local/share/steam-freebooter"))
    }
}

/// Persistent state directory (crash guard, caches).
pub fn state_dir() -> Result<PathBuf, ConfigError> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_STATE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        return Ok(data_dir()?.join("state"));
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = std::env::var_os("XDG_STATE_HOME") {
            return Ok(PathBuf::from(dir).join("steam-freebooter"));
        }
        let home = std::env::var_os("HOME").ok_or(ConfigError::NoHome)?;
        Ok(PathBuf::from(home).join(".local/state/steam-freebooter"))
    }
}

/// Canonical event log location used by the client core and desktop app.
pub fn event_log_path() -> Result<PathBuf, ConfigError> {
    if let Some(path) = std::env::var_os("FREEBOOTER_EVENT_LOG") {
        return Ok(PathBuf::from(path));
    }
    #[cfg(windows)]
    {
        Ok(data_dir()?.join("logs").join("events.jsonl"))
    }
    #[cfg(not(windows))]
    {
        Ok(state_dir()?.join("events.jsonl"))
    }
}

/// Directory for cached per-build pattern files downloaded from the public
/// pattern channel.
pub fn pattern_cache_dir() -> Result<PathBuf, ConfigError> {
    Ok(data_dir()?.join("patterns").join("steamclient"))
}

pub fn default_config_path() -> Result<PathBuf, ConfigError> {
    Ok(config_dir()?.join("config.yaml"))
}

pub fn provider_env_path() -> Result<PathBuf, ConfigError> {
    if let Some(path) = std::env::var_os("FREEBOOTER_ENV_FILE") {
        return Ok(PathBuf::from(path));
    }
    Ok(config_dir()?.join(".env"))
}

pub fn load_provider_env_file() -> Result<(), ConfigError> {
    let path = provider_env_path()?;
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    load_provider_env_text(&text);
    Ok(())
}

pub fn default_lua_dir() -> Result<PathBuf, ConfigError> {
    Ok(config_dir()?.join(LUA_SUBDIR))
}

pub fn default_steam_dir() -> Result<PathBuf, ConfigError> {
    if let Some(dir) = std::env::var_os("FREEBOOTER_STEAM_DIR") {
        return Ok(PathBuf::from(dir));
    }
    #[cfg(windows)]
    {
        if let Some(path) = crate::windows_support::steam_path_from_registry() {
            if path.is_dir() {
                return Ok(path);
            }
        }
        for key in ["STEAM_DIR", "STEAM_ROOT", "VIGILANTE_STEAM_DIR"] {
            if let Some(dir) = std::env::var_os(key) {
                let path = PathBuf::from(dir);
                if path.is_dir() {
                    return Ok(path);
                }
            }
        }
        for (var, suffix) in [
            ("ProgramFiles(x86)", "Steam"),
            ("ProgramFiles", "Steam"),
            ("LOCALAPPDATA", "Steam"),
        ] {
            if let Some(base) = std::env::var_os(var) {
                let path = PathBuf::from(base).join(suffix);
                if path.is_dir() {
                    return Ok(path);
                }
            }
        }
        let home = std::env::var_os("USERPROFILE").ok_or(ConfigError::NoHome)?;
        Ok(PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join("Steam"))
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").ok_or(ConfigError::NoHome)?;
        let steam = PathBuf::from(&home).join(".steam/steam");
        if steam.exists() {
            return Ok(steam);
        }
        Ok(PathBuf::from(home).join(".local/share/Steam"))
    }
}

pub fn hubcap_api_key(config: &Config) -> Option<String> {
    std::env::var("FREEBOOTER_HUBCAP_API_KEY")
        .or_else(|_| std::env::var("HUBCAP_API_KEY"))
        .ok()
        .filter(|key| !key.trim().is_empty())
        .or_else(|| config.settings.hubcap_api_key.clone())
}

pub fn ryuu_api_key(config: &Config) -> Option<String> {
    std::env::var("FREEBOOTER_RYUU_API_KEY")
        .or_else(|_| std::env::var("RYUU_API_KEY"))
        .ok()
        .filter(|key| !key.trim().is_empty())
        .or_else(|| config.settings.ryuu_api_key.clone())
}

fn load_provider_env_text(text: &str) {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "FREEBOOTER_HUBCAP_API_KEY"
            | "HUBCAP_API_KEY"
            | "FREEBOOTER_RYUU_API_KEY"
            | "RYUU_API_KEY"
                if std::env::var_os(key.trim()).is_none() =>
            {
                std::env::set_var(key.trim(), value.trim());
            }
            _ => {}
        }
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp = path.with_extension("sf-tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, path)?;
    Ok(())
}

fn default_true() -> bool {
    true
}

fn default_log_level() -> u8 {
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn default_config_contains_requested_app() {
        let config = default_config();

        assert!(config.has_app_id(2592160));
        assert_eq!(config.all_app_ids(), vec![2592160]);
        assert!(config.settings.play_not_owned_games);
        assert_eq!(config.settings.hubcap_api_key, None);
        assert_eq!(config.settings.ryuu_api_key, None);
    }

    #[test]
    fn config_applies_to_runtime_index() {
        let config = default_config();
        let index = RuntimeIndex::new();

        config.apply_to_index(&index);

        assert!(index.is_app_unlocked(2592160));
        assert_eq!(index.managed_app_ids(), vec![2592160]);
    }

    #[test]
    fn load_or_create_writes_default_without_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");

        let config = load_or_create(&path).unwrap();
        let text = fs::read_to_string(path).unwrap();

        assert!(config.has_app_id(2592160));
        assert!(text.contains("2592160"));
        assert!(!text.contains("hubcap_api_key"));
        assert!(!text.contains("ryuu_api_key"));
    }

    #[test]
    fn save_does_not_persist_provider_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut config = Config::default();
        config.settings.hubcap_api_key = Some("hubcap-test-key".to_string());
        config.settings.ryuu_api_key = Some("ryuu-test-key".to_string());

        save(&path, &config).unwrap();
        let text = fs::read_to_string(path).unwrap();

        assert!(!text.contains("hubcap-test-key"));
        assert!(!text.contains("ryuu-test-key"));
        assert!(!text.contains("hubcap_api_key"));
        assert!(!text.contains("ryuu_api_key"));
    }

    #[test]
    fn provider_env_loader_sets_only_provider_keys_without_overriding_env() {
        let _lock = ENV_LOCK.lock().unwrap();
        std::env::remove_var("FREEBOOTER_HUBCAP_API_KEY");
        std::env::remove_var("FREEBOOTER_RYUU_API_KEY");
        std::env::set_var("RYUU_API_KEY", "existing");

        load_provider_env_text(
            r#"
# ignored
FREEBOOTER_HUBCAP_API_KEY=hubcap-test
FREEBOOTER_RYUU_API_KEY=ryuu-test
RYUU_API_KEY=file-should-not-win
OTHER_KEY=ignored
"#,
        );

        assert_eq!(
            std::env::var("FREEBOOTER_HUBCAP_API_KEY").unwrap(),
            "hubcap-test"
        );
        assert_eq!(
            std::env::var("FREEBOOTER_RYUU_API_KEY").unwrap(),
            "ryuu-test"
        );
        assert_eq!(std::env::var("RYUU_API_KEY").unwrap(), "existing");
        assert!(std::env::var("OTHER_KEY").is_err());

        std::env::remove_var("FREEBOOTER_HUBCAP_API_KEY");
        std::env::remove_var("FREEBOOTER_RYUU_API_KEY");
        std::env::remove_var("RYUU_API_KEY");
    }

    #[test]
    fn add_and_remove_app_round_trip() {
        let mut config = Config::default();

        config.add_app(10);
        config.add_app(10);
        config.set_spacewar_fix(10, true);
        config.set_app_name(10, "Example");

        assert_eq!(config.all_app_ids(), vec![10]);
        assert!(config.remove_app(10));
        assert!(!config.remove_app(10));
        assert!(config.all_app_ids().is_empty());
    }
}
