//! Application logic: refreshes, searches, downloads, vault/tool actions, and confirm flows.
//! Contains no UI or graphics code.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use crate::appinfo;
use crate::downloads::{DownloadItemView, JobSpec};
use crate::fixes;
use crate::freebooter::{self};
use crate::gamestats;
use crate::installer::LuaInstaller;
use crate::lua::{self};
use crate::models::*;
use crate::playtime;
use crate::sources::{self};
use crate::steam::{self, LoaderHint};
use crate::vault::LuaVault;

use super::util::cua_extract_first_zip_entry;
use super::*;

impl Controller {
    pub fn sync_freebooter_entries(&self) {
        if !self.core.uses_freebooter() {
            return;
        }
        let Some(dir) = self.core.lua_dir() else {
            return;
        };
        let items: Vec<(i64, Option<String>)> = LuaInstaller::enumerate_installed(&dir)
            .into_iter()
            .map(|(id, _)| {
                let name = self
                    .core
                    .app_info
                    .get_cached(id)
                    .map(|i| i.name)
                    .or_else(|| self.core.app_list.get_name(id));
                (id, name)
            })
            .collect();
        // Sync in a blocking helper: this only edits config.yaml when a
        // missing entry is found, so repeated watcher events are cheap.
        freebooter::sync_entries_from_luas(&items);
    }

    pub fn refresh_home(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let Some(root) = core.valid_steam_root() else {
                return Box::new(|app: &mut Controller| {
                    app.home.recent.clear();
                    app.home.game_count = 0;
                }) as UiTask;
            };
            let _ = core.app_list.ensure_loaded().await;
            let dir = core
                .lua_dir()
                .unwrap_or_else(|| steam::st_plug_in_dir(&root));
            let installed = LuaInstaller::enumerate_installed(&dir);
            let missing: Vec<i64> = installed
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| !core.app_info.has_full_details(*id))
                .collect();
            if !missing.is_empty() {
                core.app_info.backfill_full_details(missing, None).await;
            }
            let vault = LuaVault::new(Some(dir.clone()));
            let mut items: Vec<LuaTile> = installed
                .into_iter()
                .map(|(id, path)| LuaTile {
                    app_id: id,
                    name: core
                        .app_list
                        .get_name(id)
                        .or_else(|| core.app_info.get_cached(id).map(|i| i.name))
                        .unwrap_or_else(|| format!("App {id}")),
                    modified: std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
                    badge: vault
                        .get_active_hash(id)
                        .and_then(|h| vault.get_variants(id).into_iter().find(|v| v.hash == h))
                        .map(|v| v.display_label()),
                    path,
                })
                .collect();
            items.sort_by(|a, b| b.modified.cmp(&a.modified));
            let count = items.len();
            let recent: Vec<LuaTile> = items.into_iter().take(8).collect();
            Box::new(move |app: &mut Controller| {
                app.home.recent = recent;
                app.home.game_count = count;
                let urls: Vec<String> = app
                    .home
                    .recent
                    .iter()
                    .flat_map(|tile| {
                        [
                            app.game_header_url(tile.app_id),
                            game_cover_url(tile.app_id),
                        ]
                    })
                    .collect();
                for url in urls {
                    let _ = app.request_image(Some(&url));
                }
            })
        });
    }

    pub fn refresh_manage(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let Some(root) = core.valid_steam_root() else {
                return Box::new(|app: &mut Controller| {
                    app.manage.games.clear();
                    app.manage.loading = false;
                }) as UiTask;
            };
            let _ = core.app_list.ensure_loaded().await;
            let dir = core
                .lua_dir()
                .unwrap_or_else(|| steam::st_plug_in_dir(&root));
            let vault = LuaVault::new(Some(dir.clone()));
            let mut games: Vec<LuaTile> = LuaInstaller::enumerate_installed(&dir)
                .into_iter()
                .map(|(id, path)| LuaTile {
                    app_id: id,
                    name: core
                        .app_list
                        .get_name(id)
                        .or_else(|| core.app_info.get_cached(id).map(|i| i.name))
                        .unwrap_or_else(|| format!("App {id}")),
                    modified: std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
                    badge: vault
                        .get_active_hash(id)
                        .and_then(|h| vault.get_variants(id).into_iter().find(|v| v.hash == h))
                        .map(|v| v.display_label()),
                    path,
                })
                .collect();
            games.sort_by(|a, b| b.modified.cmp(&a.modified));
            let root = core.valid_steam_root();
            let mut metas: HashMap<i64, GameMeta> = HashMap::new();
            for g in &games {
                let parsed = lua::parse_file(&g.path, g.app_id);
                let mut meta = GameMeta {
                    preset: vault
                        .get_active_variant(g.app_id)
                        .map(|v| v.display_label())
                        .unwrap_or_else(|| "Default".into()),
                    playtime_minutes: root
                        .as_ref()
                        .and_then(|r| playtime::get_minutes(r, g.app_id)),
                    ..Default::default()
                };
                if let Some(c) = parsed.as_ref() {
                    meta.depot_count = c.depot_count();
                    meta.dlc_count = c.dlc_count();
                    meta.active_pins = c.active_pins.len();
                    meta.commented_pins = c.commented_pins.len();
                    meta.disabled_count = c.disabled_entries.len();
                    let mut lua_size: i64 = 0;
                    let mut entry_ids: std::collections::HashSet<i64> =
                        std::collections::HashSet::new();
                    for e in c.entries.iter().chain(c.disabled_entries.iter()) {
                        entry_ids.insert(e.id);
                        lua_size += e.size_on_disk.unwrap_or(0);
                    }
                    meta.size_bytes = lua_size;
                    let depot_cache =
                        paths::metadata_cache_dir().join(format!("depots_{}.json", g.app_id));
                    if let Some(info) = std::fs::read_to_string(&depot_cache)
                        .ok()
                        .and_then(|text| serde_json::from_str::<AppDepotInfo>(&text).ok())
                    {
                        let mut sum = 0i64;
                        for d in &info.depots {
                            let matches_dlc = d
                                .dlc_app_id
                                .map(|x| entry_ids.contains(&x))
                                .unwrap_or(false);
                            if entry_ids.contains(&d.id) || matches_dlc {
                                sum += d.size;
                            }
                        }
                        if sum > 0 {
                            meta.size_bytes = sum;
                        }
                    }
                }
                metas.insert(g.app_id, meta);
            }
            // Keep offline depot metadata available for every installed title.
            for g in &games {
                let cache_path =
                    paths::metadata_cache_dir().join(format!("depots_{}.json", g.app_id));
                if !cache_path.exists() {
                    let depot_info = core.depot_info.clone();
                    let app_id = g.app_id;
                    tokio::spawn(async move {
                        let _ = depot_info.get(app_id).await;
                    });
                }
            }
            let builds_games = games.clone();
            let tools_games = games.clone();
            Box::new(move |app: &mut Controller| {
                app.manage.games = games;
                app.manage.metas = metas;
                app.manage.loading = false;
                app.manage.backfill_started = false;
                let urls: Vec<String> = app
                    .manage
                    .games
                    .iter()
                    .flat_map(|tile| {
                        [
                            app.game_header_url(tile.app_id),
                            game_cover_url(tile.app_id),
                        ]
                    })
                    .collect();
                for url in urls {
                    let _ = app.request_image(Some(&url));
                }
                app.ensure_manage_backfill();
                app.builds.games = builds_games;
                app.tools.games = tools_games;
                if app.page == Page::Game {
                    let id = app
                        .manage
                        .selected
                        .or_else(|| app.manage.games.first().map(|g| g.app_id));
                    if let Some(id) = id {
                        app.manage.selected = Some(id);
                        app.ensure_game_loaded(id);
                    }
                }
            })
        });
    }

    pub fn refresh_applied_fixes(&self) {
        let core = self.core.clone();
        let applied = fixes::list_applied_fixes(&core);
        self.spawn(
            async move { Box::new(move |app: &mut Controller| app.fixes.applied = applied) },
        );
    }

    pub fn refresh_fix_listings(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let res = crate::providers::fetch_fix_listings(&core).await;
            let cache_path = paths::metadata_cache_dir().join("fixes_listings.json");
            if let Some(r) = res.as_ref() {
                if let Ok(text) = serde_json::to_string(r) {
                    let _ = paths::atomic_write_text(&cache_path, &text);
                }
            }
            let cached = std::fs::read_to_string(&cache_path)
                .ok()
                .and_then(|text| serde_json::from_str::<DenuvoListingsResponse>(&text).ok());
            Box::new(move |app: &mut Controller| {
                app.fixes.loading = false;
                match res {
                    Some(r) => {
                        app.fixes.listings = Some(r);
                        app.fixes.error = None;
                    }
                    None => {
                        if app.fixes.listings.is_none() {
                            app.fixes.listings = cached;
                        }
                        if app.fixes.listings.is_none() {
                            app.fixes.error =
                                Some("Couldn't load fixes. Check your connection.".into());
                        }
                    }
                }
            })
        });
    }

    pub fn select_fix_game(&mut self, app_id: i64, name: String) {
        self.fixes.selected_app = Some(app_id);
        self.fixes.selected_name = Some(name);
        self.fixes.fixes = None;
        self.fixes.fixes_loading = true;
        let cache_path = paths::metadata_cache_dir().join(format!("fixes_{app_id}.json"));
        let cached = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|text| serde_json::from_str::<DenuvoFixesResponse>(&text).ok());
        self.fixes.fixes = cached.clone();
        let core = self.core.clone();
        self.spawn(async move {
            let res = crate::providers::fetch_fixes(&core, &app_id.to_string()).await;
            if let Some(r) = res.as_ref() {
                if let Ok(text) = serde_json::to_string(r) {
                    let _ = paths::atomic_write_text(&cache_path, &text);
                }
            }
            Box::new(move |app: &mut Controller| {
                app.fixes.fixes_loading = false;
                if app.fixes.selected_app == Some(app_id) {
                    if res.is_some() {
                        app.fixes.fixes = res;
                    } else if app.fixes.fixes.is_none() {
                        app.fixes.fixes = cached;
                    }
                }
            })
        });
    }

    pub fn refresh_mode_status(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let sf = freebooter::get_status(&core.github).await;
            Box::new(move |app: &mut Controller| {
                app.mode.sf_status = sf;
                app.mode.loader = steam::detect_loader_hint(
                    app.steam_path.as_deref().map(PathBuf::from).as_deref(),
                );
            })
        });
    }

    pub fn start_steam_freebooter_install(&mut self) {
        self.mode.busy = true;
        self.mode.error = None;
        let core = self.core.clone();
        self.spawn(async move {
            let res = freebooter::install_public(&core).await;
            Box::new(move |app: &mut Controller| {
                app.mode.busy = false;
                match res {
                    Ok(status) => {
                        app.mode.sf_status = status;
                        app.mode.loader = LoaderHint::SteamFreebooter;
                        app.core.settings.set_selected_mode(Some("SteamFreebooter".into()));
                        app.core.settings.set_fast_fetch(true);
                        app.add.fast_fetch = true;
                        app.sync_freebooter_entries();
                        app.toast(
                            "steam-freebooter",
                            "Installed. Active on the next Steam start; luas now go to ~/.config/steam-freebooter/lua.",
                            false,
                        );
                        app.rearm_file_watcher();
                        app.refresh_home();
                        app.refresh_manage();
                    }
                    Err(e) => {
                        app.mode.error = Some(e.clone());
                        app.toast("steam-freebooter", e, true);
                    }
                }
            })
        });
    }

    pub fn select_tool_game(&mut self, app_id: i64) {
        self.tools.selected = Some(app_id);
        self.tools.status = None;
        self.tools.error = None;
        self.tools.achievement_edits.clear();
        self.tools.stat_inputs.clear();
        self.tools.achievement_search.clear();
        self.tools.stat_search.clear();
        self.tools.launch_state = None;
        self.tools.launch_edit.clear();
        let Some(root) = self.core.valid_steam_root() else {
            self.tools.error = Some("Steam not found.".into());
            return;
        };
        let acct = playtime::current_account_id(&root);
        self.tools.account_id = acct;
        match playtime::get_minutes(&root, app_id) {
            Some(mins) => {
                self.tools.playtime = Some(mins);
                self.tools.edit_hours = format!("{:.2}", mins as f64 / 60.0);
            }
            None => {
                self.tools.playtime = None;
                self.tools.edit_hours = String::new();
            }
        }
        self.tools.stats_loading = true;
        self.tools.launch_loading = true;
        let core = self.core.clone();
        self.spawn(async move {
            let handle = tokio::task::spawn_blocking(move || {
                let snapshot = gamestats::load_snapshot(&core, app_id);
                let launch = appinfo::read_state(&core, app_id);
                (snapshot, launch)
            });
            let (snapshot, launch) = handle.await.unwrap_or_default();
            Box::new(move |app: &mut Controller| {
                if app.tools.selected != Some(app_id) {
                    return;
                }
                app.tools.stats_loading = false;
                app.tools.launch_loading = false;
                app.tools.stat_inputs.clear();
                for stat in &snapshot.stats {
                    let text = if stat.is_float {
                        format!("{}", stat.value)
                    } else {
                        format!("{}", stat.value.round() as i64)
                    };
                    app.tools.stat_inputs.insert(stat.stat_id, text);
                }
                app.tools.snapshot = Some(snapshot);
                match launch {
                    Some(state) => {
                        app.tools.launch_edit = state.current.clone();
                        app.tools.launch_state = Some(state);
                    }
                    None => {
                        app.tools.launch_state = None;
                        app.tools.launch_edit.clear();
                    }
                }
            })
        });
    }

    pub fn reload_tool_snapshot(&mut self, app_id: i64) {
        self.tools.stats_loading = true;
        let core = self.core.clone();
        self.spawn(async move {
            let snapshot =
                tokio::task::spawn_blocking(move || gamestats::load_snapshot(&core, app_id))
                    .await
                    .unwrap_or_default();
            Box::new(move |app: &mut Controller| {
                if app.tools.selected != Some(app_id) {
                    return;
                }
                app.tools.stats_loading = false;
                app.tools.achievement_edits.clear();
                app.tools.stat_inputs.clear();
                for stat in &snapshot.stats {
                    let text = if stat.is_float {
                        format!("{}", stat.value)
                    } else {
                        format!("{}", stat.value.round() as i64)
                    };
                    app.tools.stat_inputs.insert(stat.stat_id, text);
                }
                app.tools.snapshot = Some(snapshot);
            })
        });
    }

    pub fn reload_tool_launch(&mut self, app_id: i64) {
        self.tools.launch_loading = true;
        let core = self.core.clone();
        self.spawn(async move {
            let launch = tokio::task::spawn_blocking(move || appinfo::read_state(&core, app_id))
                .await
                .unwrap_or(None);
            Box::new(move |app: &mut Controller| {
                if app.tools.selected != Some(app_id) {
                    return;
                }
                app.tools.launch_loading = false;
                match launch {
                    Some(state) => {
                        app.tools.launch_edit = state.current.clone();
                        app.tools.launch_state = Some(state);
                    }
                    None => {
                        app.tools.launch_state = None;
                        app.tools.launch_edit.clear();
                    }
                }
            })
        });
    }

    pub fn build_stats_edit(&self) -> Result<gamestats::GameStatsEdit, String> {
        let mut edit = gamestats::GameStatsEdit::default();
        for (api, unlocked) in &self.tools.achievement_edits {
            edit.achievements.insert(api.clone(), *unlocked);
        }
        if let Some(snapshot) = &self.tools.snapshot {
            for stat in &snapshot.stats {
                let Some(text) = self.tools.stat_inputs.get(&stat.stat_id) else {
                    continue;
                };
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let value = trimmed
                    .parse::<f64>()
                    .map_err(|_| format!("Invalid value for stat {}", stat.display_name))?;
                if (value - stat.value).abs() > 1e-9 {
                    edit.stats.insert(stat.api_name.clone(), value);
                }
            }
        }
        Ok(edit)
    }

    pub fn save_stats_with_edit(&mut self, app_id: i64, edit: gamestats::GameStatsEdit) {
        let was_running = steam::is_steam_running();
        if was_running {
            steam::stop_steam();
        }
        let res = gamestats::save_to_file(&self.core, app_id, &edit);
        if was_running {
            if let Some(root) = self.core.valid_steam_root() {
                steam::start_steam(&root);
            }
        }
        match res {
            Ok(msg) => {
                self.toast("Tools", msg, false);
                self.tools.status = Some("Saved to Steam's files.".into());
                self.tools.error = None;
                self.reload_tool_snapshot(app_id);
            }
            Err(e) => {
                self.toast("Tools", format!("Couldn't save: {e}"), true);
                self.tools.error = Some(format!("Couldn't save: {e}"));
            }
        }
    }

    pub fn save_playtime_hours(&mut self) {
        let Some(app_id) = self.tools.selected else {
            return;
        };
        let parsed = self
            .tools
            .edit_hours
            .trim()
            .replace(',', ".")
            .parse::<f64>();
        let Ok(hours) = parsed else {
            self.tools.error = Some("Enter a non-negative number of hours.".into());
            return;
        };
        if hours < 0.0 || !hours.is_finite() {
            self.tools.error = Some("Enter a non-negative number of hours.".into());
            return;
        }
        let minutes = (hours * 60.0).round() as i32;
        let Some(root) = self.core.valid_steam_root() else {
            return;
        };
        let was_running = steam::is_steam_running();
        if was_running {
            steam::stop_steam();
        }
        let res = playtime::set_minutes(&root, app_id, minutes);
        if was_running {
            steam::start_steam(&root);
        }
        match res {
            Ok(()) => {
                self.tools.playtime = Some(minutes);
                self.tools.edit_hours = format!("{:.2}", minutes as f64 / 60.0);
                self.tools.status = Some("Saved to Steam's files.".into());
                self.tools.error = None;
                self.toast(
                    "Playtime",
                    format!("Playtime set to {:.2} hours.", minutes as f64 / 60.0),
                    false,
                );
            }
            Err(e) => {
                self.tools.error = Some(format!("Couldn't save: {e}"));
                self.tools.status = None;
            }
        }
    }

    pub fn select_builds_app(&mut self, app_id: i64) {
        if self.builds.selected != Some(app_id) {
            self.builds.selected_variant = None;
            self.builds.selected_depots.clear();
            self.builds.manifest_status = None;
            self.builds.editor_dirty = false;
        }
        self.builds.selected = Some(app_id);
        self.builds.error = None;
        self.builds.status = None;
        self.builds.preset_label.clear();
        self.builds.depot_info = None;
        self.builds.depot_loading = true;
        self.reload_builds_app();
        let core = self.core.clone();
        self.spawn(async move {
            let info = core.depot_info.get(app_id).await;
            Box::new(move |app: &mut Controller| {
                if app.builds.selected == Some(app_id) {
                    app.builds.depot_loading = false;
                    if app.builds.selected_depots.is_empty() {
                        if let (Some(contents), Some(info)) = (&app.builds.contents, &info) {
                            let ids: std::collections::HashSet<i64> =
                                contents.entries.iter().map(|e| e.id).collect();
                            for depot in &info.depots {
                                if ids.contains(&depot.id) {
                                    app.builds.selected_depots.insert(depot.id);
                                }
                            }
                        }
                    }
                    app.builds.depot_info = info;
                }
            })
        });
    }

    pub fn reload_builds_app(&mut self) {
        let Some(app_id) = self.builds.selected else {
            return;
        };
        let vault = self.core.vault();
        let text = vault.read_live_text(app_id);
        if !text.is_empty() {
            vault.sync_default_from_live(app_id);
        }
        let contents = lua::parse_text(&text, app_id);
        let variants = vault.get_variants(app_id);
        let active_hash = vault.get_active_hash(app_id);
        self.builds.variants = variants;
        self.builds.active_hash = active_hash.clone();
        self.builds.contents = Some(contents);
        self.builds.live_text = text.clone();
        self.builds.editor_text = text;
        self.builds.editor_dirty = false;
        if self.builds.selected_variant.is_none() {
            self.builds.selected_variant = active_hash;
        }
    }

    pub fn save_builds_editor(&mut self, as_preset: bool) {
        let Some(app_id) = self.builds.selected else {
            return;
        };
        let vault = self.core.vault();
        if as_preset {
            let label = self.builds.preset_label.trim();
            let label = if label.is_empty() { None } else { Some(label) };
            match vault.save_text(app_id, &self.builds.editor_text, label) {
                Some(_) => {
                    self.builds.status = Some("Saved as a preset.".into());
                    self.builds.preset_label.clear();
                }
                None => self.builds.error = Some("Couldn't save the preset.".into()),
            }
        } else if vault.write_live(app_id, &self.builds.editor_text) {
            vault.sync_default_from_live(app_id);
            self.builds.status = Some("Written to the live lua file.".into());
        } else {
            self.builds.error = Some("Couldn't save. The lua file may be in use.".into());
        }
        self.reload_builds_app();
        self.refresh_home();
        self.refresh_manage();
    }

    pub fn apply_variant(&mut self, app_id: i64, hash: &str) {
        let vault = self.core.vault();
        let found = vault
            .get_variants(app_id)
            .into_iter()
            .find(|v| v.hash == hash);
        if let Some(variant) = found {
            if vault.apply(app_id, &variant) {
                self.builds.selected_variant = Some(hash.to_string());
                self.builds.status = Some(format!("Now using '{}'.", variant.display_label()));
                self.reload_builds_app();
                self.refresh_home();
                self.refresh_manage();
            } else {
                self.builds.error = Some("Couldn't apply this variant.".into());
            }
        }
    }
}

impl Controller {
    pub fn navigate_add_with_appid(&mut self, app_id: i64, auto_fetch: bool) {
        self.set_page(Page::Add);
        self.add.search_text = app_id.to_string();
        self.add.results_open = false;
        self.add.details = None;
        self.add.depot_info = None;
        self.add.sources.clear();
        self.add.sources_loaded = false;
        self.add.dlc_info = None;
        self.add.error = None;
        self.add.install_status = None;
        self.add.download_after_sources = false;
        self.add.auto_fetch_after_details = auto_fetch;
        self.load_details_debounced(app_id.to_string(), 10);
    }

    pub fn load_details_debounced(&mut self, raw: impl Into<String>, delay_ms: u64) {
        let raw = raw.into();
        self.add.details_gen += 1;
        let gen = self.add.details_gen;
        self.add.details = None;
        self.add.sources.clear();
        self.add.sources_loaded = false;
        self.add.dlc_info = None;
        self.add.error = None;
        let core = self.core.clone();
        self.spawn(async move {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let details = core.api.get_details(&raw).await;
            let depot_info = match details.as_ref().map(|d| d.appid) {
                Some(id) => core.depot_info.get(id).await,
                None => None,
            };
            Box::new(move |app: &mut Controller| {
                if app.add.details_gen != gen {
                    return;
                }
                app.add.depot_info = depot_info;
                if let Some(d) = details.as_ref() {
                    let url = d
                        .header_image
                        .clone()
                        .unwrap_or_else(|| steam_header_url(&d.appid));
                    let _ = app.request_image(Some(&url));
                    let _ = app.request_image(Some(&game_cover_url(d.appid)));
                }
                let is_dlc = details.as_ref().map(|d| d.is_dlc()).unwrap_or(false);
                app.add.details = details;
                if app.add.details.is_some() {
                    let auto_fetch = app.add.auto_fetch_after_details;
                    if auto_fetch {
                        app.add.auto_fetch_after_details = false;
                        app.fetch_sources();
                    } else if !is_dlc {
                        app.fetch_sources_preview();
                    }
                }
            })
        });
    }

    pub fn on_add_search_changed(&mut self, value: &str) {
        self.add.results.clear();
        self.add.results_open = false;
        self.add.details = None;
        self.add.depot_info = None;
        self.add.sources.clear();
        self.add.sources_loaded = false;
        self.add.dlc_info = None;
        self.add.error = None;
        self.add.install_status = None;
        self.add.download_after_sources = false;
        if value.trim().is_empty() {
            return;
        }
        if let Some(app_id) = extract_app_id(value) {
            self.load_details_debounced(app_id.to_string(), 350);
        } else {
            self.start_search_debounced(value.trim().to_string());
        }
    }

    pub fn start_search_debounced(&mut self, query: String) {
        self.add.search_gen += 1;
        let gen = self.add.search_gen;
        self.add.searching = true;
        let core = self.core.clone();
        self.spawn(async move {
            tokio::time::sleep(Duration::from_millis(350)).await;
            let results = core.api.search(&query).await.unwrap_or_default();
            let filtered: Vec<_> = results
                .into_iter()
                .filter(|r| !core.hardware.is_blacklisted(r.app_id))
                .collect();
            Box::new(move |app: &mut Controller| {
                if app.add.search_gen != gen {
                    return;
                }
                app.add.searching = false;
                app.add.results_open = !filtered.is_empty();
                app.add.results = filtered;
                if let Some(first) = app.add.results.first().cloned() {
                    app.load_details_debounced(first.app_id.to_string(), 0);
                }
            })
        });
    }

    pub fn select_search_result(&mut self, result: &SteamSearchResult) {
        self.add.results_open = true;
        self.load_details_debounced(result.app_id.to_string(), 0);
    }

    pub fn select_featured(&mut self, item: &SteamFeaturedItem) {
        self.add.suppress_change = true;
        self.add.search_text.clear();
        self.add.suppress_change = false;
        self.add.results_open = false;
        self.add.results.clear();
        self.load_details_debounced(item.id.to_string(), 0);
    }

    pub fn fetch_sources(&mut self) {
        self.fetch_sources_impl(true);
    }

    pub fn fetch_sources_preview(&mut self) {
        self.fetch_sources_impl(false);
    }

    fn fetch_sources_impl(&mut self, allow_auto_download: bool) {
        let Some(details) = self.add.details.clone() else {
            return;
        };
        if details.is_dlc() {
            if self.core.auth.is_guest() {
                self.sign_in_open = true;
                self.sign_in_error = Some("Sign in with Discord to view DLC unlocks.".into());
                return;
            }
            let Some(base) = details.base_app_id.clone() else {
                self.add.error = Some("Could not resolve the base game for this DLC".into());
                return;
            };
            self.add.dlc_loading = true;
            self.add.error = None;
            let cache_path =
                paths::metadata_cache_dir().join(format!("dlc_{}.json", details.appid));
            let cached = std::fs::read_to_string(&cache_path)
                .ok()
                .and_then(|text| serde_json::from_str::<DlcInfo>(&text).ok());
            self.add.dlc_info = cached.clone();
            let core = self.core.clone();
            let appid = details.appid.to_string();
            self.spawn(async move {
                let info = core.api.get_dlc_info(&appid, &base).await.ok();
                if let Some(info) = info.as_ref() {
                    if let Ok(text) = serde_json::to_string(info) {
                        let _ = paths::atomic_write_text(&cache_path, &text);
                    }
                }
                Box::new(move |app: &mut Controller| {
                    app.add.dlc_loading = false;
                    if info.is_some() {
                        app.add.dlc_info = info;
                    } else if app.add.dlc_info.is_none() {
                        app.add.dlc_info = cached;
                    }
                })
            });
            return;
        }
        self.add.checking = true;
        self.add.error = None;
        self.add.install_status = None;
        self.add.sources.clear();
        self.add.sources_loaded = false;
        let core = self.core.clone();
        let appid = details.appid.to_string();
        let fast_fetch =
            allow_auto_download && (self.add.fast_fetch || self.add.download_after_sources);
        self.spawn(async move {
            let rows = match sources::check_sources(
                &core.api,
                &core.hubcap,
                &core.auth,
                &core.settings,
                &appid,
            )
            .await
            {
                Ok(rows) => rows,
                Err(e) => {
                    return Box::new(move |app: &mut Controller| {
                        app.add.checking = false;
                        app.add.error = Some(e.message());
                    }) as UiTask;
                }
            };
            let usage = if core.auth.is_signed_in() {
                core.api.get_standard_usage().await
            } else {
                None
            };
            let supporter = if core.auth.is_signed_in() {
                core.api
                    .get_supporter_status()
                    .await
                    .map(|s| s.is_supporter)
                    .unwrap_or(false)
            } else {
                false
            };
            let hubcap_stats = core.settings.hubcap_api_key().and_then(|key| {
                // Reuse the badge already computed by the registry; only fetch
                // stats directly when needed for the hubcap counter display.
                Some(key)
            });
            let _ = hubcap_stats;
            let source_rows: Vec<SourceRowView> =
                rows.into_iter().map(SourceRowView::from_check).collect();
            let hubcap_stats = if let Some(key) = core.settings.hubcap_api_key() {
                core.hubcap.get_stats(&key).await
            } else {
                None
            };
            Box::new(move |app: &mut Controller| {
                app.add.checking = false;
                app.add.usage = usage;
                app.add.supporter = supporter;
                app.add.hubcap_stats = hubcap_stats;
                app.add.sources = source_rows;
                let auto_download = fast_fetch || app.add.download_after_sources;
                app.add.download_after_sources = false;
                if auto_download {
                    let signed_in = app.auth.is_signed_in;
                    let chosen = app
                        .add
                        .sources
                        .iter()
                        .find(|r| r.can_download() && (!r.requires_luatools_auth() || signed_in))
                        .cloned();
                    match chosen {
                        Some(row) => {
                            let silent = app.add.silent_install;
                            app.add.silent_install = false;
                            app.start_manifest_download(&row.name, row.needs_key, silent);
                        }
                        None => {
                            app.add.error = Some("No available sources found for this game".into());
                            app.add.sources_loaded = true;
                        }
                    }
                } else {
                    app.add.sources_loaded = true;
                }
            })
        });
    }

    pub fn watch_download(&self, item_id: String) {
        let manager = self.manager.clone();
        self.spawn(async move {
            let result = loop {
                let items = manager.items();
                let still_active = items
                    .iter()
                    .find(|i| i.id == item_id)
                    .map(|i| i.status.is_active())
                    .unwrap_or(false);
                if still_active {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                break manager.get(&item_id);
            };
            Box::new(move |app: &mut Controller| {
                if let Some(item) = &result {
                    apply_download_outcome_to_add(app, item);
                }
                app.rearm_file_watcher();
                app.refresh_home();
                app.refresh_manage();
                if app.page == Page::Fixes {
                    app.refresh_applied_fixes();
                }
            })
        });
    }

    pub fn start_manifest_download(&mut self, source: &str, needs_key: bool, silent: bool) {
        let Some(details) = self.add.details.clone() else {
            return;
        };
        let source_row = self.add.sources.iter().find(|r| r.name == source).cloned();
        let needs_auth = source_row
            .as_ref()
            .map(|r| r.requires_luatools_auth())
            .unwrap_or(!needs_key);
        if needs_auth && self.core.auth.is_guest() {
            self.add.error = Some("Sign in with Discord to download.".into());
            self.sign_in_open = true;
            self.sign_in_error = Some("Sign in with Discord to download.".into());
            return;
        }
        if source.eq_ignore_ascii_case("Sadie (Morrenus)")
            && self.core.settings.hubcap_api_key().is_none()
        {
            self.add.error =
                Some("Set your Hubcap API key in Settings to unlock this source".into());
            return;
        }
        self.add.error = None;
        self.add.install_status = None;
        let job = JobSpec::Manifest {
            app_id: details.appid,
            game_name: Some(details.name.clone()),
            source: source.to_string(),
            needs_key,
            confirm_overwrite: !silent,
        };
        let id = self.manager.enqueue(job);
        self.watch_download(id);
    }

    pub fn download_dlc(&mut self) {
        let Some(details) = self.add.details.clone() else {
            return;
        };
        let Some(base) = details.base_app_id.clone() else {
            self.add.error = Some("Could not resolve the base game for this DLC".into());
            return;
        };
        if self.core.auth.is_guest() {
            self.sign_in_open = true;
            self.sign_in_error = Some("Sign in with Discord to download.".into());
            return;
        }
        self.add.error = None;
        self.add.install_status = None;
        let id = self.manager.enqueue(JobSpec::Dlc {
            app_id: details.appid,
            base_app_id: base,
            game_name: Some(details.name.clone()),
        });
        self.watch_download(id);
    }

    pub fn start_fix_job(&mut self, fix: &DenuvoFix, slot: &str) {
        let (Some(app_id), Some(name)) =
            (self.fixes.selected_app, self.fixes.selected_name.clone())
        else {
            return;
        };
        if fix.download_url.is_none() && self.core.auth.is_guest() {
            self.sign_in_open = true;
            self.sign_in_error = Some("Sign in with Discord to download fixes.".into());
            return;
        }
        let fallback = if slot == "manifest" {
            fix.manifest_filename
                .clone()
                .unwrap_or_else(|| format!("{}_{}.manifest", app_id, fix.id))
        } else {
            fix.fix_filename
                .clone()
                .unwrap_or_else(|| format!("{}_{}.zip", app_id, fix.id))
        };
        let job = if slot == "manifest" {
            JobSpec::DenuvoManifest {
                app_id,
                fix_id: fix.id.clone(),
                game_name: name,
                fallback_name: fallback,
            }
        } else if let Some(url) = fix.download_url.clone() {
            JobSpec::DenuvoFixUrl {
                app_id,
                fix_id: fix.id.clone(),
                game_name: name,
                fallback_name: fallback,
                url,
            }
        } else {
            JobSpec::DenuvoFix {
                app_id,
                fix_id: fix.id.clone(),
                game_name: name,
                fallback_name: fallback,
            }
        };
        let id = self.manager.enqueue(job);
        self.watch_download(id);
    }

    pub fn execute_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::DeleteLua(app_id, name) => {
                if self.core.valid_steam_root().is_none() {
                    return;
                }
                let Some(dir) = self.core.lua_dir() else {
                    return;
                };
                let path = dir.join(format!("{app_id}.lua"));
                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        let _ = std::fs::remove_file(path.with_extension("lua.disabled"));
                        self.core.cache.remove_loaded_app_id(app_id);
                        freebooter::remove_entry(app_id);
                        if self.manage.selected == Some(app_id) {
                            self.manage.selected = None;
                            if self.page == Page::Game {
                                self.set_page(Page::Library);
                            }
                        }
                        self.toast("Removed", format!("Removed {name} ({app_id})."), false);
                    }
                    Err(e) => self.toast(
                        "Remove failed",
                        format!("Couldn't delete the file: {e}"),
                        true,
                    ),
                }
                self.refresh_manage();
                self.refresh_home();
            }
            ConfirmAction::RevertFix {
                app_id,
                fix_id,
                game_name,
            } => {
                let core = self.core.clone();
                let res = fixes::revert_denuvo_fix(&core, app_id, &fix_id, &game_name);
                match res {
                    Ok((msg, _)) => self.toast("Fix reverted", msg, false),
                    Err(e) => self.toast("Couldn't revert fix", e, true),
                }
                self.refresh_applied_fixes();
            }
            ConfirmAction::ClearHistory => {
                self.manager.clear_history();
            }
            ConfirmAction::SaveStats { app_id, edit } => {
                self.save_stats_with_edit(app_id, edit);
            }
            ConfirmAction::RestoreAllLaunch => {
                let res = appinfo::restore_all(&self.core, true);
                if res.ok {
                    self.toast(
                        "Launch options",
                        if res.steam_was_running {
                            "Launch options applied. Steam was restarted."
                        } else {
                            "Launch options applied."
                        },
                        false,
                    );
                } else {
                    self.toast(
                        "Launch options",
                        format!(
                            "Couldn't apply the launch options. {}",
                            res.error.unwrap_or_default()
                        ),
                        true,
                    );
                }
                if let Some(app_id) = self.tools.selected {
                    self.reload_tool_launch(app_id);
                }
            }
            ConfirmAction::RestoreLaunch { app_id, original } => {
                let mut edits = HashMap::new();
                edits.insert(app_id as i32, original);
                let res = appinfo::apply(&self.core, &edits, true);
                if res.ok {
                    let mut store = appinfo::LaunchModStore::load();
                    store.remove(app_id as i32);
                    self.toast(
                        "Launch options",
                        if res.steam_was_running {
                            "Launch options restored. Steam was restarted."
                        } else {
                            "Launch options restored."
                        },
                        false,
                    );
                } else {
                    self.toast(
                        "Launch options",
                        format!(
                            "Couldn't apply the launch options. {}",
                            res.error.unwrap_or_default()
                        ),
                        true,
                    );
                }
                self.reload_tool_launch(app_id);
            }
            ConfirmAction::RemoveSteamStub { app_id, game_name } => {
                let install_dir = self
                    .core
                    .valid_steam_root()
                    .and_then(|root| steam::get_install_dir(&root, app_id));
                match install_dir {
                    None => self.toast(
                        "Remove Steam DRM",
                        "Game folder not found. Is it installed?",
                        true,
                    ),
                    Some(dir) => {
                        self.spawn(async move {
                            let res = tokio::task::spawn_blocking(move || {
                                freebooter::remove_steamstub_in_dir(&dir)
                            })
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()));
                            Box::new(move |app: &mut Controller| match res {
                                Ok(report) => {
                                    let msg = format!(
                                        "{}: {} .exe scanned, {} SteamStub payload(s) removed.",
                                        game_name, report.seen, report.unpacked
                                    );
                                    app.toast("Remove Steam DRM", msg, false);
                                }
                                Err(e) => {
                                    app.toast("Remove Steam DRM", e, true);
                                }
                            })
                        });
                    }
                }
            }
        }
    }
}

impl Controller {
    pub fn finish_onboarding(&mut self) {
        self.onboarding_open = false;
        self.core.cache.set_onboarding_complete(true);
        let apply_recommended = self.onboarding_apply_recommended;
        if !apply_recommended {
            return;
        }
        let core = self.core.clone();
        self.spawn(async move {
            let mut errors: Vec<String> = Vec::new();
            core.settings.set_fast_fetch(true);
            if steam::has_steam_freebooter() {
                core.settings.set_selected_mode(Some("SteamFreebooter".into()));
            } else {
                match freebooter::install_public(&core).await {
                    Ok(_) => {
                        core.settings.set_selected_mode(Some("SteamFreebooter".into()));
                    }
                    Err(e) => errors.push(e),
                }
            }
            let sf_status = freebooter::get_status(&core.github).await;
            Box::new(move |app: &mut Controller| {
                app.add.fast_fetch = app.core.settings.fast_fetch();
                app.sync_freebooter_entries();
                app.mode.sf_status = sf_status.clone();
                if errors.is_empty() {
                    app.toast(
                        "Onboarding",
                        "Recommended settings applied. steam-freebooter will be active on the next Steam start if it was just installed.",
                        false,
                    );
                } else {
                    app.toast("Onboarding", errors.join(" · "), true);
                }
                app.rearm_file_watcher();
                app.refresh_home();
                app.refresh_manage();
                app.refresh_mode_status();
            })
        });
    }
}

impl Controller {
    pub fn submit_code(&mut self) {
        let code = self.sign_in_code.trim().to_string();
        if code.is_empty() {
            self.sign_in_error = Some("Enter the code from /login.".into());
            return;
        }
        self.sign_in_error = None;
        let core = self.core.clone();
        self.spawn(async move {
            let res = core.auth.sign_in_with_code(&code).await;
            let snapshot = core.auth.snapshot();
            let usage = if res.is_ok() {
                core.api.get_standard_usage().await
            } else {
                None
            };
            Box::new(move |app: &mut Controller| {
                app.auth = snapshot;
                app.usage = usage;
                match res {
                    Ok(()) => {
                        app.sign_in_code.clear();
                        app.sign_in_error = None;
                        app.sign_in_open = false;
                        app.toast("Signed in", "Signed in with code.", false);
                        app.refresh_home();
                    }
                    Err(e) => {
                        app.sign_in_error = Some(e.0.clone());
                        app.toast("Sign in failed", e.0, true);
                    }
                }
            })
        });
    }

    pub fn refresh_steam_info(&self) {
        let core = self.core.clone();
        self.spawn(async move {
            let root = core.steam_root();
            let valid = root
                .as_ref()
                .map(|p| steam::is_valid_steam(p))
                .unwrap_or(false);
            let path = root.map(|p| p.to_string_lossy().to_string());
            let state = if valid {
                format!("Steam detected · {}", path.clone().unwrap_or_default())
            } else {
                "Steam not found. Set its location in Settings.".to_string()
            };
            let loader = steam::detect_loader_hint(path.as_deref().map(PathBuf::from).as_deref());
            Box::new(move |app: &mut Controller| {
                app.steam_found = valid;
                app.steam_path = path;
                app.steam_status = state;
                app.mode.loader = loader;
                app.rearm_file_watcher();
                app.home.game_count = if valid { app.home.game_count } else { 0 };
            })
        });
    }
}

impl Controller {
    pub fn fetch_selected_depot_manifests(&mut self) {
        if self.builds.selected.is_none() {
            return;
        }
        if self.core.auth.is_guest() {
            self.sign_in_open = true;
            self.sign_in_error = Some("Sign in to download depot manifests.".into());
            return;
        }
        let Some(info) = self.builds.depot_info.clone() else {
            return;
        };
        let selected: Vec<(i64, String)> = info
            .depots
            .iter()
            .filter(|d| self.builds.selected_depots.contains(&d.id))
            .filter_map(|d| d.public_manifest_id.clone().map(|gid| (d.id, gid)))
            .collect();
        if selected.is_empty() {
            self.builds.error = Some("Select at least one depot with a public manifest.".into());
            return;
        }
        self.builds.fetching_manifests = true;
        self.builds.error = None;
        self.builds.manifest_status = Some(format!("Downloading {} manifest(s)…", selected.len()));
        let core = self.core.clone();
        self.spawn(async move {
            let mut ok = 0usize;
            let mut failed = Vec::new();
            let installer = LuaInstaller::new(
                core.valid_steam_root(),
                core.lua_dir(),
                core.settings.auto_update_apps(),
                core.vault(),
                core.cache.clone(),
            );
            for (depot_id, manifest_id) in selected {
                match core
                    .api
                    .download_depot_manifest(depot_id, &manifest_id, None)
                    .await
                {
                    Ok(file) => {
                        let mut path = file.file_path.clone();
                        if crate::http_util::is_zip(&path) {
                            let tmp_dir = std::env::temp_dir().join(format!(
                                "vigilante-mf-{}-{}",
                                std::process::id(),
                                rand::random::<u64>()
                            ));
                            let _ = std::fs::create_dir_all(&tmp_dir);
                            let dest = tmp_dir.join(format!("{depot_id}_{manifest_id}.manifest"));
                            if cua_extract_first_zip_entry(&path, &dest) {
                                crate::http_util::delete_staged(&path);
                                path = dest;
                            }
                        }
                        if crate::http_util::is_steam_manifest(&path)
                            && installer.install_manifest_file(&path).error.is_none()
                        {
                            ok += 1;
                        } else {
                            failed.push(depot_id);
                        }
                        crate::http_util::delete_staged(&path);
                    }
                    Err(_) => failed.push(depot_id),
                }
            }
            Box::new(move |app: &mut Controller| {
                app.builds.fetching_manifests = false;
                app.builds.manifest_status = Some(format!(
                    "{ok} manifest(s) installed{}{}",
                    if failed.is_empty() {
                        ""
                    } else {
                        " · failed: "
                    },
                    failed
                        .iter()
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if let Some(info) = &app.builds.depot_info {
                    // Keep list visible.
                    let _ = info;
                }
                app.toast(
                    "Depot manifests",
                    format!("{ok} manifest(s) installed into Steam/depotcache."),
                    !failed.is_empty(),
                );
            })
        });
    }
}

fn apply_download_outcome_to_add(app: &mut Controller, item: &DownloadItemView) {
    if item.app_id == 0 || item.kind == "Depot" {
        if item.kind == "Depot" {
            app.builds.manifest_status = item.message.clone();
        }
        return;
    }
    match item.status {
        DownloadStatus::Completed => {
            app.add.error = None;
            app.add.install_status = item.message.clone();
            app.add.install_failed = false;
        }
        DownloadStatus::Failed => {
            app.add.error = item
                .message
                .clone()
                .or_else(|| Some("Download failed.".into()));
        }
        DownloadStatus::Cancelled => {
            app.add.install_status = item
                .message
                .clone()
                .or_else(|| Some("Install cancelled. Existing files left unchanged.".into()));
            app.add.install_failed = false;
        }
        _ => {}
    }
}
