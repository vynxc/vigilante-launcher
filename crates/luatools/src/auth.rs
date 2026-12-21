//! Supabase authentication, ported 1:1 from `LuaToolsGui.Services.AuthService`.
//!
//! * Discord OAuth through Supabase PKCE (`provider=discord`)
//! * Loopback callback on `http://localhost:53789/callback`
//! * One-time bot code redemption (`/api/auth/code/redeem` + `magiclink` verify)
//! * Refresh-token rotation and local session persistence
//!
//! On Linux the Windows DPAPI-protected `auth.dat` is replaced with a
//! user-private `auth.json` (0600) in the XDG config directory.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use base64::Engine;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rand::RngCore;
use reqwest::StatusCode;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::config;
use crate::models::{StoredAuth, SupabaseSession};
use crate::paths;

#[derive(Debug, Clone)]
pub struct AuthError(pub String);

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AuthError {}

#[derive(Debug, Clone, Default)]
pub struct AuthSnapshot {
    pub is_signed_in: bool,
    pub is_bot_provisioned: bool,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Default)]
struct AuthState {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_at: Option<DateTime<Utc>>,
    display_name: Option<String>,
    email: Option<String>,
    avatar_url: Option<String>,
}

struct Inner {
    http: reqwest::Client,
    auth_file: PathBuf,
    state: RwLock<AuthState>,
    refresh_lock: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct AuthService {
    inner: Arc<Inner>,
}

impl AuthService {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build HTTP client");
        Self::with_client(http, paths::config_dir().join("auth.json"))
    }

    pub fn with_settings(settings: &crate::settings::SettingsService, auth_file: PathBuf) -> Self {
        let http = crate::net::build_client(Some(settings), Duration::from_secs(30));
        Self::with_client(http, auth_file)
    }

    pub fn with_client(http: reqwest::Client, auth_file: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                http,
                auth_file,
                state: RwLock::new(AuthState::default()),
                refresh_lock: tokio::sync::Mutex::new(()),
            }),
        }
    }

    pub fn snapshot(&self) -> AuthSnapshot {
        let s = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
        let is_signed_in = s.refresh_token.is_some();
        let is_bot_provisioned = is_signed_in
            && s.email
                .as_deref()
                .map(|e| e.to_ascii_lowercase().ends_with("@bot.lua.tools"))
                .unwrap_or(false);
        AuthSnapshot {
            is_signed_in,
            is_bot_provisioned,
            display_name: s.display_name.clone(),
            email: s.email.clone(),
            avatar_url: s.avatar_url.clone(),
        }
    }

    pub fn is_signed_in(&self) -> bool {
        self.snapshot().is_signed_in
    }
    pub fn is_guest(&self) -> bool {
        !self.is_signed_in()
    }
    pub fn is_bot_provisioned(&self) -> bool {
        self.snapshot().is_bot_provisioned
    }

    /// Loads the stored session and refreshes it if it is about to expire.
    /// Returns true when signed in.
    pub async fn initialize(&self) -> bool {
        let Some(stored) = load_stored(&self.inner.auth_file) else {
            return false;
        };
        if stored.refresh_token.is_empty() {
            return false;
        }
        let expires_at = DateTime::parse_from_rfc3339(&stored.expires_at)
            .map(|d| d.with_timezone(&Utc))
            .ok();
        {
            let mut s = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
            s.access_token = Some(stored.access_token.clone()).filter(|t| !t.is_empty());
            s.refresh_token = Some(stored.refresh_token.clone());
            s.expires_at = expires_at;
            s.display_name = stored.display_name.clone();
            s.email = stored.email.clone();
            s.avatar_url = stored.avatar_url.clone();
        }
        if let Some(exp) = expires_at {
            if exp > Utc::now() + ChronoDuration::minutes(2) {
                return true;
            }
        }
        match self.refresh().await {
            Ok(()) => true,
            Err(_) => {
                self.clear_session();
                false
            }
        }
    }

    pub fn sign_out(&self) {
        self.clear_session();
    }

    fn clear_session(&self) {
        {
            let mut s = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
            *s = AuthState::default();
        }
        let _ = std::fs::remove_file(&self.inner.auth_file);
    }

    /// Full Discord OAuth PKCE sign-in. Opens the system browser and waits up
    /// to 5 minutes for the loopback callback.
    pub async fn sign_in(&self) -> Result<(), AuthError> {
        let verifier = create_code_verifier();
        let challenge = base64_url(&Sha256::digest(verifier.as_bytes()));
        let authorize_url = format!(
            "{}/auth/v1/authorize?provider=discord&redirect_to={}&code_challenge={}&code_challenge_method=s256",
            config::SUPABASE_URL,
            urlencoding(config::OAUTH_CALLBACK_URL),
            challenge
        );
        let listener = TcpListener::bind(("127.0.0.1", config::OAUTH_CALLBACK_PORT))
            .await
            .map_err(|e| {
                AuthError(format!(
                    "Could not listen on localhost:{} for the sign-in callback: {}",
                    config::OAUTH_CALLBACK_PORT,
                    e
                ))
            })?;
        let _ = open::that_detached(&authorize_url);
        let code = wait_for_callback(listener).await?;
        let session = self.exchange_code(&code, &verifier).await?;
        self.apply_session(session);
        Ok(())
    }

    /// Sign in using a one-time code from the Discord `/login` command.
    pub async fn sign_in_with_code(&self, code: &str) -> Result<(), AuthError> {
        let normalized = code.trim().to_uppercase();
        let redeem_url = format!("{}/api/auth/code/redeem", config::API_BASE_URL);
        let res = self
            .inner
            .http
            .post(redeem_url)
            .json(&json!({ "code": normalized }))
            .send()
            .await
            .map_err(|e| AuthError(format!("Server error. Try again. ({e})")))?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            let msg = match status {
                StatusCode::GONE => "Code expired. Run /login again.",
                StatusCode::NOT_FOUND | StatusCode::BAD_REQUEST => "Invalid or unknown code.",
                _ => "Server error. Try again.",
            };
            return Err(AuthError(msg.to_string()));
        }
        let redeem: crate::models::CodeRedeemResponse = serde_json::from_str(&text)
            .map_err(|_| AuthError("Server error. Try again.".into()))?;
        if redeem.token.is_empty() {
            return Err(AuthError("Server error. Try again.".into()));
        }
        let session = self.verify_magic_token(&redeem.token).await?;
        self.apply_session(session);
        Ok(())
    }

    async fn verify_magic_token(&self, token_hash: &str) -> Result<SupabaseSession, AuthError> {
        let url = format!("{}/auth/v1/verify", config::SUPABASE_URL);
        let res = self
            .inner
            .http
            .post(url)
            .header("apikey", config::SUPABASE_ANON_KEY)
            .json(&json!({ "type": "magiclink", "token_hash": token_hash }))
            .send()
            .await
            .map_err(|_| AuthError("Server error. Try again.".into()))?;
        if !res.status().is_success() {
            return Err(AuthError("Server error. Try again.".into()));
        }
        res.json::<SupabaseSession>()
            .await
            .map_err(|_| AuthError("Server error. Try again.".into()))
    }

    async fn exchange_code(
        &self,
        code: &str,
        verifier: &str,
    ) -> Result<SupabaseSession, AuthError> {
        let url = format!("{}/auth/v1/token?grant_type=pkce", config::SUPABASE_URL);
        let res = self
            .inner
            .http
            .post(url)
            .header("apikey", config::SUPABASE_ANON_KEY)
            .json(&json!({ "auth_code": code, "code_verifier": verifier }))
            .send()
            .await
            .map_err(|e| AuthError(format!("Token exchange failed: {e}")))?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AuthError(format!(
                "Token exchange failed ({}): {}",
                status.as_u16(),
                text
            )));
        }
        serde_json::from_str::<SupabaseSession>(&text)
            .map_err(|_| AuthError("Token exchange returned an empty session.".into()))
    }

    pub async fn get_valid_access_token(&self) -> Result<String, AuthError> {
        let (refresh_token, expires_at) = {
            let s = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            (s.refresh_token.clone(), s.expires_at)
        };
        if refresh_token.is_none() {
            return Err(AuthError("Not signed in.".into()));
        }
        if expires_at
            .map(|e| e <= Utc::now() + ChronoDuration::minutes(2))
            .unwrap_or(true)
        {
            let _guard = self.inner.refresh_lock.lock().await;
            let still_expired = {
                let s = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
                s.expires_at
                    .map(|e| e <= Utc::now() + ChronoDuration::minutes(2))
                    .unwrap_or(true)
            };
            if still_expired {
                self.refresh().await?;
            }
        }
        let s = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
        s.access_token
            .clone()
            .filter(|t| !t.is_empty())
            .ok_or_else(|| AuthError("Not signed in.".into()))
    }

    async fn refresh(&self) -> Result<(), AuthError> {
        let refresh_token = {
            let s = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            s.refresh_token.clone()
        }
        .ok_or_else(|| AuthError("Not signed in.".into()))?;
        let url = format!(
            "{}/auth/v1/token?grant_type=refresh_token",
            config::SUPABASE_URL
        );
        let res = self
            .inner
            .http
            .post(url)
            .header("apikey", config::SUPABASE_ANON_KEY)
            .json(&json!({ "refresh_token": refresh_token }))
            .send()
            .await
            .map_err(|e| AuthError(format!("Token refresh failed: {e}")))?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AuthError(format!(
                "Token refresh failed ({}).",
                status.as_u16()
            )));
        }
        let session = serde_json::from_str::<SupabaseSession>(&text)
            .map_err(|_| AuthError("Token refresh returned an empty session.".into()))?;
        self.apply_session(session);
        Ok(())
    }

    fn apply_session(&self, session: SupabaseSession) {
        let expires_at = Utc::now() + ChronoDuration::seconds(session.expires_in);
        let mut s = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
        s.access_token = Some(session.access_token.clone());
        s.refresh_token = Some(session.refresh_token.clone());
        s.expires_at = Some(expires_at);
        if let Some(user) = &session.user {
            let meta = user.user_metadata.as_ref();
            let display = meta
                .and_then(|m| {
                    m.custom_claims
                        .as_ref()
                        .and_then(|c| c.global_name.clone())
                        .or_else(|| m.full_name.clone())
                        .or_else(|| m.name.clone())
                })
                .or_else(|| user.email.clone());
            s.display_name = display;
            s.email = user.email.clone();
            s.avatar_url = meta.and_then(|m| m.avatar_url.clone());
        }
        let stored = StoredAuth {
            refresh_token: s.refresh_token.clone().unwrap_or_default(),
            access_token: s.access_token.clone().unwrap_or_default(),
            expires_at: expires_at.to_rfc3339(),
            display_name: s.display_name.clone(),
            email: s.email.clone(),
            avatar_url: s.avatar_url.clone(),
        };
        if let Ok(bytes) = serde_json::to_vec(&stored) {
            let _ = paths::atomic_write_private(&self.inner.auth_file, &bytes);
        }
    }
}

impl Default for AuthService {
    fn default() -> Self {
        Self::new()
    }
}

fn load_stored(path: &Path) -> Option<StoredAuth> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<StoredAuth>(&text).ok()
}

pub fn create_code_verifier() -> String {
    let mut bytes = [0u8; 48];
    rand::thread_rng().fill_bytes(&mut bytes);
    base64_url(&bytes)
}

pub fn base64_url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn urlencoding(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

async fn wait_for_callback(listener: TcpListener) -> Result<String, AuthError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(AuthError("Sign-in timed out.".into()));
        }
        let (mut stream, _) = tokio::time::timeout(remaining, listener.accept())
            .await
            .map_err(|_| AuthError("Sign-in timed out.".into()))?
            .map_err(|e| AuthError(e.to_string()))?;
        let mut buf = vec![0u8; 16 * 1024];
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf))
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");
        let mut parts = first_line.split_whitespace();
        let _method = parts.next().unwrap_or("");
        let target = parts.next().unwrap_or("/");
        let (path, query) = match target.split_once('?') {
            Some((p, q)) => (p, q),
            None => (target, ""),
        };
        let mut code: Option<String> = None;
        let mut error: Option<String> = None;
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "error_description" => error = Some(v.into_owned()),
                "error" => {
                    if error.is_none() {
                        error = Some(v.into_owned());
                    }
                }
                _ => {}
            }
        }
        if path != "/callback" || (code.is_none() && error.is_none()) {
            let body = "Not found";
            let _ = stream
                .write_all(
                    format!(
                        "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .as_bytes(),
                )
                .await;
            let _ = stream.shutdown().await;
            continue;
        }
        let ok = code.is_some();
        let body = result_page(ok, error.as_deref());
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if let Some(c) = code {
            return Ok(c);
        }
        return Err(AuthError(
            error.unwrap_or_else(|| "Sign-in was denied.".into()),
        ));
    }
}

pub fn result_page(ok: bool, error: Option<&str>) -> String {
    let color = if ok { "#a78bfa" } else { "#f87171" };
    let title = if ok { "Signed in!" } else { "Sign-in failed" };
    let message = if ok {
        "You can close this tab and return to Vigilante Launcher.".to_string()
    } else {
        html_escape(error.unwrap_or("Please try again from the app."))
    };
    format!(
        "<!doctype html>\r\n<html><head><meta charset=\"utf-8\"><title>Vigilante Launcher</title>\r\n<style>\r\n  body {{ background:#0b0b12; color:#e5e7eb; font-family:'Segoe UI',sans-serif;\r\n         display:flex; align-items:center; justify-content:center; height:100vh; margin:0; }}\r\n  .card {{ text-align:center; padding:2.5rem 3rem; background:#14141c;\r\n          border:1px solid rgba(255,255,255,.08); border-radius:14px; }}\r\n  h1 {{ font-size:1.3rem; margin:0 0 .5rem; color:{color}; }}\r\n  p {{ color:#9ca3af; font-size:.95rem; margin:0; }}\r\n</style></head>\r\n<body><div class=\"card\">\r\n  <h1>{title}</h1>\r\n  <p>{message}</p>\r\n</div></body></html>"
    )
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_verifier_and_challenge_are_url_safe() {
        let v = create_code_verifier();
        assert_eq!(v.len(), 64);
        assert!(v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        let c = base64_url(&Sha256::digest(v.as_bytes()));
        assert_eq!(c.len(), 43);
        assert!(!c.contains('='));
    }

    #[test]
    fn result_page_escapes_error() {
        let page = result_page(false, Some("<bad>"));
        assert!(page.contains("&lt;bad&gt;"));
        assert!(page.contains("Sign-in failed"));
    }
}
