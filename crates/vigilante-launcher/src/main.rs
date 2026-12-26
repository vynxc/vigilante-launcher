fn main() {
    let args: Vec<String> = std::env::args().collect();
    let protocol_only = args
        .get(1)
        .map(|a| a.to_ascii_lowercase().starts_with("vigilante-launcher://"))
        .unwrap_or(false);
    if args.len() > 1 && !protocol_only {
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                eprintln!("failed to start runtime: {e}");
                std::process::exit(1);
            }
        };
        let code = rt.block_on(vigilante_launcher::cli::run(args));
        std::process::exit(code);
    }
    let startup_url = args
        .iter()
        .find(|a| a.to_ascii_lowercase().starts_with("vigilante-launcher://"))
        .cloned();
    if let Err(e) = vigilante_launcher::ui::run(startup_url) {
        eprintln!("vigilante-launcher: {e}");
        std::process::exit(1);
    }
}
