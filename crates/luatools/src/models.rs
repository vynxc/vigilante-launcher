use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Auth (Supabase GoTrue)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoredAuth {
    #[serde(rename = "RefreshToken", default)]
    pub refresh_token: String,
    #[serde(rename = "AccessToken", default)]
    pub access_token: String,
    #[serde(rename = "ExpiresAt", default)]
    pub expires_at: String,
    #[serde(rename = "DisplayName", default)]
    pub display_name: Option<String>,
    #[serde(rename = "Email", default)]
    pub email: Option<String>,
    #[serde(rename = "AvatarUrl", default)]
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupabaseSession {
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_in: i64,
    #[serde(default)]
    pub user: Option<SupabaseUser>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupabaseUser {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub user_metadata: Option<UserMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserMetadata {
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub custom_claims: Option<CustomClaims>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomClaims {
    #[serde(default)]
    pub global_name: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodeRedeemResponse {
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub token: String,
}

// ---------------------------------------------------------------------------
// LuaTools API
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetails {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub appid: i64,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub base_app_id: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub header_image: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
}

impl GameDetails {
    pub fn is_dlc(&self) -> bool {
        self.kind.eq_ignore_ascii_case("dlc")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlcInfo {
    #[serde(default)]
    pub appid: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub depot_count: i32,
    #[serde(default)]
    pub have_count: i32,
    #[serde(default)]
    pub missing_count: i32,
    #[serde(default)]
    pub depots: Vec<DlcDepot>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlcDepot {
    #[serde(default)]
    pub depot_id: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub oslist: Option<String>,
    #[serde(default)]
    pub included: bool,
}

impl DlcDepot {
    pub fn meta(&self) -> String {
        let mut parts = vec![self.language.clone().unwrap_or_else(|| "default".into())];
        if let Some(os) = &self.oslist {
            if !os.is_empty() {
                parts.push(os.clone());
            }
        }
        parts.join(" · ")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SupporterStatus {
    #[serde(rename = "isSupporter", default)]
    pub is_supporter: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StandardUsage {
    pub used: i64,
    pub limit: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HubcapStats {
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub daily_usage: i32,
    #[serde(default)]
    pub daily_limit: i32,
    #[serde(default)]
    pub can_make_requests: bool,
    #[serde(default)]
    pub api_key_expires_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HubcapManifestStatus {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub manifest_file_exists: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApiError {
    #[serde(default)]
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// GitHub releases
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubRelease {
    #[serde(default)]
    pub tag_name: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubAsset {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub size: i64,
}

// ---------------------------------------------------------------------------
// Denuvo fixes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DenuvoListingsResponse {
    #[serde(default)]
    pub games: Vec<DenuvoGameListing>,
    #[serde(default)]
    pub tags: Vec<DenuvoTag>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DenuvoGameListing {
    #[serde(default)]
    pub appid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub header_image: Option<String>,
    #[serde(default)]
    pub fix_count: i32,
    #[serde(default)]
    pub tags: Vec<DenuvoTag>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DenuvoTag {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DenuvoFixesResponse {
    #[serde(default)]
    pub appid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub header_image: Option<String>,
    #[serde(default)]
    pub fixes: Vec<DenuvoFix>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DenuvoFix {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<DenuvoTag>,
    #[serde(default)]
    pub has_manifest: bool,
    #[serde(default)]
    pub has_fix: bool,
    #[serde(default)]
    pub manifest_filename: Option<String>,
    #[serde(default)]
    pub fix_filename: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    /// Built-in provider that supplied this fix (LuaTools, Ryuu, SkyFix, …).
    #[serde(default)]
    pub source: Option<String>,
    /// Direct archive URL for provider fixes that don't use the LuaTools API.
    #[serde(default)]
    pub download_url: Option<String>,
    /// Human-readable archive size when the provider supplies it.
    #[serde(default)]
    pub size: Option<String>,
    /// Provider badges (Online, Bypass, Tested, …).
    #[serde(default)]
    pub badges: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DenuvoDownloadResponse {
    #[serde(default)]
    pub url: String,
}

// ---------------------------------------------------------------------------
// Steam store
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamSearchResult {
    #[serde(default)]
    pub app_id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamFeaturedItem {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub large_capsule_image: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamFeaturedResponse {
    #[serde(default)]
    pub top_sellers: Option<SteamFeaturedCategory>,
    #[serde(default)]
    pub new_releases: Option<SteamFeaturedCategory>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamFeaturedCategory {
    #[serde(default)]
    pub items: Vec<SteamFeaturedItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamStoreSearchResponse {
    #[serde(default)]
    pub items: Vec<SteamStoreItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamStoreItem {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tiny_image: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SteamAppInfo {
    pub name: String,
    pub header_image: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AppOverview {
    pub short_description: Option<String>,
    pub detailed_description: Option<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    pub genres: Vec<String>,
    pub categories: Vec<String>,
    pub website: Option<String>,
    pub supported_languages: Option<String>,
    pub price: Option<String>,
    pub discount_percent: Option<i32>,
    pub recommendations: Option<i64>,
    pub screenshots: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AppFilterData {
    pub kind: Option<String>,
    pub genres: Vec<String>,
    pub categories: Vec<String>,
    pub windows: bool,
    pub mac: bool,
    pub linux: bool,
    pub release_year: Option<i32>,
    pub release_date: Option<chrono::NaiveDate>,
    pub release_date_text: Option<String>,
    pub is_free: bool,
    pub metacritic: Option<i32>,
    pub reviews: Option<i64>,
    pub is_adult: bool,
}

// ---------------------------------------------------------------------------
// Steam depot metadata (steamcmd.net)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppDepotInfo {
    pub app_id: i64,
    pub depots: Vec<ContentDepot>,
    pub dlc_ids: Vec<i64>,
    pub launch_exes: Vec<String>,
    pub public_build_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContentDepot {
    pub id: i64,
    pub size: i64,
    pub dlc_app_id: Option<i64>,
    pub is_shared: bool,
    pub os: Option<String>,
    pub language: Option<String>,
    pub public_manifest_id: Option<String>,
    pub from_app_id: Option<i64>,
}

impl ContentDepot {
    pub fn is_dlc(&self) -> bool {
        self.dlc_app_id.is_some()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DepotSelection {
    pub depot_id: i64,
    pub manifest_id: Option<String>,
    pub manifest_path: Option<String>,
    pub size: i64,
    pub from_app_id: Option<i64>,
}

// ---------------------------------------------------------------------------
// Lua vault
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LuaVariant {
    #[serde(rename = "Hash")]
    pub hash: String,
    #[serde(rename = "Kind")]
    pub kind: String,
    #[serde(rename = "BuildId")]
    pub build_id: Option<String>,
    #[serde(rename = "Label")]
    pub label: Option<String>,
    #[serde(rename = "CapturedAt")]
    pub captured_at: String,
    #[serde(rename = "Source")]
    pub source: Option<String>,
    #[serde(rename = "ManifestIds", default)]
    pub manifest_ids: std::collections::BTreeMap<String, String>,
    #[serde(rename = "DepotCount", default)]
    pub depot_count: i32,
    #[serde(rename = "DlcCount", default)]
    pub dlc_count: i32,
}

impl LuaVariant {
    pub fn is_pinned(&self) -> bool {
        !self.manifest_ids.is_empty()
    }

    pub fn display_label(&self) -> String {
        if let Some(label) = self
            .label
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return label.to_string();
        }
        if let Some(build) = &self.build_id {
            return format!("Build {build}");
        }
        if self.kind != "default" {
            let date = self.captured_at.get(0..10).unwrap_or(&self.captured_at);
            return format!("Saved · {date}");
        }
        "Default".to_string()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VaultIndex {
    #[serde(rename = "AppId", default)]
    pub app_id: i64,
    #[serde(rename = "Variants", default)]
    pub variants: Vec<LuaVariant>,
    #[serde(rename = "EditBaseHash", default)]
    pub edit_base_hash: Option<String>,
}

// ---------------------------------------------------------------------------
// Download queue / history
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    AwaitingConfirmation,
    Installing,
    Paused,
    Verifying,
    Completed,
    Failed,
    Cancelled,
}

impl DownloadStatus {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued
                | Self::Downloading
                | Self::AwaitingConfirmation
                | Self::Installing
                | Self::Paused
                | Self::Verifying
        )
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Downloading => "Downloading",
            Self::AwaitingConfirmation => "AwaitingConfirmation",
            Self::Installing => "Installing",
            Self::Paused => "Paused",
            Self::Verifying => "Verifying",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadHistoryRecord {
    #[serde(rename = "Id", default)]
    pub id: String,
    #[serde(rename = "Kind", default)]
    pub kind: String,
    #[serde(rename = "AppId", default)]
    pub app_id: i64,
    #[serde(rename = "Title", default)]
    pub title: String,
    #[serde(rename = "SubTitle", default)]
    pub subtitle: String,
    #[serde(rename = "Bytes", default)]
    pub bytes: i64,
    #[serde(rename = "Status", default)]
    pub status: String,
    #[serde(rename = "Message", default)]
    pub message: Option<String>,
    #[serde(rename = "CompletedAtMs", default)]
    pub completed_at_ms: i64,
    #[serde(rename = "RevealPath", default)]
    pub reveal_path: Option<String>,
}

// ---------------------------------------------------------------------------
// Settings / cache (file format is compatible with the Windows build)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(rename = "SteamPathOverride", default)]
    pub steam_path_override: Option<String>,
    #[serde(rename = "SelectedMode", default)]
    pub selected_mode: Option<String>,
    #[serde(rename = "AutoUpdateApps", default)]
    pub auto_update_apps: Option<bool>,
    #[serde(rename = "DonateKeys", default)]
    pub donate_keys: Option<bool>,
    #[serde(rename = "ManagePageSize", default)]
    pub manage_page_size: Option<i32>,
    #[serde(rename = "FixesPageSize", default)]
    pub fixes_page_size: Option<i32>,
    #[serde(rename = "BuildsPageSize", default)]
    pub builds_page_size: Option<i32>,
    #[serde(rename = "Language", default)]
    pub language: Option<String>,
    #[serde(rename = "HubcapApiKey", default)]
    pub hubcap_api_key: Option<String>,
    #[serde(rename = "RyuuApiKey", default)]
    pub ryuu_api_key: Option<String>,
    #[serde(rename = "DepotBoxApiKey", default)]
    pub depotbox_api_key: Option<String>,
    #[serde(rename = "SteamToolsToken", default)]
    pub steamtools_token: Option<String>,
    #[serde(rename = "GitHubToken", default)]
    pub github_token: Option<String>,
    #[serde(rename = "StartWithWindows", default)]
    pub start_with_windows: Option<bool>,
    #[serde(rename = "MinimizeToTray", default)]
    pub minimize_to_tray: Option<bool>,
    #[serde(rename = "FastFetch", default)]
    pub fast_fetch: Option<bool>,
    #[serde(rename = "WindowTint", default)]
    pub window_tint: Option<bool>,
    #[serde(rename = "DnsMode", default)]
    pub dns_mode: Option<String>,
    /// Optional user-defined manifest source URL templates. Each entry can
    /// use `{appid}` and `{key}` placeholders and may return a `.lua` or
    /// `.zip` payload (e.g. an additional manifest provider).
    #[serde(rename = "ExtraSources", default)]
    pub extra_sources: Vec<ExtraSourceConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExtraSourceConfig {
    #[serde(rename = "Id", default)]
    pub id: String,
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "UrlTemplate", default)]
    pub url_template: String,
    #[serde(rename = "RequiresKey", default)]
    pub requires_key: bool,
    #[serde(rename = "Key", default)]
    pub key: Option<String>,
    #[serde(rename = "DiscordUrl", default)]
    pub discord_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheData {
    #[serde(rename = "OpenSteamToolsInstalledVersion", default)]
    pub open_steam_tools_installed_version: Option<String>,
    #[serde(rename = "OpenSteamToolsInstalledZipDigest", default)]
    pub open_steam_tools_installed_zip_digest: Option<String>,
    #[serde(rename = "SteamApiRequestTimes", default)]
    pub steam_api_request_times: Vec<i64>,
    #[serde(rename = "DonatedAppIds", default)]
    pub donated_app_ids: Vec<String>,
    #[serde(rename = "HardwareAppIds", default)]
    pub hardware_app_ids: Vec<i64>,
    #[serde(rename = "HardwareAppIdsFetchedAtMs", default)]
    pub hardware_app_ids_fetched_at_ms: i64,
    #[serde(rename = "LoadedAppIds", default)]
    pub loaded_app_ids: Vec<i64>,
    #[serde(rename = "OnboardingComplete", default)]
    pub onboarding_complete: bool,
    #[serde(rename = "OstMigrationPending", default)]
    pub ost_migration_pending: bool,
    #[serde(rename = "DownloadHistory", default)]
    pub download_history: Vec<DownloadHistoryRecord>,
    #[serde(rename = "DepotDownloaderVersion", default)]
    pub depot_downloader_version: Option<String>,
    #[serde(rename = "DepotDownloaderCheckedAtMs", default)]
    pub depot_downloader_checked_at_ms: i64,
    #[serde(rename = "SteamlessVersion", default)]
    pub steamless_version: Option<String>,
    #[serde(rename = "SteamlessCheckedAtMs", default)]
    pub steamless_checked_at_ms: i64,
    #[serde(rename = "SteamAutoCrackVersion", default)]
    pub steam_auto_crack_version: Option<String>,
    #[serde(rename = "SteamAutoCrackCheckedAtMs", default)]
    pub steam_auto_crack_checked_at_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppliedFixIndex {
    #[serde(rename = "Entries", default)]
    pub entries: Vec<AppliedFixIndexEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppliedFixIndexEntry {
    #[serde(rename = "AppId", default)]
    pub app_id: i64,
    #[serde(rename = "FixId", default)]
    pub fix_id: String,
    #[serde(rename = "GameName", default)]
    pub game_name: String,
    #[serde(rename = "InstallDir", default)]
    pub install_dir: String,
    #[serde(rename = "AppliedAt", default)]
    pub applied_at: String,
    #[serde(rename = "FileCount", default)]
    pub file_count: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DenuvoFixRecord {
    #[serde(rename = "AppId", default)]
    pub app_id: i64,
    #[serde(rename = "FixId", default)]
    pub fix_id: String,
    #[serde(rename = "AppliedAt", default)]
    pub applied_at: String,
    #[serde(rename = "Files", default)]
    pub files: Vec<DenuvoFixRecordEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DenuvoFixRecordEntry {
    #[serde(rename = "RelativePath", default)]
    pub relative_path: String,
    #[serde(rename = "Action", default)]
    pub action: String,
    #[serde(rename = "BackupPath", default)]
    pub backup_path: Option<String>,
    #[serde(rename = "HashBefore", default)]
    pub hash_before: Option<String>,
    #[serde(rename = "HashAfter", default)]
    pub hash_after: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DownloadedFile {
    pub file_path: std::path::PathBuf,
    pub file_name: String,
}
