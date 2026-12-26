//! Built-in manifest/fix providers beyond LuaTools and Hubcap.
//!
//! Covers the public Ryuu generator, Walftech's proof-of-work gate,
//! DepotBox's REST API, SkyFix GitHub releases, and the Manilua desktop
//! session proxy used by SteamTools/LuaVault.

use std::collections::HashMap;
use std::time::Duration;

use base64::Engine;
use hmac::{Hmac, Mac};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::api::{ServiceError, SvcResult};
use crate::core::AppCore;
use crate::http_util::{self, ProgressFn};
use crate::models::{
    DenuvoFix, DenuvoFixesResponse, DenuvoGameListing, DenuvoListingsResponse, DenuvoTag,
    DownloadedFile, GithubRelease,
};
use crate::net;

pub const RYUU_BASE_URL: &str = "https://generator.ryuu.lol";
pub const WALFTECH_BASE_URL: &str = "https://walftech.com";
pub const DEPOTBOX_BASE_URL: &str = "https://depotbox.lol";
pub const MANILUA_BASE_URL: &str = "https://manilua.steamtools.app";
pub const SKYFIX_RELEASE_URL: &str =
    "https://api.github.com/repos/skyflarefox/fix/releases/tags/fix";
pub const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, Default)]
pub struct ProviderAccount {
    pub username: String,
    pub user_id: String,
    pub avatar: Option<String>,
    pub tier: Option<String>,
    pub premium: bool,
}

#[derive(Debug, Clone)]
pub struct PairStart {
    pub request_id: String,
    pub code: String,
    pub expires_in_ms: u64,
}

pub fn http_client() -> Client {
    net::client_with_defaults(Duration::from_secs(60))
}

pub fn download_client() -> Client {
    net::client_with_defaults(Duration::from_secs(900))
}

fn browser(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    req.header("User-Agent", BROWSER_UA)
}

fn provider_error(status: StatusCode, body: &str, fallback: &str) -> ServiceError {
    let trimmed = body.trim();
    let message = serde_json::from_str::<Value>(trimmed)
        .ok()
        .and_then(|v| {
            v.get("error")
                .or_else(|| v.get("message"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if trimmed.is_empty() || trimmed.starts_with('<') {
                format!("{fallback} ({})", status.as_u16())
            } else {
                format!(
                    "{fallback}: {}",
                    trimmed.chars().take(160).collect::<String>()
                )
            }
        });
    ServiceError::Api {
        message,
        status: Some(status.as_u16()),
    }
}

async fn save_response(
    res: reqwest::Response,
    fallback_name: &str,
    progress: Option<ProgressFn>,
    fallback_error: &str,
) -> SvcResult<DownloadedFile> {
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        return Err(provider_error(status, &body, fallback_error));
    }
    http_util::save_response_to_staging(res, fallback_name, progress.as_deref())
        .await
        .map_err(ServiceError::Download)
}

// ---------------------------------------------------------------------------
// Ryuu
// ---------------------------------------------------------------------------

async fn ryuu_lua_exists(http: &Client, appid: &str) -> bool {
    let url = format!("{RYUU_BASE_URL}/api/download/{appid}?file_type=lua");
    browser(http.head(url))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

pub async fn ryuu_check(http: &Client, appid: &str) -> bool {
    ryuu_lua_exists(http, appid).await
}

pub async fn ryuu_download(
    http: &Client,
    appid: &str,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    let url = format!("{RYUU_BASE_URL}/api/download/{appid}?file_type=manifest");
    let res = browser(http.get(url))
        .send()
        .await
        .map_err(|e| ServiceError::Download(e.to_string()))?;
    save_response(
        res,
        &format!("{appid}.zip"),
        progress,
        "Ryuu download failed",
    )
    .await
}

// ---------------------------------------------------------------------------
// Walftech (proof-of-work gate)
// ---------------------------------------------------------------------------

pub async fn walftech_check(http: &Client, appid: &str) -> bool {
    let url = format!("{WALFTECH_BASE_URL}/gen_download.php?id={appid}");
    browser(http.head(url))
        .header("Referer", format!("{WALFTECH_BASE_URL}/generator.html"))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn solve_walftech_pow(challenge: &str, difficulty: u32) -> Option<String> {
    let prefix = "0".repeat(difficulty.clamp(1, 7) as usize);
    for nonce in 0u64..20_000_000 {
        let digest = Sha256::digest(format!("{challenge}:{nonce}").as_bytes());
        if hex::encode(digest).starts_with(&prefix) {
            return Some(nonce.to_string());
        }
    }
    None
}

async fn walftech_gate_token(http: &Client, appid: &str, source: &str) -> Result<String, String> {
    let gate_url = format!("{WALFTECH_BASE_URL}/gate.php");
    let res = browser(http.post(&gate_url))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", WALFTECH_BASE_URL)
        .header("Referer", format!("{WALFTECH_BASE_URL}/generator.html"))
        .json(&json!({ "action": "challenge", "source": source }))
        .send()
        .await
        .map_err(|e| format!("Walftech verification unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(match status.as_u16() {
            403 => "Walftech verification was blocked by Cloudflare.".to_string(),
            429 => "Walftech verification is rate limited; try again later.".to_string(),
            code => format!("Walftech verification failed ({code})."),
        });
    }
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|_| "Walftech returned an invalid verification challenge.".to_string())?;
    if parsed.get("ok").and_then(Value::as_bool) != Some(true) {
        return Err(parsed
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Walftech verification is unavailable.")
            .to_string());
    }
    let challenge = parsed
        .get("challenge")
        .and_then(Value::as_str)
        .ok_or_else(|| "Walftech challenge was missing.".to_string())?
        .to_string();
    let difficulty = parsed
        .get("difficulty")
        .and_then(Value::as_u64)
        .unwrap_or(4) as u32;
    let nonce = solve_walftech_pow(&challenge, difficulty)
        .ok_or_else(|| "Could not solve Walftech verification.".to_string())?;

    let res = browser(http.post(&gate_url))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/plain, */*")
        .header("Origin", WALFTECH_BASE_URL)
        .header("Referer", format!("{WALFTECH_BASE_URL}/generator.html"))
        .json(&json!({
            "action": "redeem",
            "source": source,
            "id": appid,
            "challenge": challenge,
            "nonce": nonce,
        }))
        .send()
        .await
        .map_err(|e| format!("Walftech verification failed: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Walftech verification failed ({}).",
            status.as_u16()
        ));
    }
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|_| "Walftech returned an invalid verification token.".to_string())?;
    parsed
        .get("token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "Walftech did not return a verification token.".to_string())
}

pub async fn walftech_download(
    http: &Client,
    appid: &str,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    // Walftech's public generator downloads DB archives through proxy.php,
    // which fronts the S3 cache and works without the interactive ad/PoW gate.
    let target = format!("https://steamgames554.s3.us-east-1.amazonaws.com/{appid}.zip");
    let proxied = format!("{WALFTECH_BASE_URL}/proxy.php?url={}", urlencode(&target));
    let res = browser(http.get(proxied))
        .header("Referer", format!("{WALFTECH_BASE_URL}/generator.html"))
        .send()
        .await
        .map_err(|e| ServiceError::Download(e.to_string()))?;
    if res.status().is_success() {
        return save_response(
            res,
            &format!("{appid}.zip"),
            progress,
            "Walftech download failed",
        )
        .await;
    }

    let mut last_err = format!("Walftech download failed ({}).", res.status().as_u16());
    for (source, endpoint) in [
        (
            "db",
            format!("{WALFTECH_BASE_URL}/gen_download.php?id={appid}"),
        ),
        (
            "pr",
            format!("{WALFTECH_BASE_URL}/depotbox_lua.php?id={appid}"),
        ),
    ] {
        let token = match walftech_gate_token(http, appid, source).await {
            Ok(token) => token,
            Err(err) => {
                last_err = err;
                continue;
            }
        };
        let url = if source == "db" {
            format!("{endpoint}&token={}", urlencode(&token))
        } else {
            format!("{endpoint}&token={}&format=full", urlencode(&token))
        };
        let res = match browser(http.get(url))
            .header("Referer", format!("{WALFTECH_BASE_URL}/generator.html"))
            .send()
            .await
        {
            Ok(res) => res,
            Err(err) => {
                last_err = format!("Walftech download failed: {err}");
                continue;
            }
        };
        if res.status().is_success() {
            return save_response(
                res,
                &format!("{appid}.zip"),
                progress,
                "Walftech download failed",
            )
            .await;
        }
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        last_err = format!(
            "Walftech download failed ({}){}",
            status.as_u16(),
            if body.trim().starts_with('<') {
                String::new()
            } else if body.trim().is_empty() {
                String::new()
            } else {
                format!(": {}", body.trim().chars().take(140).collect::<String>())
            }
        );
    }
    Err(ServiceError::Api {
        message: last_err,
        status: None,
    })
}

// ---------------------------------------------------------------------------
// DepotBox (REST API key)
// ---------------------------------------------------------------------------

pub async fn validate_depotbox_key(http: &Client, key: &str) -> Result<String, String> {
    let res = browser(http.get(format!("{DEPOTBOX_BASE_URL}/api/usage/stats")))
        .header("X-API-Key", key)
        .send()
        .await
        .map_err(|e| format!("DepotBox is unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&body).ok();
    if !status.is_success() {
        return Err(parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("DepotBox rejected the API key.")
            .to_string());
    }
    if parsed
        .as_ref()
        .and_then(|v| v.get("success"))
        .and_then(Value::as_bool)
        == Some(false)
    {
        return Err(parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("DepotBox rejected the API key.")
            .to_string());
    }
    let all_time = parsed
        .as_ref()
        .and_then(|v| v.pointer("/stats/allTime"))
        .and_then(Value::as_u64);
    Ok(match all_time {
        Some(n) => format!("API key active · {n} requests all-time"),
        None => "API key active".to_string(),
    })
}

pub async fn depotbox_check(http: &Client, key: &str, appid: &str) -> bool {
    let url = format!("{DEPOTBOX_BASE_URL}/api/games/{appid}/availability");
    let res = match browser(http.get(url)).header("X-API-Key", key).send().await {
        Ok(res) => res,
        Err(_) => return false,
    };
    if !res.status().is_success() {
        return false;
    }
    let Ok(v) = res.json::<Value>().await else {
        return false;
    };
    if v.get("success").and_then(Value::as_bool) == Some(false) {
        return false;
    }
    if v.get("available").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    if let Some(sources) = v.get("sources").and_then(Value::as_object) {
        return sources.values().any(|x| x.as_bool() == Some(true));
    }
    if let Some(data) = v.get("data") {
        if data.get("available").and_then(Value::as_bool) == Some(true) {
            return true;
        }
    }
    true
}

pub async fn depotbox_download(
    http: &Client,
    key: &str,
    appid: &str,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    let url = format!("{DEPOTBOX_BASE_URL}/api/direct-download?appid={appid}");
    let res = browser(http.get(url))
        .header("X-API-Key", key)
        .send()
        .await
        .map_err(|e| ServiceError::Download(e.to_string()))?;
    save_response(
        res,
        &format!("{appid}.zip"),
        progress,
        "DepotBox download failed",
    )
    .await
}

// ---------------------------------------------------------------------------
// Manilua desktop auth + signed proxy (SteamTools / LuaVault / DepotBox / Ryuu)
// ---------------------------------------------------------------------------

pub fn machine_hwid() -> String {
    let mut raw = String::new();
    for path in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(text) = std::fs::read_to_string(path) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                raw = trimmed.to_string();
                break;
            }
        }
    }
    if raw.is_empty() {
        raw = std::env::var("HOSTNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "vigilante-launcher".into());
    }
    hex::encode(Sha256::digest(raw.as_bytes()))[..32].to_string()
}

pub fn signing_key_from_token(token: &str) -> Option<String> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    if let Some(idx) = token.rfind('.') {
        let payload = &token[idx + 1..];
        if payload.is_empty() {
            return None;
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload))
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(payload))
            .ok()?;
        if let Ok(value) = serde_json::from_slice::<Value>(&decoded) {
            if let Some(key) = value
                .get("rk")
                .or_else(|| value.get("key"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                return Some(key.to_string());
            }
        }
        if let Ok(text) = String::from_utf8(decoded) {
            let trimmed = text.trim().trim_matches('"');
            if !trimmed.is_empty() && !trimmed.contains(' ') {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

pub fn sign_proxy_headers(
    method: &str,
    path: &str,
    body: &str,
    token: &str,
) -> HashMap<String, String> {
    sign_proxy_headers_with(method, path, body, token, None, None)
}

fn sign_proxy_headers_with(
    method: &str,
    path: &str,
    body: &str,
    token: &str,
    timestamp: Option<&str>,
    nonce: Option<&str>,
) -> HashMap<String, String> {
    let Some(key) = signing_key_from_token(token) else {
        return HashMap::new();
    };
    let ts = timestamp
        .map(str::to_string)
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis().to_string());
    let nonce = nonce.map(str::to_string).unwrap_or_else(|| {
        let mut bytes = [0u8; 16];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
        hex::encode(bytes)
    });
    let body_hash = hex::encode(Sha256::digest(body.as_bytes()));
    let message = format!("{method}\n{path}\n\n{ts}\n{nonce}\n{body_hash}");
    let mut mac =
        <Hmac<Sha256> as Mac>::new_from_slice(key.as_bytes()).expect("HMAC accepts any key length");
    mac.update(message.as_bytes());
    let signature = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    let mut headers = HashMap::new();
    headers.insert("X-ST-Ts".to_string(), ts);
    headers.insert("X-ST-Nonce".to_string(), nonce);
    headers.insert("X-ST-Sign".to_string(), signature);
    headers
}

fn parse_account(value: &Value) -> ProviderAccount {
    let source = value
        .get("user")
        .or_else(|| value.get("data").and_then(|d| d.get("user")))
        .unwrap_or(value);
    let username = json_string(source, &["username", "name", "display_name", "global_name"])
        .unwrap_or_else(|| "account".into());
    let user_id = json_string(source, &["user_id", "id", "userId"]).unwrap_or_default();
    let avatar = json_string(source, &["avatar", "avatar_url"]);
    let tier = json_string(source, &["tier"]).or_else(|| json_string(value, &["tier"]));
    let premium = source
        .get("premium")
        .and_then(Value::as_bool)
        .or_else(|| value.get("premium").and_then(Value::as_bool))
        .unwrap_or(false);
    ProviderAccount {
        username,
        user_id,
        avatar,
        tier,
        premium,
    }
}

pub async fn validate_steamtools_token(
    http: &Client,
    token: &str,
) -> Result<ProviderAccount, String> {
    let res = browser(http.get(format!("{MANILUA_BASE_URL}/api/desktop/me")))
        .header("Accept", "application/json")
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| format!("SteamTools auth server unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&body).ok();
    if !status.is_success() {
        return Err(parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("SteamTools rejected the session token.")
            .to_string());
    }
    let value = parsed.ok_or_else(|| "Invalid SteamTools session response.".to_string())?;
    Ok(parse_account(&value))
}

pub async fn pair_begin(http: &Client) -> Result<PairStart, String> {
    let res = browser(http.post(format!("{MANILUA_BASE_URL}/api/desktop/pair/begin")))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({ "hwid": machine_hwid() }))
        .send()
        .await
        .map_err(|e| format!("SteamTools auth server unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&body).ok();
    if !status.is_success() {
        let error = parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("Could not start SteamTools login.");
        return Err(match error {
            "missing_hwid" => "Could not identify this machine.".into(),
            "rate_limited" => "Too many login attempts; wait a few minutes.".into(),
            other => other.to_string(),
        });
    }
    let value = parsed.ok_or_else(|| "Invalid SteamTools login response.".to_string())?;
    let request_id = value
        .get("requestId")
        .or_else(|| value.get("request_id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "SteamTools login response was missing requestId.".to_string())?
        .to_string();
    let code = value
        .get("code")
        .and_then(Value::as_str)
        .ok_or_else(|| "SteamTools login response was missing code.".to_string())?
        .to_string();
    let expires_in_ms = value
        .get("expiresInMs")
        .or_else(|| value.get("expires_in_ms"))
        .and_then(Value::as_u64)
        .unwrap_or(300_000);
    Ok(PairStart {
        request_id,
        code,
        expires_in_ms,
    })
}

pub async fn pair_status(
    http: &Client,
    request_id: &str,
) -> Result<Option<(String, ProviderAccount)>, String> {
    let res = browser(http.get(format!("{MANILUA_BASE_URL}/api/desktop/pair/status")))
        .query(&[("requestId", request_id), ("hwid", machine_hwid().as_str())])
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("SteamTools auth server unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&body)
        .map_err(|_| "Invalid SteamTools login status response.".to_string())?;
    if !status.is_success() {
        if value.get("status").and_then(Value::as_str) == Some("expired") {
            return Ok(None);
        }
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("SteamTools login status failed.")
            .to_string());
    }
    if value.get("authenticated").and_then(Value::as_bool) != Some(true) {
        if value.get("status").and_then(Value::as_str) == Some("expired") {
            return Ok(None);
        }
        return Ok(None);
    }
    let token = json_string(&value, &["token", "session_token", "access_token"])
        .or_else(|| {
            value
                .get("data")
                .and_then(|d| json_string(d, &["token", "session_token", "access_token"]))
        })
        .ok_or_else(|| "SteamTools login succeeded without a session token.".to_string())?;
    let account = parse_account(&value);
    Ok(Some((token, account)))
}

fn find_url(value: &Value) -> Option<String> {
    match value {
        Value::String(s)
            if s.starts_with("http://") || s.starts_with("https://") || s.starts_with('/') =>
        {
            Some(s.clone())
        }
        Value::Array(items) => items.iter().find_map(find_url),
        Value::Object(map) => {
            for key in [
                "url",
                "download_url",
                "downloadUrl",
                "link",
                "href",
                "download",
            ] {
                if let Some(found) = map.get(key).and_then(find_url) {
                    return Some(found);
                }
            }
            map.values().find_map(find_url)
        }
        _ => None,
    }
}

pub async fn manilua_authorize_download(
    http: &Client,
    token: &str,
    provider: &str,
    appid: &str,
) -> Result<String, ServiceError> {
    let res = browser(http.post(format!("{MANILUA_BASE_URL}/api/desktop/install")))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .bearer_auth(token)
        .json(&json!({
            "appid": appid,
            "provider": provider,
            "hwid": machine_hwid(),
        }))
        .send()
        .await
        .map_err(|e| ServiceError::Other(e.to_string()))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(provider_error(
            status,
            &body,
            "SteamTools authorization failed",
        ));
    }
    let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    Ok(json_string(&value, &["ticket"]).unwrap_or_default())
}

pub async fn manilua_proxy_post(
    http: &Client,
    token: &str,
    provider: &str,
    action: &str,
    extra: Value,
) -> Result<Value, String> {
    let mut body = serde_json::Map::new();
    body.insert("provider".into(), Value::String(provider.into()));
    body.insert("action".into(), Value::String(action.into()));
    if let Value::Object(extra) = extra {
        body.extend(extra);
    }
    let res = browser(http.post(format!("{MANILUA_BASE_URL}/api/desktop/proxy")))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .bearer_auth(token)
        .json(&Value::Object(body))
        .send()
        .await
        .map_err(|e| format!("SteamTools proxy unreachable: {e}"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&text).ok();
    if !status.is_success() {
        let message = parsed
            .as_ref()
            .and_then(|v| v.get("error").or_else(|| v.get("message")))
            .and_then(Value::as_str)
            .unwrap_or("SteamTools proxy request failed.");
        return Err(message.to_string());
    }
    Ok(parsed.unwrap_or(Value::Null))
}

pub async fn manilua_download(
    http: &Client,
    token: &str,
    provider: &str,
    appid: &str,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    let ticket = manilua_authorize_download(http, token, provider, appid)
        .await
        .unwrap_or_default();
    let payload = json!({
        "provider": provider,
        "action": "download",
        "appid": appid,
        "ticket": ticket,
    });
    let body = serde_json::to_string(&payload).map_err(|e| ServiceError::Other(e.to_string()))?;
    let path = "/api/desktop/proxy";
    let mut request = browser(http.post(format!("{MANILUA_BASE_URL}{path}")))
        .header("Content-Type", "application/json")
        .header("Accept", "*/*")
        .bearer_auth(token)
        .body(body.clone());
    for (key, value) in sign_proxy_headers("POST", path, &body, token) {
        request = request.header(&key, &value);
    }
    let res = request
        .send()
        .await
        .map_err(|e| ServiceError::Download(e.to_string()))?;
    let status = res.status();
    if !status.is_success() {
        let text = res.text().await.unwrap_or_default();
        return Err(provider_error(
            status,
            &text,
            "SteamTools proxy download failed",
        ));
    }
    let content_type = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let has_attachment = res
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .is_some();
    if content_type.contains("json") && !has_attachment {
        let text = res.text().await.unwrap_or_default();
        let value: Value =
            serde_json::from_str(&text).map_err(|e| ServiceError::Other(e.to_string()))?;
        let Some(url) = find_url(&value) else {
            let message = value
                .get("error")
                .or_else(|| value.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("SteamTools proxy returned no download URL.");
            return Err(ServiceError::Api {
                message: message.to_string(),
                status: None,
            });
        };
        let download_url = if url.starts_with('/') {
            format!("{MANILUA_BASE_URL}{url}")
        } else {
            url
        };
        let mut req = browser(http.get(&download_url));
        if download_url.starts_with(MANILUA_BASE_URL) {
            req = req.bearer_auth(token);
        }
        let res = req
            .send()
            .await
            .map_err(|e| ServiceError::Download(e.to_string()))?;
        return save_response(
            res,
            &format!("{appid}.zip"),
            progress,
            "Provider download failed",
        )
        .await;
    }
    http_util::save_response_to_staging(res, &format!("{appid}.zip"), progress.as_deref())
        .await
        .map_err(ServiceError::Download)
}

// ---------------------------------------------------------------------------
// Provider fixes (Ryuu + SkyFix)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ProviderFix {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub filename: String,
    pub url: String,
    pub size: Option<String>,
    pub badges: Vec<String>,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct ProviderFixGame {
    pub appid: String,
    pub name: String,
    pub fixes: Vec<ProviderFix>,
}

fn json_string(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(v) = value.get(*key) {
            if let Some(s) = v.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            if let Some(n) = v.as_i64() {
                return Some(n.to_string());
            }
        }
    }
    None
}

pub async fn ryuu_fix_games(http: &Client) -> Option<Vec<ProviderFixGame>> {
    let res = browser(http.get(format!("{RYUU_BASE_URL}/files/fixes.json")))
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let value = res.json::<Value>().await.ok()?;
    let items = value.as_array()?;
    let mut out = Vec::new();
    for item in items {
        let Some(appid) = json_string(item, &["appid", "appId"]) else {
            continue;
        };
        let name = json_string(item, &["name"]).unwrap_or_else(|| format!("App {appid}"));
        let mut fixes = Vec::new();
        if let Some(entries) = item.get("fixes").and_then(Value::as_array) {
            for entry in entries {
                let url = json_string(entry, &["href", "url", "download_url"]).unwrap_or_default();
                if url.is_empty() {
                    continue;
                }
                let filename = json_string(entry, &["filename", "file", "name"])
                    .unwrap_or_else(|| url.rsplit('/').next().unwrap_or("fix.zip").to_string());
                let size = json_string(entry, &["size"]);
                let badges = entry
                    .get("badges")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let title = filename.trim_end_matches(".zip").replace(['_'], " ");
                let description = if badges.is_empty() {
                    Some(format!("Ryuu fix archive · {filename}"))
                } else {
                    Some(format!("Ryuu fix · {}", badges.join(" · ")))
                };
                fixes.push(ProviderFix {
                    id: format!("ryuu:{}", filename),
                    title,
                    description,
                    filename: filename.clone(),
                    url,
                    size,
                    badges,
                    source: "Ryuu".into(),
                });
            }
        }
        if !fixes.is_empty() {
            out.push(ProviderFixGame { appid, name, fixes });
        }
    }
    Some(out)
}

pub async fn skyfix_release(core: &AppCore) -> Option<GithubRelease> {
    let text = core.github.send_text(SKYFIX_RELEASE_URL).await?;
    serde_json::from_str::<GithubRelease>(&text).ok()
}

fn skyfix_fix_from_asset(asset: &crate::models::GithubAsset) -> Option<(String, ProviderFix)> {
    let name = asset.name.trim();
    let (appid, rest) = name.split_once('_')?;
    if appid.is_empty() || !appid.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let tag = rest.trim_end_matches(".zip").trim_end_matches(".ZIP");
    if tag.is_empty() || asset.browser_download_url.is_empty() {
        return None;
    }
    let size = if asset.size > 0 {
        Some(format!("{:.1} MB", asset.size as f64 / 1_048_576.0))
    } else {
        None
    };
    let fix = ProviderFix {
        id: format!("skyfix:{}", asset.name),
        title: format!("SkyFix ({})", tag.replace('_', " ")),
        description: Some(format!("SkyFix · {} fix archive · {}", tag, asset.name)),
        filename: asset.name.clone(),
        url: asset.browser_download_url.clone(),
        size,
        badges: vec![tag.to_string()],
        source: "SkyFix".into(),
    };
    Some((appid.to_string(), fix))
}

fn fix_tags(badges: &[String]) -> Vec<DenuvoTag> {
    badges
        .iter()
        .map(|badge| DenuvoTag {
            id: badge.to_ascii_lowercase().replace(' ', "-"),
            name: badge.clone(),
            slug: badge.to_ascii_lowercase().replace(' ', "-"),
            color: None,
        })
        .collect()
}

fn provider_fix_to_model(fix: &ProviderFix) -> DenuvoFix {
    DenuvoFix {
        id: fix.id.clone(),
        title: fix.title.clone(),
        description: fix.description.clone(),
        tags: fix_tags(&fix.badges),
        has_manifest: false,
        has_fix: true,
        manifest_filename: None,
        fix_filename: Some(fix.filename.clone()),
        created_at: None,
        source: Some(fix.source.clone()),
        download_url: Some(fix.url.clone()),
        size: fix.size.clone(),
        badges: fix.badges.clone(),
    }
}

fn merge_fix(response: &mut DenuvoFixesResponse, fix: DenuvoFix) {
    if response.fixes.iter().any(|existing| existing.id == fix.id) {
        return;
    }
    response.fixes.push(fix);
}

pub async fn fetch_fix_listings(core: &AppCore) -> Option<DenuvoListingsResponse> {
    let http = http_client();
    let (api, ryuu, skyfix) = tokio::join!(
        core.api.get_denuvo_listings(),
        ryuu_fix_games(&http),
        skyfix_release(core)
    );

    let mut games: Vec<DenuvoGameListing> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut tags: Vec<DenuvoTag> = Vec::new();

    let push_game = |game: DenuvoGameListing,
                     index: &mut HashMap<String, usize>,
                     games: &mut Vec<DenuvoGameListing>| {
        if let Some(&idx) = index.get(&game.appid) {
            let existing = &mut games[idx];
            existing.fix_count += game.fix_count;
            if existing.name.trim().is_empty() || existing.name.starts_with("App ") {
                existing.name = game.name;
            }
            if existing.header_image.is_none() {
                existing.header_image = game.header_image;
            }
            if existing.tags.is_empty() {
                existing.tags = game.tags;
            }
        } else {
            index.insert(game.appid.clone(), games.len());
            games.push(game);
        }
    };

    let mut any = false;
    if let Some(api) = api {
        any = true;
        for tag in api.tags {
            if !tags.iter().any(|t| t.id == tag.id) {
                tags.push(tag);
            }
        }
        for game in api.games {
            push_game(game, &mut index, &mut games);
        }
    }
    if let Some(ryuu) = ryuu {
        any = true;
        for game in ryuu {
            let tags = fix_tags(
                &game
                    .fixes
                    .iter()
                    .flat_map(|f| f.badges.iter().cloned())
                    .collect::<Vec<_>>(),
            );
            push_game(
                DenuvoGameListing {
                    appid: game.appid.clone(),
                    name: game.name,
                    header_image: Some(format!(
                        "https://generator.ryuu.lol/files/images/{}.jpg",
                        game.appid
                    )),
                    fix_count: game.fixes.len() as i32,
                    tags,
                },
                &mut index,
                &mut games,
            );
        }
    }
    if let Some(release) = skyfix {
        any = true;
        let mut grouped: HashMap<String, Vec<&crate::models::GithubAsset>> = HashMap::new();
        for asset in &release.assets {
            if let Some((appid, _)) = skyfix_fix_from_asset(asset) {
                grouped.entry(appid).or_default().push(asset);
            }
        }
        for (appid, assets) in grouped {
            let id: i64 = appid.parse().unwrap_or(0);
            let name = core
                .app_info
                .get_cached(id)
                .map(|info| info.name)
                .or_else(|| core.app_list.get_name(id))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("App {appid}"));
            let tags = fix_tags(
                &assets
                    .iter()
                    .filter_map(|a| skyfix_fix_from_asset(a).map(|(_, f)| f.badges))
                    .flatten()
                    .collect::<Vec<_>>(),
            );
            let header_image = Some(format!(
                "https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg"
            ));
            push_game(
                DenuvoGameListing {
                    appid,
                    name,
                    header_image,
                    fix_count: assets.len() as i32,
                    tags,
                },
                &mut index,
                &mut games,
            );
        }
    }
    if !any {
        return None;
    }
    games.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    Some(DenuvoListingsResponse { games, tags })
}

pub async fn fetch_fixes(core: &AppCore, appid: &str) -> Option<DenuvoFixesResponse> {
    let http = http_client();
    let (api, ryuu, skyfix) = tokio::join!(
        core.api.get_denuvo_fixes(appid),
        ryuu_fix_games(&http),
        skyfix_release(core)
    );
    let mut response = api;
    if let Some(games) = ryuu {
        for game in games.into_iter().filter(|g| g.appid == appid) {
            let mut target = response.take().unwrap_or_else(|| DenuvoFixesResponse {
                appid: appid.to_string(),
                name: game.name.clone(),
                header_image: Some(format!(
                    "https://generator.ryuu.lol/files/images/{appid}.jpg"
                )),
                fixes: Vec::new(),
            });
            if target.name.trim().is_empty() {
                target.name = game.name;
            }
            for fix in game.fixes {
                merge_fix(&mut target, provider_fix_to_model(&fix));
            }
            response = Some(target);
        }
    }
    if let Some(release) = skyfix {
        let matching: Vec<_> = release
            .assets
            .iter()
            .filter_map(|asset| {
                skyfix_fix_from_asset(asset)
                    .filter(|(id, _)| id == appid)
                    .map(|(_, fix)| fix)
            })
            .collect();
        if !matching.is_empty() {
            let id: i64 = appid.parse().unwrap_or(0);
            let name = core
                .app_info
                .get_cached(id)
                .map(|info| info.name)
                .or_else(|| core.app_list.get_name(id))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("App {appid}"));
            let mut target = response.take().unwrap_or_else(|| DenuvoFixesResponse {
                appid: appid.to_string(),
                name: name.clone(),
                header_image: Some(format!(
                    "https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg"
                )),
                fixes: Vec::new(),
            });
            if target.name.trim().is_empty() {
                target.name = name;
            }
            for fix in matching {
                merge_fix(&mut target, provider_fix_to_model(&fix));
            }
            response = Some(target);
        }
    }
    response
}

// ---------------------------------------------------------------------------
// Ryuu tool API key validation
// ---------------------------------------------------------------------------

pub async fn validate_ryuu_key(http: &Client, key: &str) -> Result<ProviderAccount, String> {
    let res = browser(http.post(format!("{RYUU_BASE_URL}/api/verify_auth_key")))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .header("X-Auth-Key", key)
        .json(&json!({ "auth_key": key }))
        .send()
        .await
        .map_err(|e| format!("Ryuu is unreachable: {e}"))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let parsed: Option<Value> = serde_json::from_str(&body).ok();
    if !status.is_success() {
        return Err(parsed
            .as_ref()
            .and_then(|v| v.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("Ryuu rejected the API key.")
            .to_string());
    }
    let value = parsed.ok_or_else(|| "Invalid Ryuu API key response.".to_string())?;
    Ok(parse_account(&value))
}

fn urlencode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_key_extracted_from_last_token_segment() {
        let payload = base64::engine::general_purpose::STANDARD.encode(r#"{"rk":"secret-key"}"#);
        let token = format!("header.payload.{payload}");
        assert_eq!(
            signing_key_from_token(&token).as_deref(),
            Some("secret-key")
        );
        assert_eq!(signing_key_from_token("no-key-here"), None);
    }

    #[test]
    fn proxy_signature_uses_documented_message_format() {
        let payload = base64::engine::general_purpose::STANDARD.encode(r#"{"rk":"k"}"#);
        let token = format!("a.b.{payload}");
        let headers = sign_proxy_headers_with(
            "POST",
            "/api/desktop/proxy",
            r#"{"action":"download"}"#,
            &token,
            Some("1700000000000"),
            Some("abcd"),
        );
        assert_eq!(
            headers.get("X-ST-Ts").map(String::as_str),
            Some("1700000000000")
        );
        assert_eq!(headers.get("X-ST-Nonce").map(String::as_str), Some("abcd"));
        let body_hash = hex::encode(Sha256::digest(r#"{"action":"download"}"#));
        let message = format!("POST\n/api/desktop/proxy\n\n1700000000000\nabcd\n{body_hash}");
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(b"k").unwrap();
        mac.update(message.as_bytes());
        let expected =
            base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        assert_eq!(headers.get("X-ST-Sign"), Some(&expected));
    }

    #[test]
    fn walftech_pow_solves_small_difficulty() {
        let challenge = "7c0c88f8d9889af3e942c2d609fd15b4";
        let nonce = solve_walftech_pow(challenge, 2).expect("cheap pow");
        let digest = hex::encode(Sha256::digest(format!("{challenge}:{nonce}").as_bytes()));
        assert!(digest.starts_with("00"));
    }

    #[test]
    fn skyfix_asset_parsing() {
        let asset = crate::models::GithubAsset {
            name: "1245620_online.zip".into(),
            browser_download_url: "https://example.invalid/fix.zip".into(),
            size: 19052645,
            digest: None,
        };
        let (appid, fix) = skyfix_fix_from_asset(&asset).unwrap();
        assert_eq!(appid, "1245620");
        assert_eq!(fix.id, "skyfix:1245620_online.zip");
        assert_eq!(fix.badges, vec!["online"]);
    }
}
