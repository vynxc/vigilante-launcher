use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use crate::models::CacheData;
use crate::paths;

#[derive(Clone)]
pub struct CacheService {
    path: PathBuf,
    inner: Arc<RwLock<CacheData>>,
}

impl CacheService {
    pub fn load() -> Self {
        Self::from_path(paths::config_dir().join("cache.json"))
    }

    pub fn from_path(path: PathBuf) -> Self {
        let data = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<CacheData>(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Arc::new(RwLock::new(data)),
        }
    }

    pub fn snapshot(&self) -> CacheData {
        self.inner.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn mutate<F: FnOnce(&mut CacheData)>(&self, f: F) {
        let mut guard = match self.inner.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        f(&mut guard);
        self.save_locked(&guard);
    }

    fn save_locked(&self, c: &CacheData) {
        let empty = c.open_steam_tools_installed_version.is_none()
            && c.open_steam_tools_installed_zip_digest.is_none()
            && c.steam_api_request_times.is_empty()
            && c.donated_app_ids.is_empty()
            && c.hardware_app_ids.is_empty()
            && c.hardware_app_ids_fetched_at_ms == 0
            && c.loaded_app_ids.is_empty()
            && !c.onboarding_complete
            && !c.ost_migration_pending
            && c.download_history.is_empty()
            && c.depot_downloader_version.is_none()
            && c.depot_downloader_checked_at_ms == 0
            && c.steamless_version.is_none()
            && c.steamless_checked_at_ms == 0
            && c.steam_auto_crack_version.is_none()
            && c.steam_auto_crack_checked_at_ms == 0;
        if empty {
            let _ = fs::remove_file(&self.path);
            return;
        }
        if let Ok(text) = serde_json::to_string_pretty(c) {
            let _ = paths::atomic_write_text(&self.path, &text);
        }
    }

    pub fn onboarding_complete(&self) -> bool {
        self.snapshot().onboarding_complete
    }
    pub fn set_onboarding_complete(&self, value: bool) {
        self.mutate(|c| c.onboarding_complete = value);
    }

    pub fn loaded_app_ids(&self) -> Vec<i64> {
        self.snapshot().loaded_app_ids
    }
    pub fn save_loaded_app_ids(&self, ids: impl IntoIterator<Item = i64>) {
        let mut v: Vec<i64> = Vec::new();
        for id in ids {
            if !v.contains(&id) {
                v.push(id);
            }
        }
        self.mutate(|c| c.loaded_app_ids = v);
    }
    pub fn remove_loaded_app_id(&self, id: i64) {
        self.mutate(|c| c.loaded_app_ids.retain(|x| *x != id));
    }
    pub fn clear_loaded_app_ids(&self) {
        self.mutate(|c| c.loaded_app_ids.clear());
    }

    pub fn donated_app_ids(&self) -> Vec<String> {
        self.snapshot().donated_app_ids
    }
    pub fn save_donated_app_ids(&self, ids: impl IntoIterator<Item = String>) {
        let mut v: Vec<String> = Vec::new();
        for id in ids {
            if !v.contains(&id) {
                v.push(id);
            }
        }
        self.mutate(|c| c.donated_app_ids = v);
    }

    pub fn hardware_app_ids(&self) -> Vec<i64> {
        self.snapshot().hardware_app_ids
    }
    pub fn hardware_app_ids_fetched_at(&self) -> i64 {
        self.snapshot().hardware_app_ids_fetched_at_ms
    }
    pub fn save_hardware_app_ids(&self, ids: Vec<i64>, fetched_at_ms: i64) {
        let mut v: Vec<i64> = Vec::new();
        for id in ids {
            if !v.contains(&id) {
                v.push(id);
            }
        }
        self.mutate(|c| {
            c.hardware_app_ids = v;
            c.hardware_app_ids_fetched_at_ms = fetched_at_ms;
        });
    }

    pub fn steam_api_request_times(&self) -> Vec<i64> {
        self.snapshot().steam_api_request_times
    }
    pub fn save_steam_api_request_times(&self, times: Vec<i64>) {
        self.mutate(|c| c.steam_api_request_times = times);
    }

    pub fn download_history(&self) -> Vec<crate::models::DownloadHistoryRecord> {
        self.snapshot().download_history
    }
    pub fn save_download_history(&self, records: Vec<crate::models::DownloadHistoryRecord>) {
        let mut r = records;
        r.sort_by(|a, b| b.completed_at_ms.cmp(&a.completed_at_ms));
        r.truncate(100);
        self.mutate(|c| c.download_history = r);
    }
}

impl Default for CacheService {
    fn default() -> Self {
        Self::load()
    }
}
