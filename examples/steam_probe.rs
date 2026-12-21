fn main() {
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
