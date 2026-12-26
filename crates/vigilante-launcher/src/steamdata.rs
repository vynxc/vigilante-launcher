//! Steam store metadata, app lists, hardware blacklist and depot metadata.
//! Ports of `SteamAppInfoCache`, `SteamAppListCache`, `HardwareAppIdService`
//! and `SteamDepotInfo`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::StatusCode;
use serde_json::Value;

use crate::cache::CacheService;
use crate::config;
use crate::models::{
    AppDepotInfo, AppFilterData, AppOverview, ContentDepot, GameDetails, SteamAppInfo,
};
use crate::paths;

#[derive(Clone)]
pub struct SteamAppInfoCache {
    http: reqwest::Client,
    cache: CacheService,
    dir: PathBuf,
    mem: Arc<RwLock<HashMap<i64, Option<SteamAppInfo>>>>,
    filter_mem: Arc<RwLock<HashMap<i64, AppFilterData>>>,
    overview_mem: Arc<RwLock<HashMap<i64, AppOverview>>>,
    rate: Arc<Mutex<VecDeque<Instant>>>,
    last_persist: Arc<Mutex<Instant>>,
}

impl SteamAppInfoCache {
    pub fn new(cache: CacheService) -> Self {
        Self::with_client(
            crate::net::client_with_defaults(Duration::from_secs(15)),
            cache,
        )
    }

    pub fn with_client(http: reqwest::Client, cache: CacheService) -> Self {
        let dir = paths::details_dir();
        let rate = Arc::new(Mutex::new(VecDeque::new()));
        let now = Instant::now();
        {
            let mut guard = rate.lock().unwrap_or_else(|e| e.into_inner());
            for ms in cache.steam_api_request_times() {
                let now_ms = Utc::now().timestamp_millis();
                if now_ms - ms < 200_000 && ms <= now_ms {
                    let elapsed = Duration::from_millis((now_ms - ms) as u64);
                    if let Some(t) = now.checked_sub(elapsed) {
                        guard.push_back(t);
                    }
                }
            }
        }
        Self {
            http,
            cache,
            dir,
            mem: Arc::new(RwLock::new(HashMap::new())),
            filter_mem: Arc::new(RwLock::new(HashMap::new())),
            overview_mem: Arc::new(RwLock::new(HashMap::new())),
            rate,
            last_persist: Arc::new(Mutex::new(Instant::now() - Duration::from_secs(10))),
        }
    }

    pub fn guess_header_image_url(appid: i64) -> String {
        format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg")
    }

    fn details_path(&self, appid: i64) -> PathBuf {
        self.dir.join(format!("{appid}.json"))
    }

    pub fn get_cached(&self, appid: i64) -> Option<SteamAppInfo> {
        if let Some(found) = self.mem.read().ok().and_then(|m| m.get(&appid).cloned()) {
            return found;
        }
        let info = std::fs::read_to_string(self.details_path(appid))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|root| {
                let name = root.get("name")?.as_str()?.trim().to_string();
                if name.is_empty() {
                    return None;
                }
                let header = root
                    .get("header_image")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                Some(SteamAppInfo {
                    name,
                    header_image: header,
                })
            });
        if let Ok(mut m) = self.mem.write() {
            m.insert(appid, info.clone());
        }
        info
    }

    pub fn has_full_details(&self, appid: i64) -> bool {
        self.details_path(appid).exists()
    }

    pub fn get_full_details(&self, appid: i64) -> Option<String> {
        if !self.has_full_details(appid) {
            return None;
        }
        std::fs::read_to_string(self.details_path(appid)).ok()
    }

    async fn throttle(&self) {
        loop {
            let wait = {
                let mut q = self.rate.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                while let Some(front) = q.front() {
                    if now.duration_since(*front) > Duration::from_secs(200) {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                if q.len() < 190 {
                    q.push_back(now);
                    let mut last = self.last_persist.lock().unwrap_or_else(|e| e.into_inner());
                    if now.duration_since(*last) >= Duration::from_secs(5) {
                        *last = now;
                        let now_ms = Utc::now().timestamp_millis();
                        let times: Vec<i64> = q
                            .iter()
                            .map(|t| now_ms - now.duration_since(*t).as_millis() as i64)
                            .collect();
                        drop(last);
                        self.cache.save_steam_api_request_times(times);
                    }
                    None
                } else {
                    Some(
                        Duration::from_secs(200)
                            .saturating_sub(now.duration_since(*q.front().unwrap()))
                            .max(Duration::from_millis(100)),
                    )
                }
            };
            match wait {
                None => return,
                Some(d) => tokio::time::sleep(d).await,
            }
        }
    }

    async fn fetch_full_details_request(&self, appid: i64) -> FetchOutcome {
        let url =
            format!("https://store.steampowered.com/api/appdetails?appids={appid}&cc=us&l=english");
        for attempt in 0..3 {
            self.throttle().await;
            let res = match self.http.get(&url).send().await {
                Ok(r) => r,
                Err(_) => return FetchOutcome::Transient,
            };
            let status = res.status();
            if status == StatusCode::FORBIDDEN || status == StatusCode::TOO_MANY_REQUESTS {
                if attempt >= 2 {
                    return FetchOutcome::Transient;
                }
                tokio::time::sleep(Duration::from_secs(4 * (attempt as u64 + 1))).await;
                continue;
            }
            if !status.is_success() {
                return FetchOutcome::Transient;
            }
            let Ok(root) = res.json::<Value>().await else {
                return FetchOutcome::Transient;
            };
            let entry = find_app_details_entry(&root, appid);
            let Some(entry) = entry else {
                return FetchOutcome::Unresolvable;
            };
            let success = entry
                .get("success")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let data = entry.get("data").filter(|d| d.is_object());
            if !success || data.is_none() {
                self.save_full_details(appid, "{}").await;
                return FetchOutcome::Empty;
            }
            let data = data.unwrap();
            self.save_full_details(appid, &data.to_string()).await;
            if let Some(name) = data.get("name").and_then(|v| v.as_str()) {
                if !name.is_empty() {
                    let info = SteamAppInfo {
                        name: name.to_string(),
                        header_image: data
                            .get("header_image")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                    };
                    if let Ok(mut m) = self.mem.write() {
                        m.insert(appid, Some(info));
                    }
                }
            }
            return FetchOutcome::Done;
        }
        FetchOutcome::Transient
    }

    async fn save_full_details(&self, appid: i64, raw: &str) {
        let path = self.details_path(appid);
        if let Some(parent) = path.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let _ = tokio::fs::write(path, raw).await;
    }

    pub async fn resolve(&self, appid: i64) -> Option<SteamAppInfo> {
        if let Some(found) = self.mem.read().ok().and_then(|m| m.get(&appid).cloned()) {
            return found;
        }
        match self.fetch_full_details_request(appid).await {
            FetchOutcome::Done => self.get_cached(appid),
            _ => None,
        }
    }

    pub async fn ensure_full_details(&self, appid: i64) -> bool {
        if self.has_full_details(appid) {
            return true;
        }
        matches!(
            self.fetch_full_details_request(appid).await,
            FetchOutcome::Done | FetchOutcome::Empty
        )
    }

    /// Fetches full appdetails for apps that don't have a cached details file
    /// yet, yielding briefly between requests to respect Steam's rate limits.
    pub async fn backfill_full_details(
        &self,
        appids: Vec<i64>,
        on_progress: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) {
        for appid in appids {
            if !self.has_full_details(appid) {
                let _ = self.ensure_full_details(appid).await;
                if let Some(cb) = &on_progress {
                    cb();
                }
                tokio::time::sleep(Duration::from_millis(750)).await;
            }
        }
    }

    pub async fn resolve_game_details(&self, appid: i64) -> Option<GameDetails> {
        self.ensure_full_details(appid).await;
        self.get_game_details(appid)
    }

    pub fn get_game_details(&self, appid: i64) -> Option<GameDetails> {
        let raw = self.get_full_details(appid)?;
        if raw.trim().is_empty() || raw.trim() == "{}" {
            return None;
        }
        let root: Value = serde_json::from_str(&raw).ok()?;
        let name = root.get("name")?.as_str()?.to_string();
        if name.is_empty() {
            return None;
        }
        let genres = root
            .get("genres")
            .and_then(|g| g.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.get("description")?.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let base_app_id = root
            .get("fullgame")
            .and_then(|f| f.get("appid"))
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
        let kind = root
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let header_image = root
            .get("header_image")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let release_date = root
            .get("release_date")
            .and_then(|r| r.get("date"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        Some(GameDetails {
            name,
            appid: root
                .get("steam_appid")
                .and_then(|v| v.as_i64())
                .unwrap_or(appid),
            kind,
            base_app_id,
            genres,
            header_image,
            release_date,
        })
    }

    pub fn get_filter_data(&self, appid: i64) -> Option<AppFilterData> {
        if let Some(found) = self
            .filter_mem
            .read()
            .ok()
            .and_then(|m| m.get(&appid).cloned())
        {
            return Some(found);
        }
        let raw = self.get_full_details(appid)?;
        if raw.trim().is_empty() || raw.trim() == "{}" {
            return None;
        }
        let root: Value = serde_json::from_str(&raw).ok()?;
        let genres = root
            .get("genres")
            .and_then(|g| g.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("description")?.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let categories = root
            .get("categories")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("description")?.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let platforms = root.get("platforms");
        let flag = |key: &str| {
            platforms
                .and_then(|p| p.get(key))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        };
        let release_text = root
            .get("release_date")
            .and_then(|r| r.get("date"))
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut release_year = None;
        let mut release_date = None;
        if let Some(text) = &release_text {
            let year_re = regex::Regex::new(r"\b(19|20)\d{2}\b").unwrap();
            if let Some(m) = year_re.find(text) {
                release_year = m.as_str().parse::<i32>().ok();
            }
            for fmt in [
                "%b %d, %Y",
                "%d %b, %Y",
                "%Y-%m-%d",
                "%d %B, %Y",
                "%B %d, %Y",
            ] {
                if let Ok(d) = chrono::NaiveDate::parse_from_str(text, fmt) {
                    release_date = Some(d);
                    break;
                }
            }
            if release_date.is_none() {
                if let Some(y) = release_year {
                    release_date = chrono::NaiveDate::from_ymd_opt(y, 1, 1);
                }
            }
        }
        let is_adult = root
            .get("content_descriptors")
            .and_then(|c| c.get("ids"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_i64())
                    .any(|id| id == 3 || id == 4)
            })
            .unwrap_or(false);
        let data = AppFilterData {
            kind: root
                .get("type")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            genres,
            categories,
            windows: flag("windows"),
            mac: flag("mac"),
            linux: flag("linux"),
            release_year,
            release_date,
            release_date_text: release_text,
            is_free: root
                .get("is_free")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            metacritic: root
                .get("metacritic")
                .and_then(|m| m.get("score"))
                .and_then(|v| v.as_i64())
                .map(|v| v as i32),
            reviews: root
                .get("recommendations")
                .and_then(|r| r.get("total"))
                .and_then(|v| v.as_i64()),
            is_adult,
        };
        if let Ok(mut m) = self.filter_mem.write() {
            m.insert(appid, data.clone());
        }
        Some(data)
    }

    pub fn get_overview(&self, appid: i64) -> Option<AppOverview> {
        if let Some(found) = self
            .overview_mem
            .read()
            .ok()
            .and_then(|m| m.get(&appid).cloned())
        {
            return Some(found);
        }
        let raw = self.get_full_details(appid)?;
        if raw.trim().is_empty() || raw.trim() == "{}" {
            return None;
        }
        let root: Value = serde_json::from_str(&raw).ok()?;
        let short_description = root
            .get("short_description")
            .and_then(|v| v.as_str())
            .map(|s| {
                s.replace("&amp;", "&")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .trim()
                    .to_string()
            })
            .filter(|s| !s.is_empty());
        let read_strings = |key: &str| -> Vec<String> {
            root.get(key)
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        };
        let genres = root
            .get("genres")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("description")?.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let strip_html = |raw: &str| -> String {
            let mut out = String::new();
            let mut in_tag = false;
            for ch in raw.chars() {
                match ch {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    _ if !in_tag => out.push(ch),
                    _ => {}
                }
            }
            out.replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&nbsp;", " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string()
        };
        let long_desc = root
            .get("about_the_game")
            .or_else(|| root.get("detailed_description"))
            .and_then(|v| v.as_str())
            .map(strip_html)
            .filter(|s| !s.is_empty());
        let categories = root
            .get("categories")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i.get("description")?.as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let website = root
            .get("website")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let supported_languages = root
            .get("supported_languages")
            .and_then(|v| v.as_str())
            .map(strip_html)
            .filter(|s| !s.is_empty());
        let price = root
            .get("price_overview")
            .and_then(|p| p.get("final_formatted"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let discount_percent = root
            .get("price_overview")
            .and_then(|p| p.get("discount_percent"))
            .and_then(|v| v.as_i64())
            .map(|v| v as i32)
            .filter(|v| *v > 0);
        let recommendations = root
            .get("recommendations")
            .and_then(|r| r.get("total"))
            .and_then(|v| v.as_i64());
        let screenshots = root
            .get("screenshots")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        s.get("path_full")
                            .or_else(|| s.get("path_thumbnail"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    })
                    .take(6)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let overview = AppOverview {
            short_description,
            detailed_description: long_desc,
            developers: read_strings("developers"),
            publishers: read_strings("publishers"),
            genres,
            categories,
            website,
            supported_languages,
            price,
            discount_percent,
            recommendations,
            screenshots,
        };
        if let Ok(mut m) = self.overview_mem.write() {
            m.insert(appid, overview.clone());
        }
        Some(overview)
    }
}

enum FetchOutcome {
    Done,
    Empty,
    Unresolvable,
    Transient,
}

fn find_app_details_entry(root: &Value, appid: i64) -> Option<Value> {
    let obj = root.as_object()?;
    let wanted = appid.to_string();
    if let Some(v) = obj.get(&wanted) {
        if data_names_app(v, appid) || v.get("data").map(|d| d.is_object()).unwrap_or(false) {
            return Some(v.clone());
        }
    }
    for (_, v) in obj {
        if let Some(data) = v.get("data") {
            if data.get("steam_appid").and_then(|n| n.as_i64()) == Some(appid) {
                return Some(v.clone());
            }
        }
    }
    None
}

fn data_names_app(entry: &Value, appid: i64) -> bool {
    entry
        .get("data")
        .and_then(|d| d.get("steam_appid"))
        .and_then(|n| n.as_i64())
        == Some(appid)
}

// ---------------------------------------------------------------------------
// SteamAppListCache
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct SteamAppListCache {
    http: reqwest::Client,
    cache_file: PathBuf,
    names: Arc<RwLock<HashMap<i64, String>>>,
    loaded: Arc<tokio::sync::Mutex<bool>>,
}

impl SteamAppListCache {
    pub fn new() -> Self {
        Self::with_client(crate::net::client_with_defaults(Duration::from_secs(60)))
    }

    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            cache_file: paths::config_dir().join("steam-applist.json"),
            names: Arc::new(RwLock::new(HashMap::new())),
            loaded: Arc::new(tokio::sync::Mutex::new(false)),
        }
    }

    pub fn get_name(&self, appid: i64) -> Option<String> {
        self.names.read().ok()?.get(&appid).cloned()
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.blocking_lock().to_owned()
    }

    pub async fn ensure_loaded(&self) {
        let mut loaded = self.loaded.lock().await;
        if *loaded {
            return;
        }
        // Use an age check on disk cache first.
        let fresh = std::fs::metadata(&self.cache_file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .map(|age| age < Duration::from_secs(14 * 86400))
            .unwrap_or(false);
        if fresh {
            if let Ok(text) = tokio::fs::read_to_string(&self.cache_file).await {
                if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&text) {
                    if !map.is_empty() {
                        let mut guard = self.names.write().unwrap_or_else(|e| e.into_inner());
                        for (k, v) in map {
                            if let Ok(id) = k.parse::<i64>() {
                                guard.insert(id, v);
                            }
                        }
                        *loaded = true;
                        return;
                    }
                }
            }
        }
        let ok = try_download_applist(
            &self.http,
            &self.names,
            "https://applist.morrenus.xyz/",
            true,
        )
        .await
            || try_download_applist(
                &self.http,
                &self.names,
                "https://api.steampowered.com/ISteamApps/GetAppList/v2/",
                false,
            )
            .await;
        if ok {
            self.save().await;
            *loaded = true;
            return;
        }
        // Last resort: stale disk cache.
        if let Ok(text) = tokio::fs::read_to_string(&self.cache_file).await {
            if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&text) {
                let mut guard = self.names.write().unwrap_or_else(|e| e.into_inner());
                for (k, v) in map {
                    if let Ok(id) = k.parse::<i64>() {
                        guard.insert(id, v);
                    }
                }
            }
        }
        *loaded = true;
    }

    async fn save(&self) {
        let map = self.names.read().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(parent) = self.cache_file.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        if let Ok(text) = serde_json::to_string(&map) {
            let _ = tokio::fs::write(&self.cache_file, text).await;
        }
    }
}

impl Default for SteamAppListCache {
    fn default() -> Self {
        Self::new()
    }
}

async fn try_download_applist(
    http: &reqwest::Client,
    names: &Arc<RwLock<HashMap<i64, String>>>,
    url: &str,
    flat_array: bool,
) -> bool {
    let Ok(res) = http.get(url).send().await else {
        return false;
    };
    if !res.status().is_success() {
        return false;
    }
    let Ok(root) = res.json::<Value>().await else {
        return false;
    };
    let items = if flat_array {
        root.as_array()
    } else {
        root.get("applist")
            .and_then(|a| a.get("apps"))
            .and_then(|a| a.as_array())
    };
    let Some(items) = items else {
        return false;
    };
    let mut guard = names.write().unwrap_or_else(|e| e.into_inner());
    for item in items {
        if let (Some(id), Some(name)) = (
            item.get("appid").and_then(|v| v.as_i64()),
            item.get("name").and_then(|v| v.as_str()),
        ) {
            if !name.trim().is_empty() {
                guard.insert(id, name.to_string());
            }
        }
    }
    !guard.is_empty()
}

// ---------------------------------------------------------------------------
// HardwareAppIdService
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct HardwareAppIdService {
    http: reqwest::Client,
    cache: CacheService,
    ids: Arc<RwLock<HashSet<i64>>>,
    refreshing: Arc<tokio::sync::Mutex<()>>,
}

impl HardwareAppIdService {
    pub fn new(cache: CacheService) -> Self {
        Self::with_client(
            crate::net::client_with_defaults(Duration::from_secs(30)),
            cache,
        )
    }

    pub fn with_client(http: reqwest::Client, cache: CacheService) -> Self {
        let ids: HashSet<i64> = cache.hardware_app_ids().into_iter().collect();
        Self {
            http,
            cache,
            ids: Arc::new(RwLock::new(ids)),
            refreshing: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn is_blacklisted(&self, app_id: i64) -> bool {
        self.ids
            .read()
            .map(|s| s.contains(&app_id))
            .unwrap_or(false)
    }

    pub async fn ensure_fresh(&self) {
        let fetched = self.cache.hardware_app_ids_fetched_at();
        let has_ids = !self.ids.read().map(|s| s.is_empty()).unwrap_or(true);
        let now_ms = Utc::now().timestamp_millis();
        if fetched > 0 && has_ids && now_ms - fetched < 14 * 86400 * 1000 {
            return;
        }
        let _guard = self.refreshing.lock().await;
        let urls = [
            config::HARDWARE_APPID_LIST_URL.to_string(),
            "https://cdn.jsdelivr.net/gh/jsnli/steamappidlist@master/data/hardware_appid.json"
                .to_string(),
        ];
        for url in urls {
            let Ok(res) = self.http.get(&url).send().await else {
                continue;
            };
            if !res.status().is_success() {
                continue;
            }
            let Ok(list) = res.json::<Vec<Value>>().await else {
                continue;
            };
            let mut ids: Vec<i64> = list
                .iter()
                .filter_map(|v| v.get("appid").and_then(|a| a.as_i64()))
                .filter(|id| *id > 0)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            if ids.is_empty() {
                continue;
            }
            if let Ok(mut guard) = self.ids.write() {
                *guard = ids.iter().copied().collect();
            }
            self.cache.save_hardware_app_ids(ids, now_ms);
            return;
        }
    }
}

// ---------------------------------------------------------------------------
// SteamDepotInfo
// ---------------------------------------------------------------------------

type DepotCache = Arc<Mutex<HashMap<i64, (Option<AppDepotInfo>, Instant)>>>;

#[derive(Clone)]
pub struct SteamDepotInfo {
    http: reqwest::Client,
    cache: DepotCache,
}

impl SteamDepotInfo {
    pub fn new() -> Self {
        Self::with_client(crate::net::client_with_defaults(Duration::from_secs(15)))
    }

    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn invalidate(&self, app_id: i64) {
        if let Ok(mut c) = self.cache.lock() {
            c.remove(&app_id);
        }
    }

    pub async fn get(&self, app_id: i64) -> Option<AppDepotInfo> {
        {
            let guard = self.cache.lock().ok()?;
            if let Some((info, at)) = guard.get(&app_id) {
                if info.is_some() || at.elapsed() < Duration::from_secs(60) {
                    return info.clone();
                }
            }
        }
        let cache_path = paths::metadata_cache_dir().join(format!("depots_{app_id}.json"));
        if let Some(info) = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|text| serde_json::from_str::<AppDepotInfo>(&text).ok())
        {
            if let Ok(mut guard) = self.cache.lock() {
                guard.insert(app_id, (Some(info.clone()), Instant::now()));
            }
            return Some(info);
        }
        let info = self.fetch(app_id).await;
        if let Some(info) = info.as_ref() {
            if let Ok(text) = serde_json::to_string(info) {
                let _ = paths::atomic_write_text(&cache_path, &text);
            }
        }
        if let Ok(mut guard) = self.cache.lock() {
            guard.insert(app_id, (info.clone(), Instant::now()));
        }
        info
    }

    async fn fetch(&self, app_id: i64) -> Option<AppDepotInfo> {
        let url = format!("https://api.steamcmd.net/v1/info/{app_id}");
        let res = self.http.get(url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        let root: Value = res.json().await.ok()?;
        let app = root.get("data")?.get(app_id.to_string())?;
        let mut depots = Vec::new();
        if let Some(obj) = app.get("depots").and_then(|d| d.as_object()) {
            for (key, depot) in obj {
                let Ok(id) = key.parse::<i64>() else {
                    continue;
                };
                if !depot.is_object() {
                    continue;
                }
                let from_app_str = depot.get("depotfromapp").and_then(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                });
                let from_app_id = from_app_str.as_deref().and_then(|s| s.parse::<i64>().ok());
                let is_shared = depot.get("depotfromapp").is_some();
                let dlc_app_id = depot
                    .get("dlcappid")
                    .and_then(|v| {
                        v.as_str()
                            .map(|s| s.to_string())
                            .or_else(|| v.as_i64().map(|n| n.to_string()))
                    })
                    .and_then(|s| s.parse::<i64>().ok());
                let cfg = depot.get("config");
                let os = cfg
                    .and_then(|c| c.get("oslist"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let language = cfg
                    .and_then(|c| c.get("dlclanguage").or_else(|| c.get("language")))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let public = depot.get("manifests").and_then(|m| m.get("public"));
                let size = public
                    .and_then(|p| p.get("size"))
                    .and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<i64>().ok())
                            .or_else(|| v.as_i64())
                    })
                    .unwrap_or(0);
                let public_manifest_id = public.and_then(|p| p.get("gid")).map(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| v.to_string())
                });
                depots.push(ContentDepot {
                    id,
                    size,
                    dlc_app_id,
                    is_shared,
                    os,
                    language,
                    public_manifest_id,
                    from_app_id,
                });
            }
        }
        let public_build_id = app
            .get("depots")
            .and_then(|d| d.get("branches"))
            .and_then(|b| b.get("public"))
            .and_then(|p| p.get("buildid"))
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| v.to_string())
            });
        let mut dlc_ids = Vec::new();
        if let Some(list) = app
            .get("extended")
            .and_then(|e| e.get("listofdlc"))
            .and_then(|v| v.as_str())
        {
            for part in list.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if let Ok(id) = part.parse::<i64>() {
                    dlc_ids.push(id);
                }
            }
        }
        let launch_exes = parse_launch_exes(app);
        Some(AppDepotInfo {
            app_id,
            depots,
            dlc_ids,
            launch_exes,
            public_build_id,
        })
    }
}

impl Default for SteamDepotInfo {
    fn default() -> Self {
        Self::new()
    }
}

fn parse_launch_exes(app: &Value) -> Vec<String> {
    let Some(launch) = app
        .get("config")
        .and_then(|c| c.get("launch"))
        .and_then(|l| l.as_object())
    else {
        return Vec::new();
    };
    let mut defaults = Vec::new();
    let mut others = Vec::new();
    for (_, entry) in launch {
        if !entry.is_object() {
            continue;
        }
        let Some(exe) = entry.get("executable").and_then(|v| v.as_str()) else {
            continue;
        };
        if exe.is_empty() {
            continue;
        }
        let cfg = entry.get("config");
        let mut is_windows = true;
        if let Some(oslist) = cfg.and_then(|c| c.get("oslist")).and_then(|v| v.as_str()) {
            is_windows = oslist.to_ascii_lowercase().contains("windows");
        }
        let beta = cfg
            .and_then(|c| c.get("betakey"))
            .and_then(|v| v.as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let owns_dlc = cfg.and_then(|c| c.get("ownsdlc")).is_some();
        if !is_windows || beta || owns_dlc {
            continue;
        }
        let normalized = exe.replace('/', "\\");
        let is_default = entry
            .get("type")
            .and_then(|v| v.as_str())
            .map(|s| s.eq_ignore_ascii_case("default"))
            .unwrap_or(false);
        if is_default {
            defaults.push(normalized);
        } else {
            others.push(normalized);
        }
    }
    let mut out = Vec::new();
    for item in defaults.into_iter().chain(others) {
        if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(&item)) {
            out.push(item);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_appdetails_shape() {
        let root: Value = serde_json::from_str(
            r#"{"730":{"success":true,"data":{"steam_appid":730,"name":"CS","type":"game","genres":[{"description":"Action"}],"fullgame":{"appid":"123"}}}}"#,
        )
        .unwrap();
        let entry = find_app_details_entry(&root, 730).unwrap();
        assert_eq!(entry["data"]["name"], "CS");
    }
}
