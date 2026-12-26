use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::models::AppSettings;
use crate::paths;

#[derive(Clone)]
pub struct SettingsService {
    path: PathBuf,
    inner: Arc<RwLock<AppSettings>>,
}

impl SettingsService {
    pub fn load() -> Self {
        let dir = paths::config_dir();
        let path = dir.join("settings.json");
        let bak = dir.join("settings.json.bak");
        let mut settings = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .or_else(|| {
                fs::read_to_string(&bak)
                    .ok()
                    .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            })
            .unwrap_or_default();
        if settings.steam_path_override.is_some()
            && settings
                .steam_path_override
                .as_ref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(false)
        {
            settings.steam_path_override = None;
        }
        Self {
            path,
            inner: Arc::new(RwLock::new(settings)),
        }
    }

    pub fn from_path(path: PathBuf) -> Self {
        let settings = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppSettings>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Arc::new(RwLock::new(settings)),
        }
    }

    pub fn snapshot(&self) -> AppSettings {
        self.inner.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn mutate<F: FnOnce(&mut AppSettings)>(&self, f: F) {
        let mut guard = match self.inner.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard);
        self.save_locked(&guard);
    }

    fn save_locked(&self, s: &AppSettings) {
        const KEYS: [&str; 19] = [
            "SteamPathOverride",
            "SelectedMode",
            "AutoUpdateApps",
            "DonateKeys",
            "ManagePageSize",
            "FixesPageSize",
            "BuildsPageSize",
            "Language",
            "HubcapApiKey",
            "RyuuApiKey",
            "DepotBoxApiKey",
            "SteamToolsToken",
            "GitHubToken",
            "StartWithWindows",
            "MinimizeToTray",
            "FastFetch",
            "WindowTint",
            "DnsMode",
            "ExtraSources",
        ];
        let value = serde_json::to_value(s).unwrap_or_default();
        let any = KEYS
            .iter()
            .any(|k| value.get(*k).map(|v| !v.is_null()).unwrap_or(false));
        if !any {
            for p in [
                self.path.clone(),
                PathBuf::from(format!("{}.bak", self.path.display())),
                PathBuf::from(format!("{}.tmp", self.path.display())),
            ] {
                let _ = fs::remove_file(p);
            }
            return;
        }
        if let Ok(text) = serde_json::to_string_pretty(s) {
            let _ = paths::atomic_write_text(&self.path, &text);
        }
    }

    // ---- strongly typed accessors matching SettingsService.cs ----

    pub fn steam_path_override(&self) -> Option<String> {
        self.snapshot().steam_path_override
    }
    pub fn set_steam_path_override(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.steam_path_override = v);
    }

    pub fn selected_mode(&self) -> Option<String> {
        self.snapshot().selected_mode
    }
    pub fn set_selected_mode(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.selected_mode = v);
    }

    pub fn auto_update_apps(&self) -> bool {
        self.snapshot().auto_update_apps.unwrap_or(true)
    }
    pub fn set_auto_update_apps(&self, value: bool) {
        self.mutate(|s| s.auto_update_apps = Some(value));
    }

    pub fn donate_keys(&self) -> bool {
        self.snapshot().donate_keys.unwrap_or(false)
    }
    pub fn set_donate_keys(&self, value: bool) {
        self.mutate(|s| s.donate_keys = Some(value));
    }

    pub fn manage_page_size(&self) -> i32 {
        self.snapshot().manage_page_size.unwrap_or(24)
    }
    pub fn set_manage_page_size(&self, value: i32) {
        self.mutate(|s| s.manage_page_size = Some(value));
    }
    pub fn fixes_page_size(&self) -> i32 {
        self.snapshot().fixes_page_size.unwrap_or(24)
    }
    pub fn set_fixes_page_size(&self, value: i32) {
        self.mutate(|s| s.fixes_page_size = Some(value));
    }
    pub fn builds_page_size(&self) -> i32 {
        self.snapshot().builds_page_size.unwrap_or(10)
    }
    pub fn set_builds_page_size(&self, value: i32) {
        self.mutate(|s| s.builds_page_size = Some(value));
    }

    pub fn language(&self) -> Option<String> {
        self.snapshot().language
    }
    pub fn set_language(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.language = v);
    }

    pub fn hubcap_api_key(&self) -> Option<String> {
        self.snapshot().hubcap_api_key
    }
    pub fn set_hubcap_api_key(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.hubcap_api_key = v);
    }

    pub fn ryuu_api_key(&self) -> Option<String> {
        self.snapshot()
            .ryuu_api_key
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    pub fn set_ryuu_api_key(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.ryuu_api_key = v);
    }

    pub fn depotbox_api_key(&self) -> Option<String> {
        self.snapshot()
            .depotbox_api_key
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    pub fn set_depotbox_api_key(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.depotbox_api_key = v);
    }

    pub fn steamtools_token(&self) -> Option<String> {
        self.snapshot()
            .steamtools_token
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    pub fn set_steamtools_token(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.steamtools_token = v);
    }

    pub fn github_token(&self) -> Option<String> {
        self.snapshot()
            .github_token
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
    pub fn set_github_token(&self, value: Option<String>) {
        let v = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.mutate(|s| s.github_token = v);
    }

    pub fn minimize_to_tray(&self) -> bool {
        self.snapshot().minimize_to_tray.unwrap_or(false)
    }
    pub fn set_minimize_to_tray(&self, value: bool) {
        self.mutate(|s| s.minimize_to_tray = Some(value));
    }

    pub fn fast_fetch(&self) -> bool {
        self.snapshot().fast_fetch.unwrap_or(false)
    }
    pub fn set_fast_fetch(&self, value: bool) {
        self.mutate(|s| s.fast_fetch = Some(value));
    }

    pub fn window_tint(&self) -> bool {
        self.snapshot().window_tint.unwrap_or(false)
    }
    pub fn set_window_tint(&self, value: bool) {
        self.mutate(|s| s.window_tint = Some(value));
    }

    pub fn dns_mode(&self) -> String {
        match self.snapshot().dns_mode.as_deref() {
            Some("Always") => "Always".into(),
            Some("Never") => "Never".into(),
            _ => "Auto".into(),
        }
    }
    pub fn set_dns_mode(&self, value: &str) {
        let v = match value {
            "Always" | "Never" => value.to_string(),
            _ => "Auto".to_string(),
        };
        self.mutate(|s| s.dns_mode = Some(v));
    }

    pub fn extra_sources(&self) -> Vec<crate::models::ExtraSourceConfig> {
        self.snapshot().extra_sources
    }

    pub fn set_extra_sources(&self, sources: Vec<crate::models::ExtraSourceConfig>) {
        let cleaned: Vec<_> = sources
            .into_iter()
            .filter(|s| !s.url_template.trim().is_empty())
            .map(|mut s| {
                s.id = s.id.trim().to_string();
                s.name = s.name.trim().to_string();
                s.url_template = s.url_template.trim().to_string();
                s.key = s
                    .key
                    .map(|k| k.trim().to_string())
                    .filter(|k| !k.is_empty());
                s.discord_url = s
                    .discord_url
                    .map(|u| u.trim().to_string())
                    .filter(|u| !u.is_empty());
                if s.id.is_empty() {
                    s.id = s.name.clone();
                }
                if s.name.is_empty() {
                    s.name = s.id.clone();
                }
                s
            })
            .filter(|s| !s.id.is_empty())
            .collect();
        self.mutate(|s| s.extra_sources = cleaned);
    }
}

impl Default for SettingsService {
    fn default() -> Self {
        Self::load()
    }
}
