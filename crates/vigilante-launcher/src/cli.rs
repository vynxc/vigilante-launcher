use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;

use crate::config;
use crate::core::AppCore;
use crate::downloads::{DownloadManager, JobSpec};
use crate::freebooter;
use crate::installer::LuaInstaller;
use crate::lua;
use crate::models::DownloadStatus;
use crate::sources;
use crate::steam;
use crate::vault::LuaVault;

fn appid_from_input(input: &str) -> Option<i64> {
    let trimmed = input.trim();
    if let Ok(id) = trimmed.parse::<i64>() {
        return Some(id);
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)/app/(\d+)").unwrap());
    re.captures(trimmed).and_then(|c| c[1].parse::<i64>().ok())
}

pub async fn run(args: Vec<String>) -> i32 {
    let core = AppCore::new();
    let _ = core.auth.initialize().await;
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("help");
    let result: Result<(), String> = match cmd {
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        "steam" => cmd_steam(&core),
        "freebooter" => cmd_freebooter(&core, &args[2..]).await,
        "auth" => cmd_auth(&core, &args[2..]).await,
        "sources" => cmd_sources(&core, &args[2..]).await,
        "search" => cmd_search(&core, &args[2..]).await,
        "details" => cmd_details(&core, &args[2..]).await,
        "add" => cmd_add(&core, &args[2..]).await,
        "list" => cmd_list(&core),
        "remove" => cmd_remove(&core, &args[2..]),
        "install" => cmd_install(&core, &args[2..]),
        "vault" => cmd_vault(&core, &args[2..]),
        "fixes" => cmd_fixes(&core, &args[2..]).await,
        "depot-download" => cmd_depot_download(&core, &args[2..]).await,
        "launch" => cmd_launch(&core, &args[2..]),
        "stats" => cmd_stats(&core, &args[2..]),
        "stats-set" => cmd_stats_set(&core, &args[2..]),
        "ach-set" => cmd_ach_set(&core, &args[2..]),
        "github" => cmd_github(&core, &args[2..]).await,
        "providers" => cmd_providers(&core, &args[2..]).await,
        "update-check" => cmd_update_check(&core).await,
        other => Err(format!(
            "Unknown command: {other}. Try `vigilante-launcher help`."
        )),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn print_help() {
    println!(
        "Vigilante Launcher {} (Linux / Windows)\n\
\n\
Usage:\n\
  vigilante-launcher                         Launch the GUI\n\
  vigilante-launcher steam                   Show detected Steam folders and libraries\n\
  vigilante-launcher freebooter status|sync|install-bundled|set <key> <value>|flag <appid> <flag> <on|off>|remove-steamstub <appid|dir>\n\
  vigilante-launcher auth status|login|code <code>|logout\n\
  vigilante-launcher search <query>          Search the Steam store\n\
  vigilante-launcher details <appid|url>     Show game details\n\
  vigilante-launcher sources <appid>         Check available manifest sources\n\
  vigilante-launcher add <appid|url> [--source NAME] [--fast]\n\
  vigilante-launcher list                    List installed .lua files\n\
  vigilante-launcher remove <appid>          Remove an installed .lua file\n\
  vigilante-launcher install <file>...       Install dropped .lua/.manifest/.zip files\n\
  vigilante-launcher vault <appid>           List saved lua variants/presets\n\
  vigilante-launcher fixes <appid>           List available Denuvo fixes\n\
  vigilante-launcher depot-download <appid> <depot> <manifest> <outDir>\n\
  vigilante-launcher launch <appid>          Show Steam launch options from appinfo.vdf\n\
  vigilante-launcher stats <appid>           Show achievements/stats schema summary\n\
  vigilante-launcher stats-set <appid> <api_name> <value>\n\
  vigilante-launcher ach-set <appid> <api_name> <true|false>\n\
  vigilante-launcher github status|token <token>|device|clear  GitHub API authentication\n\
  vigilante-launcher providers status|ryuu <key>|depotbox <key>|steamtools <token>|steamtools-pair|clear\n\
  vigilante-launcher update-check            Check GitHub for a newer Vigilante Launcher release\n",
        config::APP_VERSION
    );
}

fn cmd_steam(core: &AppCore) -> Result<(), String> {
    match core.steam_root() {
        Some(root) => {
            println!("steam_root: {}", root.display());
            println!("valid: {}", steam::is_valid_steam(&root));
            println!("steam_running: {}", steam::is_steam_running());
            println!("loader: {:?}", steam::detect_loader_hint(Some(&root)));
            println!(
                "mode: {}",
                core.settings
                    .selected_mode()
                    .unwrap_or_else(|| "auto".into())
            );
            println!("steam_freebooter_installed: {}", freebooter::installed());
            println!(
                "steam_freebooter_dev_build: {}",
                freebooter::dev_layout_present()
            );
            if let Some(launcher) = freebooter::launcher_path() {
                println!("steam_freebooter_launcher: {}", launcher.display());
            }
            println!(
                "steam_freebooter_config: {}",
                freebooter::config_path().display()
            );
            println!(
                "lua_dir: {}",
                core.lua_dir()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            );
            println!("depotcache: {}", steam::depot_cache_dir(&root).display());
            println!("libraries:");
            for lib in steam::library_roots(&root) {
                println!("  - {}", lib.display());
            }
            let installed = steam::enumerate_installed(&root);
            println!("installed_games: {}", installed.len());
            let dir = core
                .lua_dir()
                .unwrap_or_else(|| steam::st_plug_in_dir(&root));
            let luas = LuaInstaller::enumerate_installed(&dir);
            println!("installed_luas: {}", luas.len());
            for (id, path) in luas.iter().take(20) {
                let parsed = lua::parse_file(path, *id);
                match parsed {
                    Some(c) => println!(
                        "  {id}: {} depots, {} dlc, {} active pins, {} commented pins",
                        c.depot_count(),
                        c.dlc_count(),
                        c.active_pins.len(),
                        c.commented_pins.len()
                    ),
                    None => println!("  {id}: (unparseable)"),
                }
            }
        }
        None => {
            println!("steam_root: not found");
            return Err("Steam was not found. Pass --steam <path> or set STEAM_DIR.".into());
        }
    }
    Ok(())
}

async fn cmd_auth(core: &AppCore, args: &[String]) -> Result<(), String> {
    match args.first().map(|s| s.as_str()).unwrap_or("status") {
        "status" => {
            let s = core.auth.snapshot();
            println!("signed_in: {}", s.is_signed_in);
            if s.is_signed_in {
                println!("display_name: {}", s.display_name.unwrap_or_default());
                println!("email: {}", s.email.unwrap_or_default());
                println!("bot_provisioned: {}", s.is_bot_provisioned);
            }
            if let Some(usage) = core.api.get_standard_usage().await {
                println!("daily_usage: {}/{}", usage.used, usage.limit);
            }
        }
        "login" => {
            println!("Opening Discord sign-in in your browser…");
            core.auth.sign_in().await.map_err(|e| e.0)?;
            let s = core.auth.snapshot();
            println!(
                "Signed in as {}",
                s.display_name
                    .unwrap_or_else(|| s.email.unwrap_or_default())
            );
        }
        "code" => {
            let code = args
                .get(1)
                .ok_or("usage: vigilante-launcher auth code <code>")?;
            core.auth.sign_in_with_code(code).await.map_err(|e| e.0)?;
            let s = core.auth.snapshot();
            println!(
                "Signed in as {}",
                s.display_name
                    .unwrap_or_else(|| s.email.unwrap_or_default())
            );
        }
        "logout" => {
            core.auth.sign_out();
            println!("Signed out.");
        }
        other => return Err(format!("unknown auth command: {other}")),
    }
    Ok(())
}

async fn cmd_freebooter(core: &AppCore, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            let status = freebooter::get_status(&core.github).await;
            println!("installed: {}", status.installed);
            println!("dev_build: {}", status.dev_layout);
            println!("managed_bundled: {}", status.managed);
            println!(
                "injectors: 64-bit={} 32-bit={}",
                status.has_injector_64, status.has_injector_32
            );
            println!(
                "public_fallback_legacy: {}",
                freebooter::public_layout_present()
            );
            println!(
                "launcher: {}",
                status
                    .launcher
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "-".into())
            );
            println!("config: {}", freebooter::config_path().display());
            println!("lua_dir: {}", freebooter::lua_dir().display());
            println!("log: {}", freebooter::log_path().display());
            println!("cloud_endpoint: {}", freebooter::cloud_endpoint());
            println!(
                "version: {} latest: {} update_available: {} offline: {}",
                status.version.as_deref().unwrap_or("-"),
                status.latest.as_deref().unwrap_or("-"),
                status.update_available,
                status.offline
            );
            let c = &status.config;
            println!(
                "entries: {} steam, {} non-steam",
                c.steam_entries, c.non_steam_entries
            );
            println!(
                "settings: disable_family_share_lock={} play_not_owned_games={} extended_logging={} log_level={} hubcap_key={} ryuu_key={}",
                c.disable_family_share_lock,
                c.play_not_owned_games,
                c.extended_logging,
                c.log_level,
                c.has_hubcap_key,
                c.has_ryuu_key
            );
            for e in freebooter::read_entries() {
                println!(
                    "entry: {} id={} name={}{}{}{}",
                    if e.is_steam { "steam" } else { "non_steam" },
                    e.id,
                    e.name.as_deref().unwrap_or("-"),
                    if e.spacewar_fix { " spacewar_fix" } else { "" },
                    if e.epic_fix { " epic_fix" } else { "" },
                    if e.force_offline {
                        " force_offline"
                    } else {
                        ""
                    }
                );
            }
            Ok(())
        }
        "install-bundled" | "install" | "update" => {
            let status = freebooter::install_public(core).await?;
            println!(
                "installed: {} (managed={} dev_build={} 64-bit={} 32-bit={})",
                status.version.as_deref().unwrap_or("bundled runtime"),
                status.managed,
                status.dev_layout,
                status.has_injector_64,
                status.has_injector_32
            );
            println!(
                "launcher: {}",
                freebooter::launcher_path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "-".into())
            );
            println!("config: {}", freebooter::config_path().display());
            println!("lua_dir: {}", freebooter::lua_dir().display());
            Ok(())
        }
        "sync" => {
            freebooter::sync_hubcap_key(core.settings.hubcap_api_key().as_deref());
            if let Some(dir) = core.lua_dir() {
                let items: Vec<(i64, Option<String>)> = LuaInstaller::enumerate_installed(&dir)
                    .into_iter()
                    .map(|(id, _)| {
                        let name = core
                            .app_info
                            .get_cached(id)
                            .map(|i| i.name)
                            .or_else(|| core.app_list.get_name(id));
                        (id, name)
                    })
                    .collect();
                freebooter::sync_entries_from_luas(&items);
                println!(
                    "synced {} lua(s) into {}",
                    items.len(),
                    freebooter::config_path().display()
                );
            } else {
                println!(
                    "synced Hubcap key into {}",
                    freebooter::config_path().display()
                );
            }
            Ok(())
        }
        "remove-steamstub" => {
            let raw = args
                .get(1)
                .ok_or("usage: vigilante-launcher freebooter remove-steamstub <appid|dir>")?;
            let dir = if let Some(id) = appid_from_input(raw) {
                let root = core.valid_steam_root().ok_or("Steam location not found.")?;
                steam::get_install_dir(&root, id)
                    .ok_or_else(|| format!("install folder not found for app {id}"))?
            } else {
                PathBuf::from(raw)
            };
            let report = freebooter::remove_steamstub_in_dir(&dir)?;
            println!(
                "{}: {} .exe scanned, {} SteamStub payload(s) removed",
                dir.display(),
                report.seen,
                report.unpacked
            );
            Ok(())
        }
        "set" => {
            let key = args
                .get(1)
                .ok_or("usage: vigilante-launcher freebooter set <key> <value>")?;
            let value = args
                .get(2)
                .ok_or("usage: vigilante-launcher freebooter set <key> <value>")?;
            let ok = match key.as_str() {
                "disable_family_share_lock" | "play_not_owned_games" | "extended_logging" => {
                    freebooter::set_setting_bool(key, value == "true" || value == "1")
                }
                "log_level" => freebooter::set_setting_int(
                    key,
                    value
                        .parse::<i64>()
                        .map_err(|_| "log_level must be an integer")?,
                ),
                "hubcap_api_key" | "ryuu_api_key" | "real_debrid_key" | "torbox_key"
                | "download_dir" => {
                    let v = if value.is_empty() || value == "clear" || value == "null" {
                        None
                    } else {
                        Some(value.as_str())
                    };
                    freebooter::set_setting_string(key, v)
                }
                other => return Err(format!("unknown steam-freebooter setting: {other}")),
            };
            println!(
                "{key}: {}",
                if ok {
                    "updated"
                } else {
                    "unchanged/unavailable"
                }
            );
            Ok(())
        }
        "flag" => {
            let id = args
                .get(1)
                .and_then(|s| appid_from_input(s))
                .ok_or("usage: vigilante-launcher freebooter flag <appid> <spacewar_fix|epic_fix|force_offline> <true|false>")?;
            let key = args.get(2).ok_or("missing flag name")?;
            let enabled = matches!(
                args.get(3).map(|s| s.as_str()),
                Some("true") | Some("1") | Some("on")
            );
            let ok = freebooter::set_entry_flag(id, key, enabled);
            println!(
                "entry {id} {key}={enabled}: {}",
                if ok {
                    "updated"
                } else {
                    "entry or flag not found"
                }
            );
            Ok(())
        }
        other => Err(format!(
            "unknown freebooter command: {other} (try status, sync, set, flag, remove-steamstub)"
        )),
    }
}

async fn cmd_search(core: &AppCore, args: &[String]) -> Result<(), String> {
    let query = args.join(" ");
    if query.trim().is_empty() {
        return Err("usage: vigilante-launcher search <query>".into());
    }
    for r in core.api.search(&query).await.map_err(|e| e.message())? {
        println!("{}  {}", r.app_id, r.name);
    }
    Ok(())
}

async fn cmd_details(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher details <appid|url>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    match core.api.get_details(&id.to_string()).await {
        Some(d) => {
            println!("name: {}", d.name);
            println!("appid: {}", d.appid);
            println!("type: {}", d.kind);
            if let Some(base) = d.base_app_id {
                println!("base_app_id: {base}");
            }
            println!("genres: {}", d.genres.join(", "));
            if let Some(rel) = d.release_date {
                println!("release_date: {rel}");
            }
            if let Some(img) = d.header_image {
                println!("header_image: {img}");
            }
        }
        None => return Err("no details found".into()),
    }
    Ok(())
}

async fn cmd_sources(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher sources <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    let rows = sources::check_sources(
        &core.api,
        &core.hubcap,
        &core.auth,
        &core.settings,
        &id.to_string(),
    )
    .await
    .map_err(|e| e.message())?;
    for row in &rows {
        let mut line = format!(
            "{}: {}",
            row.display_name,
            if row.locked && row.requires_key && !row.available() {
                "needs key".to_string()
            } else if row.locked {
                format!("{} (locked)", row.status)
            } else {
                row.status.clone()
            }
        );
        if let Some(stats) = &row.stats {
            line.push_str(&format!(" [{stats}]"));
        }
        if let Some(url) = &row.discord_url {
            line.push_str(&format!(" ({url})"));
        }
        println!("{line}");
    }
    if let Some(key) = core.settings.hubcap_api_key() {
        if let Some(stats) = core.hubcap.get_stats(&key).await {
            println!(
                "hubcap_usage: {}/{} (can_request={})",
                stats.daily_usage, stats.daily_limit, stats.can_make_requests
            );
        }
    }
    if core.auth.is_signed_in() {
        if let Some(usage) = core.api.get_standard_usage().await {
            let supporter = core
                .api
                .get_supporter_status()
                .await
                .map(|s| s.is_supporter)
                .unwrap_or(false);
            println!(
                "standard_usage: {}{}",
                usage.used,
                if supporter {
                    " / Unlimited".to_string()
                } else {
                    format!("/{}", usage.limit)
                }
            );
        }
    }
    Ok(())
}

async fn cmd_add(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher add <appid|url> [--source NAME] [--fast]")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    let mut forced_source: Option<String> = None;
    let mut fast = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--source" => {
                forced_source = args.get(i + 1).cloned();
                i += 2;
            }
            "--fast" => {
                fast = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
    fast |= core.settings.fast_fetch();
    let details = core
        .api
        .get_details(&id.to_string())
        .await
        .ok_or("could not load game details")?;
    if details.is_dlc() {
        return Err("DLC apps cannot be added directly; add the base game.".into());
    }
    let mut rows = sources::check_sources(
        &core.api,
        &core.hubcap,
        &core.auth,
        &core.settings,
        &id.to_string(),
    )
    .await
    .map_err(|e| e.message())?;
    // Non-key sources first unless FastFetch; Hubcap/key sources last.
    if !fast {
        rows.sort_by_key(|r| r.requires_key);
    }
    let chosen = if let Some(name) = forced_source {
        let found = rows.iter().find(|r| {
            r.id.eq_ignore_ascii_case(&name) || r.display_name.eq_ignore_ascii_case(&name)
        });
        match found {
            Some(row) => {
                if !row.can_download() {
                    return Err(format!(
                        "source {} is not available (status={}, locked={})",
                        row.id, row.status, row.locked
                    ));
                }
                row.clone()
            }
            None => return Err(format!("unknown source: {name}")),
        }
    } else {
        let can_auth = !core.auth.is_guest();
        let available: Vec<&sources::SourceCheckRow> = rows
            .iter()
            .filter(|r| {
                r.can_download()
                    && (!matches!(r.kind, sources::SourceKind::LuaToolsApi) || can_auth)
            })
            .collect();
        match available.first() {
            Some(row) => (*row).clone(),
            None => {
                return Err(format!(
                    "no downloadable source for {}. Run `vigilante-launcher sources {id}` for details (sign in first).",
                    details.name
                ))
            }
        }
    };
    let is_luatools_api = matches!(chosen.kind, sources::SourceKind::LuaToolsApi);
    if is_luatools_api && core.auth.is_guest() {
        return Err(
            "Sign in with Discord first (vigilante-launcher auth login or auth code).".into(),
        );
    }
    println!(
        "Downloading {} ({}) from {}…",
        details.name, id, chosen.display_name
    );
    let manager = DownloadManager::new(core.clone());
    let job = JobSpec::Manifest {
        app_id: id,
        game_name: Some(details.name.clone()),
        source: chosen.id.clone(),
        needs_key: chosen.requires_key,
        confirm_overwrite: false,
    };
    let item_id = manager.enqueue(job);
    let record = manager
        .wait_for(&item_id)
        .await
        .ok_or("download requires interactive confirmation; use the GUI")?;
    match record.status.as_str() {
        "Completed" => {
            println!("{}", record.message.unwrap_or_default());
            if let Some(path) = record.reveal_path {
                println!("installed: {path}");
            }
            Ok(())
        }
        _ => Err(record
            .message
            .unwrap_or_else(|| format!("install failed ({})", record.status))),
    }
}

fn cmd_list(core: &AppCore) -> Result<(), String> {
    core.valid_steam_root().ok_or("Steam location not found.")?;
    let dir = core.lua_dir().ok_or("Steam location not found.")?;
    let vault = LuaVault::new(Some(dir.clone()));
    let mut installed = LuaInstaller::enumerate_installed(&dir);
    installed.sort_by_key(|(id, _)| *id);
    for (id, path) in installed {
        let name = core
            .app_info
            .get_cached(id)
            .or_else(|| {
                core.app_list
                    .get_name(id)
                    .map(|name| crate::models::SteamAppInfo {
                        name,
                        header_image: None,
                    })
            })
            .map(|i| i.name)
            .unwrap_or_else(|| format!("App {id}"));
        let parsed = lua::parse_file(&path, id);
        let active_hash = vault.get_active_hash(id);
        let variant = active_hash
            .as_deref()
            .and_then(|h| vault.get_variants(id).into_iter().find(|v| v.hash == h));
        let badge = variant
            .map(|v| format!(" [{}]", v.display_label()))
            .unwrap_or_default();
        match parsed {
            Some(c) => println!(
                "{id}  {name}{badge}  — {} depots, {} DLC, {} pinned",
                c.depot_count(),
                c.dlc_count(),
                c.active_pins.len()
            ),
            None => println!("{id}  {name}{badge}  — (unparseable)"),
        }
    }
    Ok(())
}

fn cmd_remove(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher remove <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    let dir = core
        .lua_dir()
        .filter(|_| core.valid_steam_root().is_some())
        .ok_or("Steam location not found.")?;
    let path = dir.join(format!("{id}.lua"));
    if !path.exists() {
        return Err(format!("no lua file installed for {id}"));
    }
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    let disabled = dir.join(format!("{id}.lua.disabled"));
    let _ = std::fs::remove_file(disabled);
    core.cache.remove_loaded_app_id(id);
    if core.uses_freebooter() {
        freebooter::remove_entry(id);
    }
    println!("Removed {}", path.display());
    Ok(())
}

fn cmd_install(core: &AppCore, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("usage: vigilante-launcher install <file>...".into());
    }
    let root = core.valid_steam_root().ok_or("Steam location not found.")?;
    let installer = LuaInstaller::new(
        Some(root),
        core.lua_dir(),
        core.settings.auto_update_apps(),
        core.vault(),
        core.cache.clone(),
    );
    for raw in args {
        let path = PathBuf::from(raw);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let result = match ext.as_str() {
            "manifest" => installer.install_manifest_file(&path),
            "lua" => {
                let Some(id) = lua::app_id_from_name(&path) else {
                    return Err(format!(
                        "{}: filename must start with an app id",
                        path.display()
                    ));
                };
                installer.install_lua_file(&path, id, false, None)
            }
            "zip" => {
                let Some(id) = lua::app_id_for_zip(&path) else {
                    return Err(format!(
                        "{}: no app id in filename or .lua entry",
                        path.display()
                    ));
                };
                installer.install_zip(&path, id, false, None)
            }
            _ => return Err(format!("{}: unsupported file type", path.display())),
        };
        if let Some(err) = result.error {
            return Err(err);
        }
        if result.any_failed() {
            return Err(format!(
                "{}: {} file(s) failed",
                path.display(),
                result.failed.len()
            ));
        }
        if result.lua_installed && core.uses_freebooter() {
            let id = lua::app_id_from_name(&path).or_else(|| lua::app_id_for_zip(&path));
            if let Some(id) = id {
                let name = core
                    .app_info
                    .get_cached(id)
                    .map(|i| i.name)
                    .or_else(|| core.app_list.get_name(id));
                freebooter::add_entry(id, name.as_deref());
            }
        }
        println!(
            "{}: lua={} manifests={}",
            path.display(),
            result.lua_installed,
            result.manifest_count
        );
    }
    Ok(())
}

fn cmd_vault(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher vault <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    let vault = core.vault();
    let active = vault.get_active_hash(id);
    for v in vault.get_variants(id) {
        let mark = if Some(&v.hash) == active.as_ref() {
            "*"
        } else {
            " "
        };
        println!(
            "{mark} {}  {}  {}/{}  {} depots, {} DLC, {} pins",
            v.hash,
            v.display_label(),
            v.kind,
            v.build_id.as_deref().unwrap_or("-"),
            v.depot_count,
            v.dlc_count,
            v.manifest_ids.len()
        );
    }
    Ok(())
}

async fn cmd_fixes(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher fixes <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    match crate::providers::fetch_fixes(core, &id.to_string()).await {
        Some(resp) => {
            println!(
                "{} ({}): {} fix(es)",
                resp.name,
                resp.appid,
                resp.fixes.len()
            );
            for fix in resp.fixes {
                println!(
                    "  {}  {}  manifest={} fix={}{}{}",
                    fix.id,
                    fix.title,
                    fix.has_manifest,
                    fix.has_fix,
                    fix.source
                        .as_deref()
                        .map(|s| format!("  source={s}"))
                        .unwrap_or_default(),
                    fix.size
                        .as_deref()
                        .map(|s| format!("  size={s}"))
                        .unwrap_or_default()
                );
                if let Some(desc) = fix.description {
                    if !desc.trim().is_empty() {
                        println!("      {}", desc.replace('\n', " "));
                    }
                }
            }
        }
        None => println!("No fixes available for {id}."),
    }
    Ok(())
}

async fn cmd_providers(core: &AppCore, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    let http = crate::providers::http_client();
    match sub {
        "status" => {
            println!(
                "ryuu: {}",
                match core.settings.ryuu_api_key() {
                    Some(key) => match crate::providers::validate_ryuu_key(&http, &key).await {
                        Ok(account) => format!("connected as @{} (key saved)", account.username),
                        Err(err) => format!("key saved but invalid: {err}"),
                    },
                    None => "not configured (public manifest downloads still work)".into(),
                }
            );
            println!(
                "walftech: {}",
                if crate::providers::walftech_check(&http, "440").await {
                    "available (public PoW gate)"
                } else {
                    "unavailable"
                }
            );
            println!(
                "depotbox: {}",
                match core.settings.depotbox_api_key() {
                    Some(key) => match crate::providers::validate_depotbox_key(&http, &key).await {
                        Ok(status) => format!("{status} (key saved)"),
                        Err(err) => format!("key saved but invalid: {err}"),
                    },
                    None => "not configured (needs a DepotBox API key)".into(),
                }
            );
            println!(
                "steamtools: {}",
                match core.settings.steamtools_token() {
                    Some(token) =>
                        match crate::providers::validate_steamtools_token(&http, &token).await {
                            Ok(account) => format!(
                                "connected as @{}{} (session saved)",
                                account.username,
                                if account.premium { " · premium" } else { "" }
                            ),
                            Err(err) => format!("session saved but invalid: {err}"),
                        },
                    None =>
                        "not connected (run `vigilante-launcher providers steamtools-pair`)".into(),
                }
            );
            println!(
                "fixes: lua.tools{} + Ryuu + SkyFix",
                if core.auth.is_signed_in() {
                    ""
                } else {
                    " (public listings)"
                }
            );
            Ok(())
        }
        "ryuu" => {
            let key = args
                .get(1)
                .ok_or("usage: vigilante-launcher providers ryuu <key|clear>")?;
            if matches!(key.as_str(), "clear" | "delete" | "remove") {
                core.settings.set_ryuu_api_key(None);
                println!("Ryuu API key cleared.");
                return Ok(());
            }
            let account = crate::providers::validate_ryuu_key(&http, key).await?;
            core.settings.set_ryuu_api_key(Some(key.clone()));
            println!("Connected Ryuu as @{} (key saved)", account.username);
            Ok(())
        }
        "depotbox" => {
            let key = args
                .get(1)
                .ok_or("usage: vigilante-launcher providers depotbox <key|clear>")?;
            if matches!(key.as_str(), "clear" | "delete" | "remove") {
                core.settings.set_depotbox_api_key(None);
                println!("DepotBox API key cleared.");
                return Ok(());
            }
            let status = crate::providers::validate_depotbox_key(&http, key).await?;
            core.settings.set_depotbox_api_key(Some(key.clone()));
            println!("{status} (key saved)");
            Ok(())
        }
        "steamtools" => {
            let token = args
                .get(1)
                .ok_or("usage: vigilante-launcher providers steamtools <token|clear>")?;
            if matches!(token.as_str(), "clear" | "delete" | "remove") {
                core.settings.set_steamtools_token(None);
                println!("SteamTools session cleared.");
                return Ok(());
            }
            let account = crate::providers::validate_steamtools_token(&http, token).await?;
            core.settings.set_steamtools_token(Some(token.clone()));
            println!(
                "Connected SteamTools as @{}{} (session saved)",
                account.username,
                if account.premium { " · premium" } else { "" }
            );
            Ok(())
        }
        "steamtools-pair" => {
            let pair = crate::providers::pair_begin(&http).await?;
            println!(
                "Open https://manilua.steamtools.app/login and enter code: {}",
                pair.code
            );
            println!("(or use `/login {}` in the SteamTools Discord)", pair.code);
            println!(
                "Waiting up to {} seconds for confirmation…",
                pair.expires_in_ms / 1000
            );
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_millis(pair.expires_in_ms);
            loop {
                match crate::providers::pair_status(&http, &pair.request_id).await? {
                    Some((token, account)) => {
                        core.settings.set_steamtools_token(Some(token));
                        println!(
                            "Connected SteamTools as @{}{} (session saved)",
                            account.username,
                            if account.premium { " · premium" } else { "" }
                        );
                        return Ok(());
                    }
                    None => {
                        if std::time::Instant::now() >= deadline {
                            return Err("SteamTools login code expired.".into());
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                }
            }
        }
        "clear" => {
            core.settings.set_ryuu_api_key(None);
            core.settings.set_depotbox_api_key(None);
            core.settings.set_steamtools_token(None);
            println!("Ryuu, DepotBox and SteamTools provider credentials cleared.");
            Ok(())
        }
        other => Err(format!(
            "Unknown providers command: {other}. Try `vigilante-launcher providers status`."
        )),
    }
}

async fn cmd_github(core: &AppCore, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    let http = crate::net::client_with_defaults(std::time::Duration::from_secs(15));
    match sub {
        "status" => match crate::github_auth::resolve_token(Some(&core.settings)) {
            Some((token, source)) => {
                println!("source: {source}");
                println!("token: {}", crate::github_auth::mask_token(&token));
                match crate::github_auth::validate_token(&http, &token).await {
                    Ok(id) => println!("connected_as: @{}", id.login),
                    Err(err) => println!("validation: {err}"),
                }
            }
            None => println!(
                "not configured (set GITHUB_TOKEN/GH_TOKEN, save a token, or install gh CLI)"
            ),
        },
        "token" => {
            let token = args
                .get(1)
                .ok_or("usage: vigilante-launcher github token <token>")?;
            let id = crate::github_auth::validate_token(&http, token).await?;
            core.settings.set_github_token(Some(token.clone()));
            println!("Connected as @{} (token saved)", id.login);
        }
        "clear" => {
            core.settings.set_github_token(None);
            println!("Saved GitHub token cleared.");
        }
        "device" => {
            let client_id = crate::github_auth::device_client_id().ok_or(
                "Set VIGILANTE_GITHUB_CLIENT_ID to a GitHub OAuth App client ID with Device Flow enabled.",
            )?;
            let code = crate::github_auth::request_device_code(&http, &client_id).await?;
            println!(
                "Open {} and enter code: {}",
                code.verification_uri, code.user_code
            );
            let _ = open::that_detached(&code.verification_uri);
            let interval = code.interval.max(1);
            let deadline =
                std::time::Instant::now() + std::time::Duration::from_secs(code.expires_in);
            loop {
                if std::time::Instant::now() >= deadline {
                    return Err("GitHub device authorization expired.".into());
                }
                tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
                if let Some(token) =
                    crate::github_auth::poll_device_token(&http, &client_id, &code.device_code)
                        .await?
                {
                    let id = crate::github_auth::validate_token(&http, &token).await?;
                    core.settings.set_github_token(Some(token));
                    println!("Connected as @{} (token saved)", id.login);
                    break;
                }
            }
        }
        other => {
            return Err(format!(
                "Unknown github command: {other} (try status, token, device, clear)"
            ))
        }
    }
    Ok(())
}

async fn cmd_update_check(core: &AppCore) -> Result<(), String> {
    let mut latest: Option<crate::models::GithubRelease> = None;
    for repo in config::GITHUB_RELEASES_REPOS {
        if let Some((owner, name)) = repo
            .trim_start_matches("https://github.com/")
            .split_once('/')
        {
            let rel = crate::api::fetch_latest_release(&core.github, owner, name).await;
            if rel
                .as_ref()
                .map(|r| !r.tag_name.is_empty())
                .unwrap_or(false)
            {
                latest = rel;
                break;
            }
        }
    }
    match latest {
        Some(rel) => {
            println!("current: {}", config::APP_VERSION);
            println!("latest:  {}", rel.tag_name);
        }
        None => return Err("No release published yet, or GitHub could not be reached.".into()),
    }
    Ok(())
}

#[allow(dead_code)]
fn _status_debug(s: DownloadStatus) -> &'static str {
    s.as_str()
}

async fn cmd_depot_download(core: &AppCore, args: &[String]) -> Result<(), String> {
    if args.len() < 4 {
        return Err(
            "usage: vigilante-launcher depot-download <appid> <depot> <manifest> <outDir>".into(),
        );
    }
    let app_id = args[0].parse::<i64>().map_err(|_| "invalid appid")?;
    let depot_id = args[1].parse::<i64>().map_err(|_| "invalid depot id")?;
    let manifest_id = args[2].clone();
    let out_dir = PathBuf::from(&args[3]);
    let selection = crate::models::DepotSelection {
        depot_id,
        manifest_id: Some(manifest_id),
        manifest_path: None,
        size: 0,
        from_app_id: None,
    };
    let cancel = tokio_util::sync::CancellationToken::new();
    let progress = |bytes: i64, total: Option<i64>| {
        if let Some(total) = total.filter(|t| *t > 0) {
            let pct = (bytes as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
            print!("\r{pct:5.1}% ({bytes}/{total} bytes)");
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    };
    let phase = |msg: String| {
        println!("\n{msg}");
    };
    let on_done = |_depot: i64| {};
    let res = crate::depotdl::download_depots(
        core,
        app_id,
        &app_id.to_string(),
        &[selection],
        &out_dir,
        cancel,
        &progress,
        &phase,
        &on_done,
    )
    .await;
    println!();
    match res {
        Ok(n) => {
            println!("Downloaded {n} depot(s) to {}", out_dir.display());
            Ok(())
        }
        Err(e) => Err(e.message()),
    }
}

fn cmd_launch(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher launch <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    match crate::appinfo::read_state(core, id) {
        Some(state) => {
            println!(
                "app {} · change {} · installdir {} · modded={}",
                state.app_id,
                state.change_number,
                state.install_dir.as_deref().unwrap_or("-"),
                state.is_modded
            );
            for opt in state.current {
                println!(
                    "  [{}] {} | args='{}' | type={} | os={} arch={} beta={} dlc={} | {}",
                    opt.index,
                    opt.executable,
                    opt.arguments,
                    opt.kind,
                    opt.os_list,
                    opt.os_arch,
                    opt.beta_key,
                    opt.owns_dlc,
                    opt.description
                );
            }
        }
        None => println!("No appinfo entry found for {id}."),
    }
    Ok(())
}

fn cmd_stats(core: &AppCore, args: &[String]) -> Result<(), String> {
    let raw = args
        .first()
        .ok_or("usage: vigilante-launcher stats <appid>")?;
    let id = appid_from_input(raw).ok_or("invalid app id")?;
    let snap = crate::gamestats::load_snapshot(core, id);
    println!(
        "app {} · account {:?} · schema={} · {} achievements · {} stats",
        snap.app_id,
        snap.account,
        snap.has_schema,
        snap.achievements.len(),
        snap.stats.len()
    );
    for a in snap.achievements.iter().take(8) {
        println!(
            "  ach {} [{}] {}",
            a.api_name,
            if a.unlocked { "x" } else { " " },
            a.name
        );
    }
    for s in snap.stats.iter().take(8) {
        println!("  stat {} = {} ({})", s.api_name, s.value, s.display_name);
    }
    Ok(())
}

fn cmd_stats_set(core: &AppCore, args: &[String]) -> Result<(), String> {
    if args.len() < 3 {
        return Err("usage: vigilante-launcher stats-set <appid> <api_name> <value>".into());
    }
    let id = appid_from_input(&args[0]).ok_or("invalid app id")?;
    let value = args[2]
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| "invalid numeric value")?;
    let mut edit = crate::gamestats::GameStatsEdit::default();
    edit.stats.insert(args[1].clone(), value);
    let msg = crate::gamestats::save_to_file(core, id, &edit)?;
    println!("{msg}");
    Ok(())
}

fn cmd_ach_set(core: &AppCore, args: &[String]) -> Result<(), String> {
    if args.len() < 3 {
        return Err("usage: vigilante-launcher ach-set <appid> <api_name> <true|false>".into());
    }
    let id = appid_from_input(&args[0]).ok_or("invalid app id")?;
    let unlocked = match args[2].to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => return Err("value must be true or false".into()),
    };
    let mut edit = crate::gamestats::GameStatsEdit::default();
    edit.achievements.insert(args[1].clone(), unlocked);
    let msg = crate::gamestats::save_to_file(core, id, &edit)?;
    println!("{msg}");
    Ok(())
}
