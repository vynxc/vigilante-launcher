use std::path::PathBuf;

use crate::api::{DonateKeysService, GithubProxy, HubcapService, LuaToolsApiClient};
use crate::auth::AuthService;
use crate::cache::CacheService;
use crate::freebooter;
use crate::settings::SettingsService;
use crate::steam;
use crate::steamdata::{
    HardwareAppIdService, SteamAppInfoCache, SteamAppListCache, SteamDepotInfo,
};
use crate::vault::LuaVault;

#[derive(Clone)]
pub struct AppCore {
    pub settings: SettingsService,
    pub cache: CacheService,
    pub auth: AuthService,
    pub app_info: SteamAppInfoCache,
    pub app_list: SteamAppListCache,
    pub hardware: HardwareAppIdService,
    pub depot_info: SteamDepotInfo,
    pub github: GithubProxy,
    pub hubcap: HubcapService,
    pub api: LuaToolsApiClient,
    pub donate: DonateKeysService,
}

impl AppCore {
    pub fn new() -> Self {
        let settings = SettingsService::load();
        let cache = CacheService::load();
        let auth =
            AuthService::with_settings(&settings, crate::paths::config_dir().join("auth.json"));
        let app_info = SteamAppInfoCache::with_client(
            crate::net::build_client(Some(&settings), std::time::Duration::from_secs(15)),
            cache.clone(),
        );
        let app_list = SteamAppListCache::with_client(crate::net::build_client(
            Some(&settings),
            std::time::Duration::from_secs(60),
        ));
        let hardware = HardwareAppIdService::with_client(
            crate::net::build_client(Some(&settings), std::time::Duration::from_secs(30)),
            cache.clone(),
        );
        let depot_info = SteamDepotInfo::with_client(crate::net::build_client(
            Some(&settings),
            std::time::Duration::from_secs(15),
        ));
        let github = GithubProxy::with_settings(
            crate::net::build_client(Some(&settings), std::time::Duration::from_secs(300)),
            settings.clone(),
        );
        let hubcap = HubcapService::with_client(crate::net::build_client(
            Some(&settings),
            std::time::Duration::from_secs(300),
        ));
        let api = LuaToolsApiClient::with_client(
            crate::net::build_client(Some(&settings), std::time::Duration::from_secs(300)),
            auth.clone(),
            app_info.clone(),
        );
        let donate = DonateKeysService::with_client(
            crate::net::build_client(Some(&settings), std::time::Duration::from_secs(15)),
            settings.clone(),
            cache.clone(),
        );
        Self {
            settings,
            cache,
            auth,
            app_info,
            app_list,
            hardware,
            depot_info,
            github,
            hubcap,
            api,
            donate,
        }
    }

    pub fn steam_root(&self) -> Option<PathBuf> {
        steam::effective_steam_path(&self.settings)
    }

    pub fn valid_steam_root(&self) -> Option<PathBuf> {
        self.steam_root().filter(|p| steam::is_valid_steam(p))
    }

    pub fn uses_freebooter(&self) -> bool {
        freebooter::uses_freebooter(&self.settings, self.steam_root().as_deref())
    }

    /// Active Lua folder: steam-freebooter's `config/lua` when selected,
    /// otherwise `<Steam>/config/stplug-in`.
    pub fn lua_dir(&self) -> Option<PathBuf> {
        let root = self.steam_root()?;
        if self.uses_freebooter() {
            Some(freebooter::lua_dir())
        } else {
            Some(steam::st_plug_in_dir(&root))
        }
    }

    pub fn st_plug_in_dir(&self) -> Option<PathBuf> {
        self.lua_dir()
    }

    pub fn vault(&self) -> LuaVault {
        LuaVault::new(self.lua_dir())
    }

    pub fn launcher(&self) -> Option<PathBuf> {
        freebooter::launcher_path()
    }
}

impl Default for AppCore {
    fn default() -> Self {
        Self::new()
    }
}
