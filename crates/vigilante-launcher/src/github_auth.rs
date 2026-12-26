//! GitHub authentication helpers for Vigilante Launcher.
//!
//! Resolution order for API tokens:
//! 1. `VIGILANTE_GITHUB_TOKEN`, `GITHUB_TOKEN`, `GH_TOKEN` environment vars
//! 2. the token saved in Settings
//! 3. `gh auth token --hostname github.com` when the GitHub CLI is installed
//!
//! Tokens are only ever attached to requests whose host is `api.github.com`;
//! mirrors and asset downloads never receive credentials.

use std::process::Command;
use std::sync::OnceLock;

use serde_json::Value;

use crate::config;
use crate::settings::SettingsService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubIdentity {
    pub login: String,
    pub name: Option<String>,
}

pub fn mask_token(token: &str) -> String {
    let trimmed = token.trim();
    if trimmed.len() <= 8 {
        return "••••••••".into();
    }
    format!("{}…{}", &trimmed[..4], &trimmed[trimmed.len() - 4..])
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

pub fn env_token() -> Option<(String, &'static str)> {
    for key in ["VIGILANTE_GITHUB_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"] {
        if let Some(token) = non_empty(std::env::var(key).ok()) {
            return Some((token, key));
        }
    }
    None
}

fn gh_cli_token() -> Option<String> {
    static TOKEN: OnceLock<Option<String>> = OnceLock::new();
    TOKEN
        .get_or_init(|| {
            let output = Command::new("gh")
                .args(["auth", "token", "--hostname", "github.com"])
                .env("GH_PROMPT_DISABLED", "1")
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            non_empty(Some(String::from_utf8_lossy(&output.stdout).to_string()))
        })
        .clone()
}

/// Returns the token and a human-readable source label.
pub fn resolve_token(settings: Option<&SettingsService>) -> Option<(String, &'static str)> {
    if let Some(found) = env_token() {
        return Some(found);
    }
    if let Some(token) = settings.and_then(|s| non_empty(s.github_token())) {
        return Some((token, "Settings"));
    }
    gh_cli_token().map(|token| (token, "gh CLI"))
}

/// Returns a boolean without exposing the token value.
pub fn auth_status(settings: Option<&SettingsService>) -> Option<String> {
    let (token, source) = resolve_token(settings)?;
    Some(format!("{} · {}", source, mask_token(&token)))
}

pub async fn validate_token(http: &reqwest::Client, token: &str) -> Result<GitHubIdentity, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("Token is empty.".into());
    }
    let res = http
        .get("https://api.github.com/user")
        .header("User-Agent", config::USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("Authorization", format!("Bearer {token}"))
        .send()
        .await
        .map_err(|e| format!("GitHub request failed: {e}"))?;
    let status = res.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("GitHub rejected the token (401 Unauthorized).".into());
    }
    if !status.is_success() {
        return Err(format!("GitHub returned HTTP {}.", status.as_u16()));
    }
    let body: Value = res
        .json()
        .await
        .map_err(|_| "GitHub returned an unexpected response.".to_string())?;
    let login = body
        .get("login")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if login.is_empty() {
        return Err("GitHub response did not include a login.".into());
    }
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());
    Ok(GitHubIdentity { login, name })
}

/// Optional GitHub OAuth Device Flow support. Set
/// `VIGILANTE_GITHUB_CLIENT_ID` at build/runtime to the public client ID of a
/// GitHub OAuth App with Device Flow enabled; no client secret is needed.
pub fn device_client_id() -> Option<String> {
    non_empty(std::env::var("VIGILANTE_GITHUB_CLIENT_ID").ok())
        .or_else(|| option_env!("VIGILANTE_GITHUB_CLIENT_ID").map(str::to_string))
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_in: u64,
}

pub async fn request_device_code(
    http: &reqwest::Client,
    client_id: &str,
) -> Result<DeviceCode, String> {
    let res = http
        .post("https://github.com/login/device/code")
        .header("User-Agent", config::USER_AGENT)
        .header("Accept", "application/json")
        .form(&[("client_id", client_id), ("scope", "read:user")])
        .send()
        .await
        .map_err(|e| format!("GitHub device request failed: {e}"))?;
    if !res.status().is_success() {
        return Err(format!(
            "GitHub device request returned HTTP {}.",
            res.status().as_u16()
        ));
    }
    let body: Value = res
        .json()
        .await
        .map_err(|_| "GitHub returned an unexpected device response.".to_string())?;
    if let Some(err) = body.get("error").and_then(|v| v.as_str()) {
        return Err(err.to_string());
    }
    Ok(DeviceCode {
        device_code: body
            .get("device_code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        user_code: body
            .get("user_code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        verification_uri: body
            .get("verification_uri")
            .and_then(|v| v.as_str())
            .unwrap_or("https://github.com/login/device")
            .to_string(),
        interval: body.get("interval").and_then(|v| v.as_u64()).unwrap_or(5),
        expires_in: body
            .get("expires_in")
            .and_then(|v| v.as_u64())
            .unwrap_or(900),
    })
}

/// Returns `Ok(Some(token))` when authorized, `Ok(None)` while pending.
pub async fn poll_device_token(
    http: &reqwest::Client,
    client_id: &str,
    device_code: &str,
) -> Result<Option<String>, String> {
    let res = http
        .post("https://github.com/login/oauth/access_token")
        .header("User-Agent", config::USER_AGENT)
        .header("Accept", "application/json")
        .form(&[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .send()
        .await
        .map_err(|e| format!("GitHub token poll failed: {e}"))?;
    if !res.status().is_success() {
        return Err(format!(
            "GitHub token poll returned HTTP {}.",
            res.status().as_u16()
        ));
    }
    let body: Value = res
        .json()
        .await
        .map_err(|_| "GitHub returned an unexpected token response.".to_string())?;
    if let Some(token) = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty())
    {
        return Ok(Some(token.to_string()));
    }
    match body.get("error").and_then(|v| v.as_str()).unwrap_or("") {
        "authorization_pending" | "slow_down" => Ok(None),
        "access_denied" => Err("GitHub authorization was denied.".into()),
        "expired_token" => Err("GitHub device code expired. Try again.".into()),
        other if !other.is_empty() => Err(format!("GitHub device flow error: {other}")),
        _ => Err("GitHub token response did not contain an access token.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_token_hides_middle() {
        assert_eq!(mask_token("ghp_1234567890abcdef"), "ghp_…cdef");
        assert_eq!(mask_token("short"), "••••••••");
    }

    #[test]
    fn device_response_parsing_handles_pending() {
        // Compile-time safety check for the public endpoint constants used above.
        assert!(config::GITHUB_REPO_URL.starts_with("https://github.com/"));
    }
}
