use std::path::{Path, PathBuf};

use freebooter_core::config::{self, Config};
use freebooter_core::hot_reload::apply_lua_file_change;
use freebooter_core::hubcapmanifest::{
    HubcapManifestProvider, ReqwestHubcapClient, ReqwestRyuuClient, RyuuManifestProvider,
    HUBCAP_BASE_URL, RYUU_BASE_URL,
};
use freebooter_core::RuntimeIndex;

fn main() {
    if let Err(err) = config::load_provider_env_file() {
        eprintln!("provider env warning: {err}");
    }
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("config-init") => {
            let path = args.next().map(PathBuf::from);
            config_init(path.as_deref());
        }
        Some("config-show") => config_show(),
        Some("config-add-app") => {
            let app_id = args.next().unwrap_or_else(|| usage());
            config_add_app(parse_app_id(&app_id));
        }
        Some("steam-probe") => steam_probe(),
        Some("lua-once") => {
            let lua = args.next().unwrap_or_else(|| usage());
            let steam_dir = args.next().map(PathBuf::from);
            lua_once(Path::new(&lua), steam_dir.as_deref());
        }
        Some("verify-event-log") => {
            let path = args.next().unwrap_or_else(|| usage());
            verify_event_log(Path::new(&path));
        }
        Some("verify-linux-hooks") => {
            let path = args.next().unwrap_or_else(|| usage());
            verify_linux_hooks(Path::new(&path));
        }
        Some("hubcap-once") => {
            let app_id = args.next().unwrap_or_else(|| usage());
            let lua_dir = args.next().unwrap_or_else(|| usage());
            let steam_dir = args.next().unwrap_or_else(|| usage());
            let base_url = args.next().unwrap_or_else(|| HUBCAP_BASE_URL.to_string());
            hubcap_once(
                parse_app_id(&app_id),
                Path::new(&lua_dir),
                Path::new(&steam_dir),
                &base_url,
            );
        }
        Some("hubcap-configured") => {
            let base_url = args.next().unwrap_or_else(|| HUBCAP_BASE_URL.to_string());
            hubcap_configured(&base_url);
        }
        Some("ryuu-once") => {
            let app_id = args.next().unwrap_or_else(|| usage());
            let lua_dir = args.next().unwrap_or_else(|| usage());
            let steam_dir = args.next().unwrap_or_else(|| usage());
            let base_url = args.next().unwrap_or_else(|| RYUU_BASE_URL.to_string());
            ryuu_once(
                parse_app_id(&app_id),
                Path::new(&lua_dir),
                Path::new(&steam_dir),
                &base_url,
            );
        }
        Some("ryuu-configured") => {
            let base_url = args.next().unwrap_or_else(|| RYUU_BASE_URL.to_string());
            ryuu_configured(&base_url);
        }
        _ => usage(),
    }
}

fn verify_linux_hooks(path: &Path) {
    #[cfg(target_os = "linux")]
    {
        let image = match freebooter_core::linux_resolve::MappedElf::load(path) {
            Ok(image) => image,
            Err(err) => {
                eprintln!("failed to load {}: {err}", path.display());
                std::process::exit(1);
            }
        };
        let base = image.maps.base;
        let hooks = freebooter_core::linux_resolve::resolve_app_hooks(&image.maps);
        println!("path={}", path.display());
        println!("module_base={base:#x}");
        println!("module_size={}", image.maps.end.saturating_sub(base));
        let mut missing = Vec::new();
        let mut print_hook =
            |name: &str, hook: &freebooter_core::linux_resolve::ResolvedHook| match hook.addr {
                Some(addr) => println!(
                    "hook.{name}={:#x} offset={:#x} strategy={}",
                    addr,
                    addr.wrapping_sub(base),
                    hook.strategy
                ),
                None => {
                    println!("hook.{name}=UNRESOLVED strategy={}", hook.strategy);
                    missing.push(name.to_string());
                }
            };
        print_hook("CheckAppOwnership", &hooks.check_app_ownership);
        print_hook("GetSubscribedApps", &hooks.get_subscribed_apps);
        print_hook("SpawnProcess", &hooks.spawn_process);
        print_hook("BuildDepotDependency", &hooks.build_depot_dependency);
        print_hook("ReadDepotKeyFromRegistry", &hooks.read_depot_key);
        print_hook("LoadPackage", &hooks.load_package);
        print_hook("GetManifestRequestCode", &hooks.get_manifest_request_code);
        println!(
            "hook.SendCallbackToPipe count={} strategy={}",
            hooks.send_callback_pipe_addrs.len(),
            hooks.send_callback_strategy
        );
        if hooks.send_callback_pipe_addrs.len() < 2 {
            missing.push("SendCallbackToPipe".to_string());
        }
        for (i, addr) in hooks.send_callback_pipe_addrs.iter().enumerate() {
            println!(
                "hook.SendCallbackToPipe.{i}={addr:#x} offset={:#x}",
                addr.wrapping_sub(base)
            );
        }
        match freebooter_core::linux_resolve::resolve_user_app_info(&image.maps) {
            Some(res) => println!(
                "user_app_info.vtable={:#x} offset={:#x} get_app_data_section_slot={} request_app_info_update_slot={} slots={}",
                res.vtable,
                res.vtable.wrapping_sub(base),
                res.get_app_data_section_slot,
                res.request_app_info_update_slot,
                res.slots_strategy
            ),
            None => {
                println!("user_app_info=UNRESOLVED");
                missing.push("UserAppInfo".to_string());
            }
        }
        match freebooter_core::linux_resolve::resolve_package_info_cache(&image.maps) {
            Some(res) => println!(
                "package_info_cache.vtable={:#x} offset={:#x}",
                res.vtable,
                res.vtable.wrapping_sub(base)
            ),
            None => {
                println!("package_info_cache=UNRESOLVED");
                missing.push("PackageInfoCache".to_string());
            }
        }
        match freebooter_core::linux_resolve::resolve_license_flag(&image.maps) {
            Some(res) => println!(
                "license_flag.wrapper={:#x} offset={:#x} flag_offset={:#x} strategy={}",
                res.wrapper,
                res.wrapper.wrapping_sub(base),
                res.flag_offset,
                res.strategy
            ),
            None => {
                println!("license_flag=UNRESOLVED");
                missing.push("LicenseFlag".to_string());
            }
        }
        if !missing.is_empty() {
            eprintln!("unresolved hooks: {}", missing.join(", "));
            std::process::exit(1);
        }
        println!("status=ok");
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        eprintln!("verify-linux-hooks is only available on Linux");
        std::process::exit(1);
    }
}

fn config_init(path: Option<&Path>) {
    let path = path
        .map(PathBuf::from)
        .unwrap_or_else(|| match config::default_config_path() {
            Ok(path) => path,
            Err(err) => exit_config_error(err),
        });
    match config::load_or_create(&path) {
        Ok(config) => {
            println!("config_path={}", path.display());
            println!("managed_app_ids={:?}", config.all_app_ids());
        }
        Err(err) => exit_config_error(err),
    }
}

fn config_show() {
    let (path, config) = load_config_or_exit();
    println!("config_path={}", path.display());
    println!("managed_app_ids={:?}", config.all_app_ids());
    println!(
        "hubcap_api_key_configured={}",
        config::hubcap_api_key(&config).is_some()
    );
    println!(
        "ryuu_api_key_configured={}",
        config::ryuu_api_key(&config).is_some()
    );
}

fn config_add_app(app_id: u32) {
    let path = match config::default_config_path() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let mut config = match config::load_or_create(&path) {
        Ok(config) => config,
        Err(err) => exit_config_error(err),
    };
    config.add_app(app_id);
    if let Err(err) = config::save(&path, &config) {
        exit_config_error(err);
    }
    println!("config_path={}", path.display());
    println!("managed_app_ids={:?}", config.all_app_ids());
}

fn steam_probe() {
    let endpoint = freebooter_core::steam::default_cef_version_endpoint();
    match freebooter_core::steam::probe_steam_cef(endpoint) {
        Ok(version) => {
            println!("steam_cef_browser={}", version.browser);
            println!("steam_cef_user_agent={}", version.user_agent);
            println!("steam_cef_ws={}", version.web_socket_debugger_url);
        }
        Err(err) => {
            eprintln!("failed to probe live Steam CEF endpoint {endpoint}: {err}");
            std::process::exit(1);
        }
    }
}

fn lua_once(lua: &Path, steam_dir: Option<&Path>) {
    let index = RuntimeIndex::new();
    match apply_lua_file_change(&index, lua, steam_dir, &[]) {
        Ok(outcome) => {
            println!("managed_app_ids={:?}", outcome.diff.after);
            println!("new_ids={:?}", outcome.diff.new_ids);
            println!("removed_ids={:?}", outcome.diff.removed_ids);
            println!("manifest_sizes={:?}", index.snapshot_manifest_sizes());
            println!("notify_license_change={}", outcome.notify_license_change);
            println!(
                "refresh_manifest_metadata={}",
                outcome.refresh_manifest_metadata
            );
        }
        Err(err) => {
            eprintln!("lua reload failed: {err}");
            std::process::exit(1);
        }
    }
}

fn verify_event_log(path: &Path) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("failed to read {}: {err}", path.display());
            std::process::exit(1);
        }
    };
    let mut loaded = 0usize;
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("event").and_then(|event| event.as_str()) == Some("freebooter_injector_loaded")
        {
            loaded += 1;
        }
    }
    if loaded == 0 {
        eprintln!("no freebooter_injector_loaded events in {}", path.display());
        std::process::exit(1);
    }
    println!("freebooter_injector_loaded_events={loaded}");
}

fn hubcap_once(app_id: u32, lua_dir: &Path, steam_dir: &Path, base_url: &str) {
    let (_, config) = load_config_or_exit();
    let api_key = config::hubcap_api_key(&config).unwrap_or_else(|| {
        eprintln!("missing FREEBOOTER_HUBCAP_API_KEY or HUBCAP_API_KEY");
        std::process::exit(2);
    });
    let index = RuntimeIndex::new();
    config.apply_to_index(&index);
    let provider = HubcapManifestProvider::new(ReqwestHubcapClient::new(base_url, api_key));
    match provider.ingest_app(&index, app_id, lua_dir, steam_dir) {
        Ok(report) => {
            print_ingest_report("hubcap", report);
            println!("managed_app_ids={:?}", index.managed_app_ids());
            println!("manifest_sizes={:?}", index.snapshot_manifest_sizes());
        }
        Err(err) => {
            eprintln!("hubcap ingest failed: {err}");
            std::process::exit(1);
        }
    }
}

fn hubcap_configured(base_url: &str) {
    let (config_path, config) = load_config_or_exit();
    let api_key = config::hubcap_api_key(&config).unwrap_or_else(|| {
        eprintln!("missing FREEBOOTER_HUBCAP_API_KEY or HUBCAP_API_KEY");
        std::process::exit(2);
    });
    let lua_dir = match config::default_lua_dir() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let steam_dir = match config::default_steam_dir() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let index = RuntimeIndex::new();
    config.apply_to_index(&index);
    let provider = HubcapManifestProvider::new(ReqwestHubcapClient::new(base_url, api_key));
    let app_ids = config.all_app_ids();
    let mut ok = 0usize;
    let mut failed = 0usize;

    println!("config_path={}", config_path.display());
    println!("lua_dir={}", lua_dir.display());
    println!("steam_dir={}", steam_dir.display());
    for app_id in app_ids {
        match provider.ingest_app(&index, app_id, &lua_dir, &steam_dir) {
            Ok(report) => {
                ok += 1;
                print_ingest_report("hubcap", report);
            }
            Err(err) => {
                failed += 1;
                eprintln!("hubcap_app={app_id} error={err}");
            }
        }
    }
    println!("hubcap_ok={ok}");
    println!("hubcap_failed={failed}");
    println!("managed_app_ids={:?}", index.managed_app_ids());
    println!("manifest_sizes={:?}", index.snapshot_manifest_sizes());
    if failed > 0 {
        std::process::exit(1);
    }
}

fn ryuu_once(app_id: u32, lua_dir: &Path, steam_dir: &Path, base_url: &str) {
    let (_, config) = load_config_or_exit();
    let api_key = config::ryuu_api_key(&config).unwrap_or_else(|| {
        eprintln!("missing FREEBOOTER_RYUU_API_KEY or RYUU_API_KEY");
        std::process::exit(2);
    });
    let index = RuntimeIndex::new();
    config.apply_to_index(&index);
    let provider = RyuuManifestProvider::new(ReqwestRyuuClient::new(base_url, api_key));
    match provider.ingest_app(&index, app_id, lua_dir, steam_dir) {
        Ok(report) => {
            print_ingest_report("ryuu", report);
            println!("managed_app_ids={:?}", index.managed_app_ids());
            println!("manifest_sizes={:?}", index.snapshot_manifest_sizes());
        }
        Err(err) => {
            eprintln!("ryuu ingest failed: {err}");
            std::process::exit(1);
        }
    }
}

fn ryuu_configured(base_url: &str) {
    let (config_path, config) = load_config_or_exit();
    let api_key = config::ryuu_api_key(&config).unwrap_or_else(|| {
        eprintln!("missing FREEBOOTER_RYUU_API_KEY or RYUU_API_KEY");
        std::process::exit(2);
    });
    let lua_dir = match config::default_lua_dir() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let steam_dir = match config::default_steam_dir() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let index = RuntimeIndex::new();
    config.apply_to_index(&index);
    let provider = RyuuManifestProvider::new(ReqwestRyuuClient::new(base_url, api_key));
    let app_ids = config.all_app_ids();
    let mut ok = 0usize;
    let mut failed = 0usize;

    println!("config_path={}", config_path.display());
    println!("lua_dir={}", lua_dir.display());
    println!("steam_dir={}", steam_dir.display());
    for app_id in app_ids {
        match provider.ingest_app(&index, app_id, &lua_dir, &steam_dir) {
            Ok(report) => {
                ok += 1;
                print_ingest_report("ryuu", report);
            }
            Err(err) => {
                failed += 1;
                eprintln!("ryuu_app={app_id} error={err}");
            }
        }
    }
    println!("ryuu_ok={ok}");
    println!("ryuu_failed={failed}");
    println!("managed_app_ids={:?}", index.managed_app_ids());
    println!("manifest_sizes={:?}", index.snapshot_manifest_sizes());
    if failed > 0 {
        std::process::exit(1);
    }
}

fn print_ingest_report(
    provider: &str,
    report: freebooter_core::hubcapmanifest::HubcapIngestReport,
) {
    println!("{provider}_app={}", report.app_id);
    println!("wrote_lua={}", report.wrote_lua);
    println!("manifests_written={}", report.manifests_written);
    println!("unsafe_entries_ignored={}", report.unsafe_entries_ignored);
    println!("runtime_items={}", report.runtime_items);
    println!(
        "manifest_error={}",
        report.manifest_error.unwrap_or_default()
    );
}

fn parse_app_id(input: &str) -> u32 {
    input.parse::<u32>().unwrap_or_else(|_| {
        eprintln!("invalid app id: {input}");
        std::process::exit(2);
    })
}

fn load_config_or_exit() -> (PathBuf, Config) {
    let path = match config::default_config_path() {
        Ok(path) => path,
        Err(err) => exit_config_error(err),
    };
    let config = match config::load_or_create(&path) {
        Ok(config) => config,
        Err(err) => exit_config_error(err),
    };
    (path, config)
}

fn exit_config_error(err: config::ConfigError) -> ! {
    eprintln!("config error: {err}");
    std::process::exit(1);
}

fn usage() -> ! {
    eprintln!(
        "usage:
  freebooterctl config-init [path]
  freebooterctl config-show
  freebooterctl config-add-app <app-id>
  freebooterctl steam-probe
  freebooterctl lua-once <lua-file> [steam-dir]
  freebooterctl verify-event-log <jsonl>
  freebooterctl hubcap-once <app-id> <lua-dir> <steam-dir> [base-url]
  freebooterctl hubcap-configured [base-url]
  freebooterctl ryuu-once <app-id> <lua-dir> <steam-dir> [base-url]
  freebooterctl ryuu-configured [base-url]"
    );
    std::process::exit(2);
}
