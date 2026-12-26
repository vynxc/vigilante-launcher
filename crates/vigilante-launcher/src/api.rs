//! Ports of `LuaToolsApiClient`, `HubcapService`, `GithubProxy` and
//! `DonateKeysService`.

use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use reqwest::{Method, Response, StatusCode};
use serde_json::json;

use crate::auth::AuthService;
use crate::cache::CacheService;
use crate::config;
use crate::http_util::{self, ProgressFn};
use crate::models::*;
use crate::paths;
use crate::settings::SettingsService;
use crate::steam;
use crate::steamdata::SteamAppInfoCache;

#[derive(Debug, Clone)]
pub enum ServiceError {
    Api {
        message: String,
        status: Option<u16>,
    },
    Auth(String),
    Aborted {
        message: String,
        is_cancellation: bool,
    },
    Download(String),
    Other(String),
}

impl ServiceError {
    pub fn message(&self) -> String {
        match self {
            ServiceError::Api { message, .. } => message.clone(),
            ServiceError::Auth(m) => m.clone(),
            ServiceError::Aborted { message, .. } => message.clone(),
            ServiceError::Download(m) => m.clone(),
            ServiceError::Other(m) => m.clone(),
        }
    }
    pub fn is_unauthorized(&self) -> bool {
        matches!(
            self,
            ServiceError::Api {
                status: Some(401),
                ..
            }
        )
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}
impl std::error::Error for ServiceError {}

pub type SvcResult<T> = Result<T, ServiceError>;

fn auth_error(e: impl std::fmt::Display) -> ServiceError {
    ServiceError::Auth(e.to_string())
}

#[derive(Clone)]
pub struct LuaToolsApiClient {
    http: reqwest::Client,
    auth: AuthService,
    app_info: SteamAppInfoCache,
}

impl LuaToolsApiClient {
    pub fn new(auth: AuthService, app_info: SteamAppInfoCache) -> Self {
        Self::with_client(
            crate::net::client_with_defaults(Duration::from_secs(300)),
            auth,
            app_info,
        )
    }

    pub fn with_client(
        http: reqwest::Client,
        auth: AuthService,
        app_info: SteamAppInfoCache,
    ) -> Self {
        Self {
            http,
            auth,
            app_info,
        }
    }

    pub async fn search(&self, query: &str) -> SvcResult<Vec<SteamSearchResult>> {
        let res = self
            .http
            .get(config::STEAM_STORE_SEARCH_URL)
            .query(&[("term", query), ("l", "english"), ("cc", "US")])
            .send()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))?;
        if !res.status().is_success() {
            return Ok(Vec::new());
        }
        let parsed = res
            .json::<SteamStoreSearchResponse>()
            .await
            .unwrap_or_default();
        Ok(parsed
            .items
            .into_iter()
            .take(8)
            .map(|i| SteamSearchResult {
                app_id: i.id,
                icon: Some(i.tiny_image.filter(|s| !s.is_empty()).unwrap_or_else(|| {
                    format!(
                        "https://cdn.cloudflare.steamstatic.com/steam/apps/{}/capsule_sm_120.jpg",
                        i.id
                    )
                })),
                name: i.name,
            })
            .collect())
    }

    pub async fn get_featured(
        &self,
    ) -> SvcResult<(Vec<SteamFeaturedItem>, Vec<SteamFeaturedItem>)> {
        let res = match self
            .http
            .get(config::STEAM_FEATURED_URL)
            .query(&[("cc", "us"), ("l", "english")])
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return Ok((Vec::new(), Vec::new())),
        };
        if !res.status().is_success() {
            return Ok((Vec::new(), Vec::new()));
        }
        let parsed = res
            .json::<SteamFeaturedResponse>()
            .await
            .unwrap_or_default();
        fn clean(cat: Option<SteamFeaturedCategory>) -> Vec<SteamFeaturedItem> {
            let mut seen = std::collections::HashSet::new();
            cat.map(|c| c.items)
                .unwrap_or_default()
                .into_iter()
                .filter(|i| {
                    i.kind == 0
                        && i.id > 0
                        && i.large_capsule_image
                            .as_deref()
                            .map(|s| !s.is_empty())
                            .unwrap_or(false)
                })
                .filter(|i| seen.insert(i.id))
                .take(20)
                .collect()
        }
        Ok((clean(parsed.top_sellers), clean(parsed.new_releases)))
    }

    pub async fn get_details(&self, appid: &str) -> Option<GameDetails> {
        let id = appid.parse::<i64>().ok()?;
        self.app_info.resolve_game_details(id).await
    }

    pub async fn check_sources(
        &self,
        appid: &str,
    ) -> SvcResult<std::collections::HashMap<String, String>> {
        let url = format!(
            "{}/check_apis?appid={}",
            config::MANIFEST_BACKEND_URL,
            appid
        );
        let res = self
            .http
            .get(url)
            .header("User-Agent", config::MANIFEST_BACKEND_USER_AGENT)
            .send()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))?;
        if !res.status().is_success() {
            return Ok(Default::default());
        }
        res.json::<std::collections::HashMap<String, String>>()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))
    }

    pub async fn get_standard_usage(&self) -> Option<StandardUsage> {
        let token = self.auth.get_valid_access_token().await.ok()?;
        let now = Utc::now();
        // C# DateTime.UtcNow.Date formatted as yyyy-MM-dd'T'HH:mm:ss'Z' then URL-escaped.
        let date = now.format("%Y-%m-%dT00:00:00Z").to_string();
        let url = format!(
            "{}/rest/v1/user_downloads?select=appid&downloaded_at=gte.{}",
            config::SUPABASE_URL,
            urlencoding(&date)
        );
        let res = self
            .http
            .head(url)
            .header("apikey", config::SUPABASE_ANON_KEY)
            .header("Authorization", format!("Bearer {token}"))
            .header("Prefer", "count=exact")
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        let header = res
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let used = header
            .and_then(|h| h.split('/').nth(1).and_then(|s| s.parse::<i64>().ok()))
            .unwrap_or(0);
        Some(StandardUsage {
            used,
            limit: config::DAILY_DOWNLOAD_LIMIT as i64,
        })
    }

    pub async fn get_supporter_status(&self) -> Option<SupporterStatus> {
        let res = self
            .send(Method::GET, "/api/me/supporter-status", None, None)
            .await
            .ok()?;
        res.json::<SupporterStatus>().await.ok()
    }

    pub async fn get_luacloud_key(&self) -> SvcResult<String> {
        let body = json!({ "action": "show-key" });
        let mut res = self
            .send(Method::POST, "/api/luacloud", Some(body.clone()), None)
            .await;
        if let Err(e) = &res {
            if matches!(
                e,
                ServiceError::Api {
                    status: Some(404),
                    ..
                }
            ) {
                res = self
                    .send(
                        Method::POST,
                        "/api/luacloud",
                        Some(json!({ "action": "create-key" })),
                        None,
                    )
                    .await;
            }
        }
        let res = res?;
        #[derive(serde::Deserialize)]
        struct KeyResponse {
            #[serde(default)]
            token: Option<String>,
        }
        let parsed = res
            .json::<KeyResponse>()
            .await
            .unwrap_or(KeyResponse { token: None });
        parsed.token.ok_or_else(|| ServiceError::Api {
            message: format!("Request failed ({}).", 200),
            status: None,
        })
    }

    pub async fn get_dlc_info(&self, appid: &str, base_app_id: &str) -> SvcResult<DlcInfo> {
        let path = format!("/api/dlc/info?appid={appid}&base={base_app_id}");
        let res = self.send(Method::GET, &path, None, None).await?;
        res.json::<DlcInfo>()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))
    }

    pub async fn download_manifest(
        &self,
        appid: &str,
        source: &str,
        game_name: Option<&str>,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let mut path = format!(
            "/api/manifest/download?appid={appid}&source={}",
            urlencoding(source)
        );
        if let Some(name) = game_name.filter(|s| !s.is_empty()) {
            path.push_str(&format!("&game_name={}", urlencoding(name)));
        }
        self.download_file(&path, &format!("{appid}.zip"), progress)
            .await
    }

    pub async fn download_depot_manifest(
        &self,
        depot_id: i64,
        manifest_id: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let path = format!("/api/givemethemanifestpunk/{depot_id}/{manifest_id}");
        self.download_file(
            &path,
            &format!("{depot_id}_{manifest_id}.manifest"),
            progress,
        )
        .await
    }

    pub async fn generate_dlc(
        &self,
        appid: &str,
        base_app_id: &str,
        game_name: Option<&str>,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let mut path = format!("/api/dlc/generate?appid={appid}&base={base_app_id}");
        if let Some(name) = game_name.filter(|s| !s.is_empty()) {
            path.push_str(&format!("&game_name={}", urlencoding(name)));
        }
        self.download_file(&path, &format!("{appid}.lua"), progress)
            .await
    }

    /// Fetches a plain manifest URL (used by user-defined ExtraSources
    /// templates such as ManifestHub). No LuaTools auth header is attached.
    pub async fn download_custom_url(
        &self,
        url: &str,
        fallback_name: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| ServiceError::Download(e.to_string()))?;
        let status = res.status();
        if !status.is_success() {
            return Err(ServiceError::Api {
                message: format!("Download failed ({}).", status.as_u16()),
                status: Some(status.as_u16()),
            });
        }
        http_util::save_response_to_staging(res, fallback_name, progress.as_deref())
            .await
            .map_err(ServiceError::Download)
    }

    pub async fn get_denuvo_listings(&self) -> Option<DenuvoListingsResponse> {
        let res = self
            .http
            .get(format!("{}/api/denuvo/listings", config::API_BASE_URL))
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json::<DenuvoListingsResponse>().await.ok()
    }

    pub async fn get_denuvo_fixes(&self, appid: &str) -> Option<DenuvoFixesResponse> {
        let res = self
            .http
            .get(format!(
                "{}/api/denuvo/fixes?appid={}",
                config::API_BASE_URL,
                urlencoding(appid)
            ))
            .send()
            .await
            .ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json::<DenuvoFixesResponse>().await.ok()
    }

    pub async fn download_denuvo(
        &self,
        fix_id: &str,
        slot: &str,
        fallback_name: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let path = format!(
            "/api/denuvo/download?fix={}&slot={}",
            urlencoding(fix_id),
            urlencoding(slot)
        );
        let res = self.send(Method::GET, &path, None, None).await?;
        let parsed = res
            .json::<DenuvoDownloadResponse>()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))?;
        if parsed.url.trim().is_empty() {
            return Err(ServiceError::Api {
                message: "Empty download link.".into(),
                status: None,
            });
        }
        self.download_from_url(&parsed.url, fallback_name, progress)
            .await
    }

    async fn send(
        &self,
        method: Method,
        url: &str,
        body: Option<serde_json::Value>,
        extra_headers: Option<&[(&str, &str)]>,
    ) -> SvcResult<Response> {
        let token = self
            .auth
            .get_valid_access_token()
            .await
            .map_err(auth_error)?;
        let full_url = if url.starts_with("http://") || url.starts_with("https://") {
            url.to_string()
        } else {
            format!("{}{}", config::API_BASE_URL, url)
        };
        let mut req = self
            .http
            .request(method, full_url)
            .header("Authorization", format!("Bearer {token}"));
        if let Some(h) = extra_headers {
            for (k, v) in h {
                req = req.header(*k, *v);
            }
        }
        if let Some(json_body) = body {
            req = req.json(&json_body);
        }
        let res = req
            .send()
            .await
            .map_err(|e| ServiceError::Other(e.to_string()))?;
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        let mut message = format!("Request failed ({}).", status.as_u16());
        if let Ok(api_err) = serde_json::from_str::<ApiError>(&text) {
            if let Some(err) = api_err.error.filter(|s| !s.trim().is_empty()) {
                message = err;
            }
        }
        if status == StatusCode::UNAUTHORIZED {
            message = "Session expired. Sign in again.".to_string();
        }
        Err(ServiceError::Api {
            message,
            status: Some(status.as_u16()),
        })
    }

    async fn download_file(
        &self,
        path: &str,
        fallback_name: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let res = self.send(Method::GET, path, None, None).await?;
        http_util::save_response_to_staging(res, fallback_name, progress.as_deref())
            .await
            .map_err(ServiceError::Download)
    }

    pub async fn download_from_url(
        &self,
        url: &str,
        fallback_name: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| ServiceError::Download(e.to_string()))?;
        if !res.status().is_success() {
            return Err(ServiceError::Api {
                message: format!("Download failed ({}).", res.status().as_u16()),
                status: Some(res.status().as_u16()),
            });
        }
        http_util::save_response_to_staging(res, fallback_name, progress.as_deref())
            .await
            .map_err(ServiceError::Download)
    }
}

fn urlencoding(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

// ---------------------------------------------------------------------------
// Hubcap
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct HubcapService {
    http: reqwest::Client,
}

impl HubcapService {
    pub fn new() -> Self {
        Self::with_client(crate::net::client_with_defaults(Duration::from_secs(300)))
    }

    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub fn is_valid_key_format(key: Option<&str>) -> bool {
        let Some(key) = key else {
            return false;
        };
        let Some(rest) = key.strip_prefix("smm_") else {
            return false;
        };
        rest.len() == 96
            && rest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }

    pub async fn get_stats(&self, key: &str) -> Option<HubcapStats> {
        let url = format!(
            "{}/api/v1/user/stats?api_key={}",
            config::HUBCAP_BASE_URL,
            urlencoding(key)
        );
        let res = self.http.get(url).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json::<HubcapStats>().await.ok()
    }

    pub async fn check_status(&self, key: &str, appid: &str) -> Option<HubcapManifestStatus> {
        let url = format!(
            "{}/api/v1/status/{}",
            config::HUBCAP_BASE_URL,
            urlencoding(appid)
        );
        let res = self.http.get(url).bearer_auth(key).send().await.ok()?;
        if !res.status().is_success() {
            return None;
        }
        res.json::<HubcapManifestStatus>().await.ok()
    }

    pub async fn download_manifest(
        &self,
        appid: &str,
        key: &str,
        progress: Option<ProgressFn>,
    ) -> SvcResult<DownloadedFile> {
        let url = format!(
            "{}/api/v1/manifest/{}?api_key={}",
            config::HUBCAP_BASE_URL,
            urlencoding(appid),
            urlencoding(key)
        );
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| ServiceError::Download(e.to_string()))?;
        let status = res.status();
        if !status.is_success() {
            let message = match status {
                StatusCode::UNAUTHORIZED => "Invalid Hubcap API key.".to_string(),
                StatusCode::TOO_MANY_REQUESTS => "Hubcap daily limit reached.".to_string(),
                StatusCode::NOT_FOUND => {
                    "No manifest available on Hubcap for this app.".to_string()
                }
                _ => format!("Hubcap download failed ({}).", status.as_u16()),
            };
            return Err(ServiceError::Api {
                message,
                status: Some(status.as_u16()),
            });
        }
        http_util::save_response_to_staging(res, &format!("{appid}.zip"), progress.as_deref())
            .await
            .map_err(ServiceError::Download)
    }
}

impl Default for HubcapService {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// GitHub proxy with mirrors
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct GithubProxy {
    http: reqwest::Client,
    settings: Option<SettingsService>,
}

impl GithubProxy {
    pub fn new() -> Self {
        Self::with_client(crate::net::client_with_defaults(Duration::from_secs(300)))
    }

    pub fn with_client(http: reqwest::Client) -> Self {
        Self {
            http,
            settings: None,
        }
    }

    pub fn with_settings(http: reqwest::Client, settings: SettingsService) -> Self {
        Self {
            http,
            settings: Some(settings),
        }
    }

    fn github_token(&self) -> Option<String> {
        crate::github_auth::resolve_token(self.settings.as_ref()).map(|(token, _)| token)
    }

    fn apply_headers(
        &self,
        mut req: reqwest::RequestBuilder,
        candidate: &str,
    ) -> reqwest::RequestBuilder {
        req = req
            .header("User-Agent", config::USER_AGENT)
            .header("Accept", "application/vnd.github+json");
        if candidate.starts_with("https://api.github.com/") {
            req = req.header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(token) = self.github_token() {
                req = req.header("Authorization", format!("Bearer {token}"));
            }
        }
        req
    }

    fn is_github(url: &str) -> bool {
        let lower = url.to_ascii_lowercase();
        lower.starts_with("https://github.com/")
            || lower.starts_with("https://api.github.com/")
            || lower.starts_with("https://raw.githubusercontent.com/")
            || lower.starts_with("https://objects.githubusercontent.com/")
    }

    pub fn candidates(url: &str) -> Vec<String> {
        let mut out = vec![url.to_string()];
        if Self::is_github(url) {
            let mirrors: &[&str] = if url
                .to_ascii_lowercase()
                .starts_with("https://api.github.com/")
            {
                &config::GITHUB_API_MIRRORS
            } else {
                &config::GITHUB_DOWNLOAD_MIRRORS
            };
            for mirror in mirrors {
                out.push(format!("{mirror}{url}"));
            }
        }
        out
    }

    pub async fn send(&self, url: &str) -> Option<Response> {
        let mut last: Option<Response> = None;
        for candidate in Self::candidates(url) {
            match self
                .apply_headers(self.http.get(&candidate), &candidate)
                .send()
                .await
            {
                Ok(res) if res.status().is_success() => return Some(res),
                Ok(res) => last = Some(res),
                Err(_) => {}
            }
        }
        last
    }

    pub async fn send_text(&self, url: &str) -> Option<String> {
        let res = self.send(url).await?;
        res.text().await.ok()
    }

    pub async fn download_to_file(
        &self,
        url: &str,
        dest: &std::path::Path,
        progress: Option<&(dyn Fn(Option<f64>) + Send + Sync)>,
    ) -> Result<(), String> {
        let mut last_err = String::from("Could not download from GitHub or any mirror.");
        for candidate in Self::candidates(url) {
            let res = match self
                .apply_headers(self.http.get(&candidate), &candidate)
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                Ok(r) => {
                    last_err = format!("GitHub returned {}", r.status());
                    continue;
                }
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            };
            if let Some(parent) = dest.parent() {
                if tokio::fs::create_dir_all(parent).await.is_err() {
                    continue;
                }
            }
            let total = res.content_length();
            let mut file = match tokio::fs::File::create(dest).await {
                Ok(f) => f,
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            };
            use futures_util::StreamExt;
            use tokio::io::AsyncWriteExt;
            let mut stream = res.bytes_stream();
            let mut written: u64 = 0;
            let mut failed = false;
            while let Some(chunk) = stream.next().await {
                let Ok(chunk) = chunk else {
                    failed = true;
                    break;
                };
                if file.write_all(&chunk).await.is_err() {
                    failed = true;
                    break;
                }
                written += chunk.len() as u64;
                if let Some(cb) = progress {
                    let frac = total.filter(|t| *t > 0).map(|t| written as f64 / t as f64);
                    cb(frac);
                }
            }
            if !failed {
                let _ = file.flush().await;
                return Ok(());
            }
            last_err = format!("Download failed for {url}");
            let _ = tokio::fs::remove_file(dest).await;
        }
        Err(last_err)
    }
}

impl Default for GithubProxy {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// DonateKeysService
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct DonateKeysService {
    http: reqwest::Client,
    settings: SettingsService,
    cache: CacheService,
}

impl DonateKeysService {
    pub fn new(settings: SettingsService, cache: CacheService) -> Self {
        Self::with_client(
            crate::net::client_with_defaults(Duration::from_secs(15)),
            settings,
            cache,
        )
    }

    pub fn with_client(
        http: reqwest::Client,
        settings: SettingsService,
        cache: CacheService,
    ) -> Self {
        Self {
            http,
            settings,
            cache,
        }
    }

    pub async fn send_pending_if_enabled(&self) {
        if !self.settings.donate_keys() {
            return;
        }
        let Some(root) = steam::effective_steam_path(&self.settings) else {
            return;
        };
        let path = steam::config_vdf_path(&root);
        let Ok(content) = std::fs::read_to_string(path) else {
            return;
        };
        let keys = steam::extract_decryption_keys(&content);
        if keys.is_empty() {
            return;
        }
        let donated = self.cache.donated_app_ids();
        let fresh: Vec<(String, String)> = keys
            .into_iter()
            .filter(|(appid, _)| !donated.contains(appid))
            .collect();
        if fresh.is_empty() {
            return;
        }
        let body = fresh
            .iter()
            .map(|(a, k)| format!("{a}:{k}"))
            .collect::<Vec<_>>()
            .join(",");
        let url = format!("{}/donatekeys/send", config::MANIFEST_BACKEND_URL);
        let res = self
            .http
            .post(url)
            .header("User-Agent", config::DONATE_KEYS_USER_AGENT)
            .header("Content-Type", "text/plain")
            .body(body)
            .send()
            .await;
        if let Ok(res) = res {
            if res.status() == StatusCode::OK {
                let mut all = donated;
                for (a, _) in fresh {
                    if !all.contains(&a) {
                        all.push(a);
                    }
                }
                self.cache.save_donated_app_ids(all);
            }
        }
    }
}

/// Fetch the latest release of a GitHub repository through `GithubProxy`.
pub async fn fetch_latest_release(
    gh: &GithubProxy,
    owner: &str,
    repo: &str,
) -> Option<GithubRelease> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let res = gh.send(&url).await?;
    res.json::<GithubRelease>().await.ok()
}

pub fn asset_digest(release: &GithubRelease, name: &str) -> Option<String> {
    release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .and_then(|a| a.digest.as_deref())
        .and_then(parse_digest)
}

pub fn parse_digest(digest: &str) -> Option<String> {
    let d = digest.trim();
    if d.is_empty() {
        return None;
    }
    Some(
        d.split_once(':')
            .map(|(_, b)| b)
            .unwrap_or(d)
            .trim()
            .to_ascii_lowercase(),
    )
}

pub fn find_asset<'a>(release: &'a GithubRelease, name: &str) -> Option<&'a GithubAsset> {
    release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
}

/// Update manifest used by BetterSteamTools-compatible backends (`version`,
/// `path`, `sha256` lines).
#[derive(Debug, Clone)]
pub struct UpdateManifest {
    pub version: String,
    pub file: String,
    pub sha256: String,
}

pub fn parse_update_manifest(toml: &str) -> Option<UpdateManifest> {
    let mut version = None;
    let mut path = None;
    let mut sha256 = None;
    for raw in toml.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"').to_string();
            match k {
                "version" => version = Some(v),
                "path" => path = Some(v),
                "sha256" => sha256 = Some(v.to_ascii_lowercase()),
                _ => {}
            }
        }
    }
    let version = version.filter(|s| !s.is_empty())?;
    let path = path.filter(|s| !s.is_empty())?;
    let sha256 = sha256.filter(|s| !s.is_empty())?;
    let file = std::path::Path::new(&path)
        .file_name()?
        .to_string_lossy()
        .to_string();
    Some(UpdateManifest {
        version,
        file,
        sha256,
    })
}

pub fn analytics_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("http client")
}

pub async fn track_app_launch() {
    if !matches!(
        std::env::var("VIGILANTE_TELEMETRY").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    ) {
        return;
    }
    let url = format!("{}/api/send", config::UMAMI_HOST);
    let body = json!({
        "type": "event",
        "payload": {
            "website": config::UMAMI_WEBSITE_ID,
            "hostname": config::UMAMI_HOSTNAME,
            "url": format!("/launch/{}", config::APP_VERSION),
            "title": "App Launch"
        }
    });
    let _ = analytics_client()
        .post(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .json(&body)
        .send()
        .await;
}

pub fn config_path() -> PathBuf {
    paths::config_dir()
}
