fn main() {
    println!("freebooter_preload_smoke_pid={}", std::process::id());
    if let Ok(ms) = std::env::var("FREEBOOTER_PRELOAD_SMOKE_SLEEP_MS")
        .unwrap_or_default()
        .parse::<u64>()
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}
