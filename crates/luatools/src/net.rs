//! Shared HTTP client with DNS mode support.
//!
//! Port of `AppHttp` + `DohResolver`: `Auto` uses the system resolver first
//! and falls back to Cloudflare DoH (`https://1.1.1.1/dns-query`) on failure,
//! `Always` prefers DoH, and `Never` uses system DNS only.

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;

use crate::settings::SettingsService;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const DOH_ENDPOINT: &str = "https://1.1.1.1/dns-query";

#[derive(Clone)]
pub struct DohDnsResolver {
    settings: SettingsService,
    http: reqwest::Client,
    cache: Arc<Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>>,
}

impl DohDnsResolver {
    pub fn new(settings: SettingsService) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .expect("DoH client");
        Self {
            settings,
            http,
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

fn should_bypass(host: &str) -> bool {
    if host.is_empty() {
        return true;
    }
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let lower = host.to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".local")
        || lower.ends_with(".localhost")
        || !host.contains('.')
}

fn box_err(msg: impl Into<String>) -> BoxError {
    Box::new(std::io::Error::new(std::io::ErrorKind::Other, msg.into()))
}

async fn resolve_system(host: &str) -> Vec<IpAddr> {
    match tokio::net::lookup_host((host, 0)).await {
        Ok(iter) => {
            let mut out: Vec<IpAddr> = Vec::new();
            for addr in iter {
                if !out.contains(&addr.ip()) {
                    out.push(addr.ip());
                }
            }
            out
        }
        Err(_) => Vec::new(),
    }
}

async fn resolve_doh(
    http: &reqwest::Client,
    cache: &Arc<Mutex<HashMap<String, (Vec<IpAddr>, Instant)>>>,
    host: &str,
) -> Vec<IpAddr> {
    if let Ok(cache) = cache.lock() {
        if let Some((ips, expires)) = cache.get(host) {
            if Instant::now() < *expires {
                return ips.clone();
            }
        }
    }
    let url = format!(
        "{}?name={}&type=A",
        DOH_ENDPOINT,
        percent_encoding::utf8_percent_encode(host, percent_encoding::NON_ALPHANUMERIC)
    );
    let res = match http
        .get(url)
        .header("Accept", "application/dns-json")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Ok(root) = res.json::<Value>().await else {
        return Vec::new();
    };
    if root.get("Status").and_then(|v| v.as_i64()) != Some(0) {
        return Vec::new();
    }
    let Some(answers) = root.get("Answer").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut ips = Vec::new();
    let mut min_ttl = i64::MAX;
    for ans in answers {
        let kind = ans.get("type").and_then(|v| v.as_i64()).unwrap_or(0);
        if kind != 1 && kind != 28 {
            continue;
        }
        let Some(data) = ans.get("data").and_then(|v| v.as_str()) else {
            continue;
        };
        let Ok(ip) = data.parse::<IpAddr>() else {
            continue;
        };
        if !ips.contains(&ip) {
            ips.push(ip);
        }
        if let Some(ttl) = ans.get("TTL").and_then(|v| v.as_i64()) {
            if ttl < min_ttl {
                min_ttl = ttl;
            }
        }
    }
    if ips.is_empty() {
        return Vec::new();
    }
    let ttl = if min_ttl == i64::MAX {
        0
    } else {
        min_ttl.max(0)
    };
    let ttl = Duration::from_secs(ttl.clamp(30, 300) as u64);
    if let Ok(mut cache) = cache.lock() {
        cache.insert(host.to_string(), (ips.clone(), Instant::now() + ttl));
    }
    ips
}

impl Resolve for DohDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let settings = self.settings.clone();
        let http = self.http.clone();
        let cache = self.cache.clone();
        let fut: Pin<Box<dyn Future<Output = Result<Addrs, BoxError>> + Send>> =
            Box::pin(async move {
                if should_bypass(&host) {
                    let ips = resolve_system(&host).await;
                    let addrs: Vec<SocketAddr> =
                        ips.into_iter().map(|ip| SocketAddr::new(ip, 0)).collect();
                    return Ok(Box::new(addrs.into_iter()) as Addrs);
                }
                let mode = settings.dns_mode();
                let ips: Vec<IpAddr> = match mode.as_str() {
                    "Never" => resolve_system(&host).await,
                    "Always" => {
                        let doh = resolve_doh(&http, &cache, &host).await;
                        if doh.is_empty() {
                            resolve_system(&host).await
                        } else {
                            doh
                        }
                    }
                    _ => {
                        let system = resolve_system(&host).await;
                        if system.is_empty() {
                            resolve_doh(&http, &cache, &host).await
                        } else {
                            system
                        }
                    }
                };
                if ips.is_empty() {
                    return Err(box_err(format!("could not resolve {host}")));
                }
                let addrs: Vec<SocketAddr> =
                    ips.into_iter().map(|ip| SocketAddr::new(ip, 0)).collect();
                Ok(Box::new(addrs.into_iter()) as Addrs)
            });
        fut
    }
}

pub fn build_client(settings: Option<&SettingsService>, timeout: Duration) -> reqwest::Client {
    let mut builder = reqwest::Client::builder().timeout(timeout);
    if let Some(settings) = settings {
        builder = builder.dns_resolver(Arc::new(DohDnsResolver::new(settings.clone())));
    }
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

pub fn client_with_defaults(timeout: Duration) -> reqwest::Client {
    build_client(None, timeout)
}
