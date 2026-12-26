//! UI-agnostic controller for Vigilante Launcher.
//!
//! The controller owns all application state, background jobs, filesystem watchers and
//! feature logic. The desktop UI only renders this state and invokes controller methods;
//! it never performs I/O or mutates backend data directly.

pub mod actions;
mod actions_ext;
pub mod state;
pub mod util;

pub use state::*;
pub use util::*;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::AppCore;
use crate::downloads::{DownloadManager, JobSpec};
use crate::freebooter;
use crate::installer::{InstallResult, LuaInstaller};
use crate::lua;
use crate::models::*;
use crate::paths;
use crate::steam::{self};
use crate::vault::LuaVault;

use crate::auth::AuthSnapshot;

pub type UiTask = Box<dyn FnOnce(&mut Controller) + Send>;

pub struct Controller {
    pub core: AppCore,
    pub manager: DownloadManager,
    pub rt: tokio::runtime::Runtime,
    pub tx: Sender<UiTask>,
    pub rx: Receiver<UiTask>,
    pub page: Page,
    pub game_tab: GameTab,
    pub toast: Option<Toast>,
    pub image_bytes: HashMap<String, Option<Arc<Vec<u8>>>>,
    pub pending_images: HashSet<String>,
    pub auth: AuthSnapshot,
    pub usage: Option<StandardUsage>,
    pub supporter: bool,
    pub steam_found: bool,
    pub steam_path: Option<String>,
    pub steam_status: String,
    pub mode: ModeState,
    pub home: HomeState,
    pub add: AddState,
    pub manage: ManageState,
    pub builds: BuildsState,
    pub tools: ToolsState,
    pub fixes: FixesState,
    pub settings: SettingsState,
    pub sign_in_open: bool,
    pub sign_in_waiting: bool,
    pub sign_in_code: String,
    pub sign_in_error: Option<String>,
    pub confirm: Option<ConfirmDialog>,
    pub startup_url: Option<String>,
    pub watcher_active: bool,
    pub watched_lua_dir: Option<PathBuf>,
    pub watcher: Option<notify::RecommendedWatcher>,
    pub lua_fingerprint: u64,
    pub onboarding_open: bool,
    pub onboarding_apply_recommended: bool,
    pub saw_steam_running: bool,
    pub steam_down_since: Option<Instant>,
}

impl Controller {
    pub fn new(startup_url: Option<String>) -> Self {
        let core = AppCore::new();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let manager = DownloadManager::new(core.clone());
        manager.bind_runtime(rt.handle().clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let steam_root = core.steam_root();
        let loader = steam::detect_loader_hint(steam_root.as_deref());
        let initial_lua_fp = core.lua_dir().map(|d| lua_dir_fingerprint(&d)).unwrap_or(0);
        let snapshot = core.settings.snapshot();
        let github_status = crate::github_auth::auth_status(Some(&core.settings));
        let snapshot_completed = core.cache.onboarding_complete();
        let mut controller = Self {
            core: core.clone(),
            manager,
            rt,
            tx,
            rx,
            page: Page::Library,
            game_tab: GameTab::Overview,
            toast: None,
            image_bytes: HashMap::new(),
            pending_images: HashSet::new(),
            auth: AuthSnapshot::default(),
            usage: None,
            supporter: false,
            steam_found: false,
            steam_path: steam_root.as_ref().map(|p| p.to_string_lossy().to_string()),
            steam_status: "Checking Steam…".into(),
            mode: ModeState {
                loader,
                ..Default::default()
            },
            home: HomeState::default(),
            add: AddState::new(snapshot.fast_fetch.unwrap_or(false)),
            manage: ManageState::default(),
            builds: BuildsState::default(),
            tools: ToolsState::default(),
            fixes: FixesState::default(),
            settings: SettingsState {
                steam_override_input: snapshot.steam_path_override.clone().unwrap_or_default(),
                hubcap_key_input: snapshot.hubcap_api_key.clone().unwrap_or_default(),
                github_token_input: snapshot.github_token.clone().unwrap_or_default(),
                ryuu_key_input: String::new(),
                ryuu_status: snapshot
                    .ryuu_api_key
                    .as_ref()
                    .filter(|v| !v.trim().is_empty())
                    .map(|_| "API key saved".into()),
                ryuu_error: None,
                depotbox_key_input: String::new(),
                depotbox_status: snapshot
                    .depotbox_api_key
                    .as_ref()
                    .filter(|v| !v.trim().is_empty())
                    .map(|_| "API key saved".into()),
                depotbox_error: None,
                steamtools_token_input: String::new(),
                steamtools_status: snapshot
                    .steamtools_token
                    .as_ref()
                    .filter(|v| !v.trim().is_empty())
                    .map(|_| "Session saved".into()),
                steamtools_error: None,
                github_status,
                github_error: None,
                hubcap_status: None,
                hubcap_error: None,
                update_status: None,
                about_latest: None,
                extra_id: String::new(),
                extra_name: String::new(),
                extra_url: String::new(),
                extra_key: String::new(),
                extra_requires_key: false,
                extra_discord: String::new(),
                extra_error: None,
            },
            sign_in_open: false,
            sign_in_waiting: false,
            sign_in_code: String::new(),
            sign_in_error: None,
            confirm: None,
            startup_url,
            watcher_active: false,
            watched_lua_dir: None,
            watcher: None,
            lua_fingerprint: initial_lua_fp,
            onboarding_open: !snapshot_completed,
            onboarding_apply_recommended: true,
            saw_steam_running: steam::is_steam_running(),
            steam_down_since: None,
        };
        controller.handle_startup_url();
        if controller.page == Page::Library {
            controller.set_page(Page::Library);
        }
        controller.startup_tasks();
        controller.rearm_file_watcher();
        controller
    }

    pub fn spawn<F, O>(&self, fut: F)
    where
        F: std::future::Future<Output = O> + Send + 'static,
        O: FnOnce(&mut Controller) + Send + 'static,
    {
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let task = fut.await;
            let boxed: UiTask = Box::new(task);
            let _ = tx.send(boxed);
        });
    }

    /// Applies completed background tasks and expires the current toast.
    /// Returns true when the UI should repaint.
    pub fn poll(&mut self) -> bool {
        // Safety: do not keep running background/library work after Steam exits
        // or crashes. This is especially important on immutable SteamOS installs.
        let running = steam::is_steam_running();
        if running {
            self.saw_steam_running = true;
            self.steam_down_since = None;
        } else if self.saw_steam_running {
            let since = *self.steam_down_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_secs(5) {
                eprintln!(
                    "vigilante-launcher: Steam is no longer running; exiting to avoid background mutations"
                );
                std::process::exit(0);
            }
        }
        let mut changed = false;
        while let Ok(task) = self.rx.try_recv() {
            task(self);
            changed = true;
        }
        if let Some(t) = &self.toast {
            if Instant::now() >= t.until {
                self.toast = None;
                changed = true;
            }
        }
        changed
    }

    pub fn toast(&mut self, title: &str, body: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            title: title.to_string(),
            body: body.into(),
            error,
            until: Instant::now() + Duration::from_secs(if error { 6 } else { 4 }),
        });
    }

    pub fn update_auth_summary(&mut self) {
        self.auth = self.core.auth.snapshot();
    }

    pub fn rearm_file_watcher(&mut self) {
        let lua_dir = self.core.lua_dir();
        if self.watcher_active && self.watched_lua_dir == lua_dir {
            return;
        }
        let tx = self.tx.clone();
        let (event_tx, event_rx) = std::sync::mpsc::channel::<()>();
        let mut watcher =
            match notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if res.is_ok() {
                    let _ = event_tx.send(());
                }
            }) {
                Ok(w) => w,
                Err(_) => return,
            };
        use notify::Watcher;
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(d) = &lua_dir {
            dirs.push(d.clone());
        }
        dirs.push(paths::vault_dir());
        for dir in &dirs {
            if dir.is_dir() {
                let _ = watcher.watch(dir, notify::RecursiveMode::Recursive);
            } else if let Some(parent) = dir.parent() {
                if parent.is_dir() {
                    let _ = watcher.watch(parent, notify::RecursiveMode::NonRecursive);
                }
            }
        }
        let fb_config = freebooter::config_dir();
        if fb_config.is_dir() {
            let _ = watcher.watch(&fb_config, notify::RecursiveMode::NonRecursive);
        }
        self.watcher = Some(watcher);
        std::thread::spawn(move || {
            while event_rx.recv().is_ok() {
                std::thread::sleep(Duration::from_millis(220));
                while event_rx.try_recv().is_ok() {}
                let tx2 = tx.clone();
                let task: UiTask = Box::new(move |app: &mut Controller| {
                    let fp = app
                        .core
                        .lua_dir()
                        .map(|d| lua_dir_fingerprint(&d))
                        .unwrap_or(0);
                    if fp != app.lua_fingerprint {
                        app.lua_fingerprint = fp;
                    }
                    app.refresh_home();
                    app.sync_freebooter_entries();
                    match app.page {
                        Page::Library => app.refresh_manage(),
                        Page::Game => {
                            app.refresh_manage();
                            if !app.builds.editor_dirty {
                                app.reload_builds_app();
                            }
                            if app.game_tab == GameTab::Fixes {
                                app.refresh_applied_fixes();
                            }
                        }
                        Page::Sources => app.refresh_mode_status(),
                        Page::Fixes => app.refresh_applied_fixes(),
                        _ => {}
                    }
                    app.rearm_file_watcher();
                });
                if tx2.send(task).is_err() {
                    break;
                }
            }
        });
        self.watcher_active = true;
        self.watched_lua_dir = lua_dir.filter(|d| d.is_dir());
    }

    /// Loads an image from the on-disk media cache, or fetches and persists it.
    pub fn request_image(&mut self, url: Option<&str>) -> Option<Arc<Vec<u8>>> {
        let url = url?.trim();
        if url.is_empty() {
            return None;
        }
        if let Some(existing) = self.image_bytes.get(url) {
            return existing.clone();
        }
        let cache_path = paths::cached_media_path(url);
        if let Ok(bytes) = std::fs::read(&cache_path) {
            if !bytes.is_empty() {
                let arc = Arc::new(bytes);
                self.image_bytes.insert(url.to_string(), Some(arc.clone()));
                return Some(arc);
            }
        }
        if self.pending_images.insert(url.to_string()) {
            let url_owned = url.to_string();
            let cache_path = cache_path.clone();
            self.spawn(async move {
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(20))
                    .build()
                    .ok();
                let mut bytes = None;
                if let Some(client) = client {
                    if let Ok(res) = client.get(&url_owned).send().await {
                        if res.status().is_success() {
                            if let Ok(body) = res.bytes().await {
                                if !body.is_empty() {
                                    let _ = paths::atomic_write_bytes(&cache_path, &body);
                                    bytes = Some(Arc::new(body.to_vec()));
                                }
                            }
                        }
                    }
                }
                let url_key = url_owned.clone();
                Box::new(move |app: &mut Controller| {
                    app.pending_images.remove(&url_key);
                    app.image_bytes.insert(url_key, bytes);
                }) as UiTask
            });
        }
        None
    }

    pub fn handle_dropped_paths(&mut self, dropped: Vec<PathBuf>) {
        if dropped.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = dropped
            .into_iter()
            .filter(|p| lua::is_installable(p))
            .collect();
        if paths.is_empty() {
            self.toast(
                "Nothing to install",
                "Drop .lua, .manifest, or .zip files.",
                true,
            );
            return;
        }
        let Some(root) = self.core.valid_steam_root() else {
            self.toast(
                "Steam not found",
                "Set the Steam folder in Settings first.",
                true,
            );
            return;
        };
        let installer = LuaInstaller::new(
            Some(root),
            self.core.lua_dir(),
            self.core.settings.auto_update_apps(),
            self.core.vault(),
            self.core.cache.clone(),
        );
        let mut installed = 0usize;
        let mut manifests = 0usize;
        let mut failed = 0usize;
        let mut first_err: Option<String> = None;
        for path in paths {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            let app_id_hint = match ext.as_str() {
                "lua" => lua::app_id_from_name(&path),
                "zip" => lua::app_id_for_zip(&path),
                _ => None,
            };
            let r: Option<InstallResult> = match ext.as_str() {
                "manifest" => Some(installer.install_manifest_file(&path)),
                "lua" => app_id_hint.map(|id| installer.install_lua_file(&path, id, false, None)),
                "zip" => app_id_hint.map(|id| installer.install_zip(&path, id, false, None)),
                _ => None,
            };
            if let (Some(r), Some(id)) = (&r, app_id_hint) {
                if r.lua_installed && self.core.uses_freebooter() {
                    let name = self
                        .core
                        .app_info
                        .get_cached(id)
                        .map(|i| i.name)
                        .or_else(|| self.core.app_list.get_name(id));
                    freebooter::add_entry(id, name.as_deref());
                }
            }
            match r {
                Some(r) => {
                    if r.lua_installed {
                        installed += 1;
                    }
                    if r.manifest_count > 0 {
                        manifests += 1;
                    }
                    if let Some(e) = r.error {
                        first_err = Some(e);
                    }
                    failed += r.failed.len();
                }
                None => {
                    first_err = Some(format!("{}: unrecognised file name", path.display()));
                }
            }
        }
        let mut msg = Vec::new();
        if installed > 0 {
            msg.push(format!("{installed} lua(s)"));
        }
        if manifests > 0 {
            msg.push(format!("{manifests} manifest(s)"));
        }
        let body = if !msg.is_empty() {
            format!("Installed {} to Steam.", msg.join(" + "))
        } else {
            first_err.unwrap_or_else(|| "Nothing installed.".into())
        };
        self.toast(
            "Install",
            body,
            failed > 0 || (installed == 0 && manifests == 0),
        );
        self.refresh_home();
        self.refresh_manage();
    }

    pub fn handle_startup_url(&mut self) {
        let Some(url) = self.startup_url.take() else {
            return;
        };
        if let Some(rest) = url.strip_prefix("vigilante-launcher://") {
            let parts: Vec<&str> = rest.split('/').collect();
            let action = parts.first().copied().unwrap_or("");
            let mut target = parts.get(1).copied().unwrap_or("");
            if action == "install" && target.eq_ignore_ascii_case("silent") {
                target = parts.get(2).copied().unwrap_or("");
            }
            if let Ok(id) = target.parse::<i64>() {
                match action {
                    "game" => self.navigate_add_with_appid(id, false),
                    "install" => {
                        let silent = url.to_ascii_lowercase().contains("/install/silent/");
                        self.add.fast_fetch = true;
                        self.add.silent_install = silent;
                        self.navigate_add_with_appid(id, true);
                    }
                    "manage" => {
                        self.open_game(id, GameTab::Overview);
                    }
                    "fix" => {
                        self.set_page(Page::Fixes);
                        self.select_fix_game(id, format!("App {id}"));
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn set_page(&mut self, page: Page) {
        self.page = page;
        self.rearm_file_watcher();
        match page {
            Page::Library => {
                self.manage.loading = self.manage.games.is_empty();
                self.manage.page_size = self.core.settings.manage_page_size();
                self.refresh_manage();
            }
            Page::Game => {
                self.refresh_manage();
                if let Some(app_id) = self.manage.selected {
                    self.ensure_game_loaded(app_id);
                }
            }
            Page::Add => {
                self.add.fast_fetch = self.core.settings.fast_fetch();
                if !self.add.featured_loaded {
                    let cache_path = paths::metadata_cache_dir().join("featured.json");
                    if let Some((top, new)) = std::fs::read_to_string(&cache_path)
                        .ok()
                        .and_then(|text| {
                            serde_json::from_str::<(Vec<SteamFeaturedItem>, Vec<SteamFeaturedItem>)>(
                                &text,
                            )
                            .ok()
                        })
                    {
                        self.add.featured_top = top;
                        self.add.featured_new = new;
                        self.add.featured_loaded = true;
                    }
                    let core = self.core.clone();
                    let cache_path = cache_path.clone();
                    self.spawn(async move {
                        let (top, new) = core.api.get_featured().await.unwrap_or_default();
                        let _ = core.hardware.ensure_fresh().await;
                        let top: Vec<_> = top
                            .into_iter()
                            .filter(|i| !core.hardware.is_blacklisted(i.id))
                            .collect();
                        let new: Vec<_> = new
                            .into_iter()
                            .filter(|i| !core.hardware.is_blacklisted(i.id))
                            .collect();
                        if !top.is_empty() || !new.is_empty() {
                            if let Ok(text) = serde_json::to_string(&(&top, &new)) {
                                let _ = paths::atomic_write_text(&cache_path, &text);
                            }
                        }
                        Box::new(move |app: &mut Controller| {
                            if !top.is_empty() || !new.is_empty() {
                                app.add.featured_top = top;
                                app.add.featured_new = new;
                            }
                            app.add.featured_loaded = true;
                            let urls: Vec<String> = app
                                .add
                                .featured_top
                                .iter()
                                .chain(app.add.featured_new.iter())
                                .filter_map(|item| item.large_capsule_image.clone())
                                .collect();
                            for url in urls {
                                let _ = app.request_image(Some(&url));
                            }
                            if app.add.details.is_none() && app.add.search_text.trim().is_empty() {
                                if let Some(first) = app.add.featured_top.first().cloned() {
                                    app.select_featured(&first);
                                }
                            }
                        })
                    });
                }
                if self.add.details.is_none()
                    && self.add.featured_loaded
                    && self.add.search_text.trim().is_empty()
                {
                    if let Some(first) = self.add.featured_top.first().cloned() {
                        self.select_featured(&first);
                    }
                }
            }
            Page::Sources => {
                self.mode.loader = steam::detect_loader_hint(
                    self.steam_path.as_deref().map(PathBuf::from).as_deref(),
                );
                self.refresh_mode_status();
            }
            Page::Fixes => {
                self.refresh_applied_fixes();
                if self.fixes.listings.is_none() && !self.fixes.loading {
                    self.fixes.loading = true;
                    self.refresh_fix_listings();
                }
            }
            Page::Downloads | Page::Settings => {}
        }
    }

    pub fn startup_tasks(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let ok = core.auth.initialize().await;
            let snapshot = core.auth.snapshot();
            let usage = if ok {
                core.api.get_standard_usage().await
            } else {
                None
            };
            let supporter = if ok {
                core.api
                    .get_supporter_status()
                    .await
                    .map(|s| s.is_supporter)
                    .unwrap_or(false)
            } else {
                false
            };
            Box::new(move |app: &mut Controller| {
                app.auth = snapshot;
                app.usage = usage;
                app.supporter = supporter;
            })
        });

        // Steam status + app list -> home + plugin + mode + background jobs.
        let core = self.core.clone();
        self.spawn(async move {
            let root = core.steam_root();
            let valid = root
                .as_ref()
                .map(|p| steam::is_valid_steam(p))
                .unwrap_or(false);
            if valid {
                let _ = core.app_list.ensure_loaded().await;
            }
            let recent = if let Some(root) = root.as_ref().filter(|_| valid) {
                let dir = core
                    .lua_dir()
                    .unwrap_or_else(|| steam::st_plug_in_dir(root));
                let vault = LuaVault::new(Some(dir.clone()));
                let mut items: Vec<LuaTile> = LuaInstaller::enumerate_installed(&dir)
                    .into_iter()
                    .map(|(id, path)| {
                        let name = core
                            .app_list
                            .get_name(id)
                            .or_else(|| core.app_info.get_cached(id).map(|i| i.name))
                            .unwrap_or_else(|| format!("App {id}"));
                        let badge = vault
                            .get_active_hash(id)
                            .and_then(|h| vault.get_variants(id).into_iter().find(|v| v.hash == h))
                            .map(|v| v.display_label());
                        LuaTile {
                            app_id: id,
                            name,
                            modified: std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
                            path,
                            badge,
                        }
                    })
                    .collect();
                items.sort_by_key(|a| std::cmp::Reverse(a.modified));
                if core.uses_freebooter() {
                    let pairs: Vec<(i64, Option<String>)> = items
                        .iter()
                        .map(|t| (t.app_id, Some(t.name.clone())))
                        .collect();
                    freebooter::sync_entries_from_luas(&pairs);
                }
                items
            } else {
                Vec::new()
            };
            let count = recent.len();
            let root_str = root.as_ref().map(|p| p.to_string_lossy().to_string());
            let state = if valid {
                format!("Steam detected · {}", root_str.clone().unwrap_or_default())
            } else {
                "Steam not found. Set its location in Settings.".to_string()
            };
            let loader =
                steam::detect_loader_hint(root_str.as_deref().map(PathBuf::from).as_deref());
            Box::new(move |app: &mut Controller| {
                app.steam_found = valid;
                app.steam_path = root_str;
                app.steam_status = state;
                app.home.recent = recent.into_iter().take(8).collect();
                app.home.game_count = count;
                app.mode.loader = loader;
            })
        });

        // Background maintenance: analytics, hardware blacklist, donate keys,
        // staging sweep. These mirror the Windows startup side effects.
        let core = self.core.clone();
        self.rt.spawn(async move {
            drop(tokio::task::spawn_blocking(paths::sweep_staging));
            let donate = core.donate.clone();
            let hardware = core.hardware.clone();
            freebooter::sync_hubcap_key(core.settings.hubcap_api_key().as_deref());
            tokio::join!(
                donate.send_pending_if_enabled(),
                hardware.ensure_fresh(),
                crate::api::track_app_launch()
            );
        });

        // Automatic SteamStub removal watcher. The injector also scans
        // installs/launches, but watching from Vigilante Launcher guarantees a game
        // downloaded while Steam is already running gets its DRM stripped
        // without restarting Steam or reopening Vigilante Launcher.
        let core = self.core.clone();
        self.rt.spawn(async move {
            let mut seen: HashMap<i64, steam::AppInstallFingerprint> = HashMap::new();
            loop {
                if core.uses_freebooter() {
                    if let Some(root) = core.valid_steam_root() {
                        let mut managed = Vec::new();
                        if let Ok(entries) = std::fs::read_dir(freebooter::lua_dir()) {
                            for entry in entries.flatten() {
                                let path = entry.path();
                                if !path
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lua"))
                                {
                                    continue;
                                }
                                if let Some(id) = path
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .and_then(|s| s.parse::<i64>().ok())
                                {
                                    managed.push(id);
                                }
                            }
                        }
                        let managed_set: HashSet<i64> = managed.iter().copied().collect();
                        for app_id in managed {
                            let Some(state) = steam::app_install_state(&root, app_id) else {
                                seen.remove(&app_id);
                                continue;
                            };
                            if !state.fully_installed {
                                seen.remove(&app_id);
                                continue;
                            }
                            if seen.get(&app_id) == Some(&state) {
                                continue;
                            }
                            if let Some(dir) = steam::get_install_dir(&root, app_id) {
                                let _ = tokio::task::spawn_blocking(move || {
                                    freebooter::remove_steamstub_in_dir(&dir)
                                })
                                .await;
                                seen.insert(app_id, state);
                            }
                        }
                        seen.retain(|id, _| managed_set.contains(id));
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
    }
}
