//! Constants recovered from LuaTools 1.3.4 (`LuaToolsGui.AppConfig`).
//!
//! The authentication endpoints, anon key and API paths are intentionally
//! identical to the Windows build so existing accounts and the LuaTools
//! backend work unchanged.

pub const SUPABASE_URL: &str = "https://db.lua.tools";
pub const SUPABASE_ANON_KEY: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJpYXQiOjE3NzYwMzkzNzYsImV4cCI6MTg5MzQ1NjAwMCwicm9sZSI6ImFub24iLCJpc3MiOiJzdXBhYmFzZSJ9.f_-K38u3odjltP-g_67FVmG32Vg-_-k-lNBvIaVUVBM";
pub const API_BASE_URL: &str = "https://lua.tools";
pub const LUA_CLOUD_URL: &str = "https://lua.tools/cloud";
pub const HUBCAP_BASE_URL: &str = "https://hubcapmanifest.com";
pub const OAUTH_CALLBACK_PORT: u16 = 53789;
pub const OAUTH_CALLBACK_URL: &str = "http://localhost:53789/callback";
pub const DAILY_DOWNLOAD_LIMIT: u32 = 25;
pub const STEAM_STORE_SEARCH_URL: &str = "https://store.steampowered.com/api/storesearch/";
pub const STEAM_FEATURED_URL: &str = "https://store.steampowered.com/api/featuredcategories";
pub const HARDWARE_APPID_LIST_URL: &str =
    "https://raw.githubusercontent.com/jsnli/steamappidlist/master/data/hardware_appid.json";
pub const MANIFEST_BACKEND_URL: &str = "http://167.235.229.108";
pub const MANIFEST_BACKEND_USER_AGENT: &str = "secretgoonpoon";
pub const DONATE_KEYS_USER_AGENT: &str = "VigilanteLauncher";
pub const UMAMI_HOST: &str = "https://analytics.lua.tools";
pub const UMAMI_WEBSITE_ID: &str = "820d782c-a434-424f-9f90-dee83dc6032e";
pub const UMAMI_HOSTNAME: &str = "desktop.lua.tools";
pub const GITHUB_OWNER: &str = "vynxc";
pub const GITHUB_REPO: &str = "vigilante-launcher";
pub const GITHUB_REPO_URL: &str = "https://github.com/vynxc/vigilante-launcher";
pub const GITHUB_RELEASES_REPOS: [&str; 1] = [GITHUB_REPO_URL];
pub const GITHUB_TOKEN_URL: &str = "https://github.com/settings/personal-access-tokens/new";
pub const GITHUB_CLASSIC_TOKEN_URL: &str = "https://github.com/settings/tokens/new";
pub const GITHUB_DEVICE_URL: &str = "https://github.com/login/device";
pub const GITHUB_API_MIRRORS: [&str; 0] = [];
pub const GITHUB_DOWNLOAD_MIRRORS: [&str; 0] = [];
pub const USER_AGENT: &str = concat!("VigilanteLauncher/", env!("CARGO_PKG_VERSION"));
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
