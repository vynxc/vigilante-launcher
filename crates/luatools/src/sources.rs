//! Manifest source registry.
//!
//! Built-in sources are LuaTools' backend sources (`/check_apis`) plus Hubcap.
//! Additional sources can be declared in `settings.json` under `ExtraSources`
//! with a URL template (for example ManifestHub / SB_manifest_DB) without any
//! code changes. The UI and CLI consume the same registry.

use std::collections::HashMap;

use crate::api::{ServiceError, SvcResult};
use crate::auth::AuthService;
use crate::http_util::ProgressFn;
use crate::models::{DownloadedFile, ExtraSourceConfig};
use crate::settings::SettingsService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceKind {
    LuaToolsApi,
    Hubcap,
    HttpTemplate {
        url_template: String,
        key: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct SourceCheckRow {
    pub id: String,
    pub display_name: String,
    pub discord_url: Option<String>,
    pub requires_key: bool,
    pub status: String,
    pub locked: bool,
    pub stats: Option<String>,
    pub kind: SourceKind,
}

impl SourceCheckRow {
    pub fn available(&self) -> bool {
        self.status == "available"
    }
    pub fn can_download(&self) -> bool {
        self.available() && !self.locked
    }
}

pub fn source_meta(name: &str) -> (Option<String>, Option<String>, bool) {
    match name {
        "Ryuu" => (None, Some("https://discord.gg/manifests".into()), false),
        "TwentyTwo Cloud" => (None, Some("https://discord.gg/RrukXPyv5b".into()), false),
        "Sushi" => (None, Some("https://discord.gg/hMdv5dQhcN".into()), false),
        "Skyflare" => (None, Some("https://discord.gg/luatools".into()), false),
        "Sadie (Morrenus)" => (
            Some("Sadie (Hubcap)".into()),
            Some("https://discord.gg/hubcapsmanifest".into()),
            true,
        ),
        _ => (None, None, false),
    }
}

pub fn source_id_for_name(name: &str) -> String {
    if name == "Sadie (Hubcap)" {
        "Sadie (Morrenus)".to_string()
    } else {
        name.to_string()
    }
}

pub fn extra_source_rows(settings: &SettingsService) -> Vec<SourceCheckRow> {
    settings
        .snapshot()
        .extra_sources
        .into_iter()
        .filter(|s| !s.url_template.trim().is_empty())
        .map(|s| extra_row(&s))
        .collect()
}

fn extra_row(s: &ExtraSourceConfig) -> SourceCheckRow {
    let id = if s.id.trim().is_empty() {
        s.name.trim().to_string()
    } else {
        s.id.trim().to_string()
    };
    let display_name = if s.name.trim().is_empty() {
        id.clone()
    } else {
        s.name.trim().to_string()
    };
    let key = s.key.clone().filter(|k| !k.trim().is_empty());
    let needs_key = s.requires_key || s.url_template.contains("{key}");
    let has_key = !needs_key || key.is_some();
    SourceCheckRow {
        id,
        display_name,
        discord_url: s.discord_url.clone(),
        requires_key: needs_key,
        status: if s.url_template.trim().is_empty() {
            "unavailable".into()
        } else if has_key {
            "available".into()
        } else {
            "unknown".into()
        },
        locked: !has_key,
        stats: None,
        kind: SourceKind::HttpTemplate {
            url_template: s.url_template.clone(),
            key,
        },
    }
}

/// Checks all configured sources for `appid` and fills usage/lock badges.
pub async fn check_sources(
    api: &crate::api::LuaToolsApiClient,
    hubcap: &crate::api::HubcapService,
    auth: &AuthService,
    settings: &SettingsService,
    appid: &str,
) -> SvcResult<Vec<SourceCheckRow>> {
    let statuses = api.check_sources(appid).await?;
    let key = settings.hubcap_api_key();
    let mut rows: Vec<SourceCheckRow> = statuses
        .into_iter()
        .map(|(name, status)| {
            let (display, discord, requires) = source_meta(&name);
            SourceCheckRow {
                id: name.clone(),
                display_name: display.unwrap_or_else(|| name.clone()),
                discord_url: discord,
                requires_key: requires,
                status,
                locked: false,
                stats: None,
                kind: SourceKind::LuaToolsApi,
            }
        })
        .collect();

    let mut hubcap_stats = None;
    let mut hubcap_status = "unknown".to_string();
    if let Some(key) = key.as_deref() {
        let exists = hubcap
            .check_status(key, appid)
            .await
            .map(|s| s.manifest_file_exists)
            .unwrap_or(false);
        hubcap_status = if exists { "available" } else { "unavailable" }.into();
        hubcap_stats = hubcap.get_stats(key).await;
    }
    rows.push(SourceCheckRow {
        id: "Sadie (Morrenus)".into(),
        display_name: "Sadie (Hubcap)".into(),
        discord_url: Some("https://discord.gg/hubcapsmanifest".into()),
        requires_key: true,
        status: hubcap_status,
        locked: key.is_none(),
        stats: hubcap_stats
            .as_ref()
            .map(|s| format!("{}/{}", s.daily_usage, s.daily_limit)),
        kind: SourceKind::Hubcap,
    });
    if let Some(stats) = &hubcap_stats {
        for row in rows.iter_mut().filter(|r| r.kind == SourceKind::Hubcap) {
            row.locked = !stats.can_make_requests;
        }
    }

    let usage = if auth.is_signed_in() {
        api.get_standard_usage().await
    } else {
        None
    };
    let supporter = if auth.is_signed_in() {
        api.get_supporter_status()
            .await
            .map(|s| s.is_supporter)
            .unwrap_or(false)
    } else {
        false
    };
    if let Some(u) = usage {
        for row in rows
            .iter_mut()
            .filter(|r| r.kind == SourceKind::LuaToolsApi)
        {
            row.stats = Some(if supporter {
                format!("{} / Unlimited", u.used)
            } else {
                format!("{}/{}", u.used, u.limit)
            });
        }
    }

    let existing_ids: Vec<String> = rows.iter().map(|r| r.id.to_ascii_lowercase()).collect();
    for extra in extra_source_rows(settings) {
        if !existing_ids.contains(&extra.id.to_ascii_lowercase()) {
            rows.push(extra);
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.requires_key));
    Ok(rows)
}

pub async fn download_source(
    api: &crate::api::LuaToolsApiClient,
    hubcap: &crate::api::HubcapService,
    settings: &SettingsService,
    source: &SourceCheckRow,
    appid: &str,
    game_name: Option<&str>,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    match &source.kind {
        SourceKind::LuaToolsApi => {
            api.download_manifest(appid, &source.id, game_name, progress)
                .await
        }
        SourceKind::Hubcap => {
            let key = settings
                .hubcap_api_key()
                .filter(|k| !k.trim().is_empty())
                .ok_or_else(|| ServiceError::Api {
                    message: "Set your Hubcap API key in Settings to unlock this source".into(),
                    status: None,
                })?;
            hubcap.download_manifest(appid, &key, progress).await
        }
        SourceKind::HttpTemplate { url_template, key } => {
            let mut url = url_template
                .replace("{appid}", appid)
                .replace("%7Bappid%7D", appid);
            if let Some(key) = key.as_deref() {
                url = url.replace("{key}", &urlencode(key));
            } else if url.contains("{key}") {
                return Err(ServiceError::Api {
                    message: format!("Source {} needs an API key.", source.display_name),
                    status: None,
                });
            }
            api.download_custom_url(&url, &format!("{appid}.zip"), progress)
                .await
        }
    }
}

fn urlencode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// Compatibility view for callers that need simple lookup helpers.
pub fn statuses_map(rows: &[SourceCheckRow]) -> HashMap<String, String> {
    rows.iter()
        .map(|r| (r.id.clone(), r.status.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_source_template_rows() {
        let dir = std::env::temp_dir().join(format!("luatools-src-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = SettingsService::from_path(dir.join("settings.json"));
        let s = ExtraSourceConfig {
            id: "manifesthub".into(),
            name: "ManifestHub".into(),
            url_template: "https://example.invalid/manifest?apikey={key}&appid={appid}".into(),
            requires_key: true,
            key: None,
            discord_url: None,
        };
        let row = extra_row(&s);
        assert_eq!(row.status, "unknown");
        assert!(row.locked);
        assert!(row.requires_key);
        let mut s2 = s;
        s2.key = Some("abc".into());
        let row = extra_row(&s2);
        assert_eq!(row.status, "available");
        assert!(row.can_download());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = settings;
    }
}

/// Resolves a source by its id/display name using the registry built-ins and
/// `ExtraSources`, without needing a prechecked `SourceCheckRow`.
pub async fn download_by_name(
    api: &crate::api::LuaToolsApiClient,
    hubcap: &crate::api::HubcapService,
    settings: &SettingsService,
    source_name: &str,
    needs_key: bool,
    appid: &str,
    game_name: Option<&str>,
    progress: Option<ProgressFn>,
) -> SvcResult<DownloadedFile> {
    if let Some(extra) = settings.snapshot().extra_sources.into_iter().find(|e| {
        e.id.eq_ignore_ascii_case(source_name) || e.name.eq_ignore_ascii_case(source_name)
    }) {
        let row = extra_row(&extra);
        return download_source(api, hubcap, settings, &row, appid, game_name, progress).await;
    }
    if needs_key
        || source_name.eq_ignore_ascii_case("Sadie (Morrenus)")
        || source_name.eq_ignore_ascii_case("Sadie (Hubcap)")
    {
        let key = settings
            .hubcap_api_key()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| ServiceError::Api {
                message: "Set your Hubcap API key in Settings to unlock this source".into(),
                status: None,
            })?;
        return hubcap.download_manifest(appid, &key, progress).await;
    }
    api.download_manifest(appid, source_name, game_name, progress)
        .await
}
