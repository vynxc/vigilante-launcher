//! Manifest request-code providers used by the `GetManifestRequestCode` hook.
//!
//! For unowned depots Steam's content servers deny the request-code lookup
//! (`Access Denied`). We resolve a code from public providers for the
//! manifest GID so Steam can download the manifest from its CDN.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const WUDRM_BASE: &str = "http://gmrc.wudrm.com/manifest";
const STEAMRUN_BASE: &str = "https://manifest.steam.run/api/manifest";

fn cache() -> &'static Mutex<HashMap<u64, u64>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, u64>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn cached(gid: u64) -> Option<u64> {
    cache().lock().ok().and_then(|c| c.get(&gid).copied())
}

pub fn fetch_request_code(gid: u64) -> Option<u64> {
    if gid == 0 {
        return None;
    }
    if let Some(code) = cached(gid) {
        return Some(code);
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .connect_timeout(Duration::from_secs(4))
        .build()
        .ok()?;
    for _ in 0..2 {
        if let Some(code) = fetch_wudrm(&client, gid) {
            if let Ok(mut c) = cache().lock() {
                c.insert(gid, code);
            }
            return Some(code);
        }
    }
    for _ in 0..2 {
        if let Some(code) = fetch_steamrun(&client, gid) {
            if let Ok(mut c) = cache().lock() {
                c.insert(gid, code);
            }
            return Some(code);
        }
    }
    None
}

fn fetch_wudrm(client: &reqwest::blocking::Client, gid: u64) -> Option<u64> {
    let url = format!("{WUDRM_BASE}/{gid}");
    let body = client
        .get(url)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .ok()?;
    let code: u64 = body.trim().parse().ok()?;
    (code != 0).then_some(code)
}

fn fetch_steamrun(client: &reqwest::blocking::Client, gid: u64) -> Option<u64> {
    let url = format!("{STEAMRUN_BASE}/{gid}");
    let body = client
        .get(url)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .ok()?;
    let code = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("content")
                .and_then(|c| c.as_str())
                .and_then(|s| s.parse::<u64>().ok())
        })
        .or_else(|| body.trim().parse::<u64>().ok())?;
    (code != 0).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_gid_has_no_code() {
        assert_eq!(fetch_request_code(0), None);
    }
}
