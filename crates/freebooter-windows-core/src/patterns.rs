//! Runtime pattern resolution for `steamclient64.dll`.
//!
//! Embedded signatures cover the verified 2026-12-16 build and recent Beta
//! variants. If a local cache or the public `JYM34/steam-monitor` pattern
//! channel has a TOML keyed by the running DLL's SHA-256, its signatures are
//! preferred. Signatures are always scanned at runtime; RVAs are only used as
//! a tie-breaker for an exactly-matching DLL hash.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use freebooter_core::win64_patterns as wp;

pub struct ModuleImage {
    pub base: usize,
    pub size: usize,
    pub executable: Vec<(usize, usize)>,
}

impl ModuleImage {
    pub unsafe fn parse(base: usize) -> Option<Self> {
        if base == 0 {
            return None;
        }
        if read_u16(base) != 0x5a4d {
            return None;
        }
        let e_lfanew = read_u32(base + 0x3c) as usize;
        let pe = base.checked_add(e_lfanew)?;
        if read_u32(pe) != 0x0000_4550 {
            return None;
        }
        let coff = pe + 4;
        let num_sections = read_u16(coff + 2) as usize;
        let opt_size = read_u16(coff + 16) as usize;
        let optional = coff + 20;
        if read_u16(optional) != 0x20b {
            return None;
        }
        let size_of_image = read_u32(optional + 56) as usize;
        let sections = optional + opt_size;
        let mut executable = Vec::new();
        for i in 0..num_sections.min(256) {
            let sh = sections + i * 40;
            let virtual_size = read_u32(sh + 8) as usize;
            let virtual_address = read_u32(sh + 12) as usize;
            let raw_size = read_u32(sh + 16) as usize;
            let characteristics = read_u32(sh + 36);
            if characteristics & 0x2000_0000 == 0 {
                continue;
            }
            let len = virtual_size.max(raw_size);
            if len == 0 || virtual_address >= size_of_image {
                continue;
            }
            let start = base.checked_add(virtual_address)?;
            let clipped = len.min(size_of_image - virtual_address);
            executable.push((start, clipped));
        }
        if executable.is_empty() {
            return None;
        }
        Some(Self {
            base,
            size: size_of_image,
            executable,
        })
    }

    pub fn contains(&self, addr: usize) -> bool {
        addr >= self.base && addr < self.base.saturating_add(self.size)
    }

    pub unsafe fn find_matches(&self, signature: &str) -> Vec<usize> {
        let Some(pattern) = parse_signature(signature) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &(start, len) in &self.executable {
            if len < pattern.len() {
                continue;
            }
            let bytes = std::slice::from_raw_parts(start as *const u8, len);
            let mut pos = 0usize;
            while pos + pattern.len() <= bytes.len() {
                let Some(found) = scan_bytes(&bytes[pos..], &pattern) else {
                    break;
                };
                out.push(start + pos + found);
                pos += found + 1;
                if out.len() > 16 {
                    return out;
                }
            }
        }
        out
    }
}

unsafe fn read_u16(addr: usize) -> u16 {
    std::ptr::read_unaligned(addr as *const u16)
}

unsafe fn read_u32(addr: usize) -> u32 {
    std::ptr::read_unaligned(addr as *const u32)
}

pub fn parse_signature(signature: &str) -> Option<Vec<Option<u8>>> {
    signature
        .split_ascii_whitespace()
        .map(|token| {
            if token == "?" || token == "??" {
                Some(None)
            } else {
                u8::from_str_radix(token, 16).ok().map(Some)
            }
        })
        .collect()
}

fn scan_bytes(bytes: &[u8], pattern: &[Option<u8>]) -> Option<usize> {
    if pattern.is_empty() || bytes.len() < pattern.len() {
        return None;
    }
    bytes.windows(pattern.len()).position(|window| {
        window
            .iter()
            .zip(pattern)
            .all(|(actual, expected)| expected.is_none_or(|expected| *actual == expected))
    })
}

#[derive(Debug, Clone)]
pub struct OnlinePattern {
    pub name: String,
    pub rva: u32,
    pub sig: String,
}

#[derive(Default)]
pub struct PatternResolver {
    pub sha256: String,
    pub from_online: bool,
    pub online: HashMap<String, OnlinePattern>,
    pub messages: Vec<String>,
}

impl PatternResolver {
    pub fn load(steam_dir: &Path) -> Self {
        let dll = steam_dir.join("steamclient64.dll");
        let sha256 = sha256_file(&dll).unwrap_or_default();
        let mut out = Self {
            sha256: sha256.clone(),
            ..Default::default()
        };
        if sha256.is_empty() {
            out.messages
                .push("could not hash steamclient64.dll".to_string());
            return out;
        }
        let cache = freebooter_core::config::pattern_cache_dir()
            .ok()
            .map(|dir| dir.join(format!("{sha256}.toml")));
        if let Some(path) = cache.as_ref() {
            if let Ok(text) = std::fs::read_to_string(path) {
                if out.parse_toml(&text) {
                    out.from_online = true;
                    out.messages
                        .push(format!("loaded cached pattern TOML: {}", path.display()));
                    return out;
                }
            }
        }
        if std::env::var("FREEBOOTER_ONLINE_PATTERNS").as_deref() == Ok("0") {
            return out;
        }
        match download_pattern_toml(&sha256) {
            Some(text) if out.parse_toml(&text) => {
                out.from_online = true;
                if let Some(path) = cache.as_ref() {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(path, text.as_bytes());
                }
                out.messages
                    .push("downloaded pattern TOML from steam-monitor channel".to_string());
            }
            Some(_) => out
                .messages
                .push("downloaded pattern TOML was empty or malformed".to_string()),
            None => out
                .messages
                .push("no online pattern TOML available; using embedded signatures".to_string()),
        }
        out
    }

    fn parse_toml(&mut self, text: &str) -> bool {
        let mut current: HashMap<String, String> = HashMap::new();
        let mut sections: Vec<HashMap<String, String>> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                if !current.is_empty() {
                    sections.push(std::mem::take(&mut current));
                }
                continue;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            let key = key.trim().to_string();
            let value = value.trim().trim_matches('"').trim().to_string();
            current.insert(key, value);
        }
        if !current.is_empty() {
            sections.push(current);
        }
        for section in sections {
            let Some(name) = section.get("name").cloned() else {
                continue;
            };
            let Some(sig) = section.get("sig").cloned() else {
                continue;
            };
            let rva = section
                .get("rva")
                .and_then(|v| v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")))
                .and_then(|v| u32::from_str_radix(v, 16).ok())
                .unwrap_or(0);
            self.online
                .insert(name.clone(), OnlinePattern { name, rva, sig });
        }
        !self.online.is_empty()
    }

    pub fn resolve(
        &self,
        module: &ModuleImage,
        names: &[&str],
        primary: &wp::Win64Pattern,
        alt: Option<&wp::Win64Pattern>,
    ) -> Option<usize> {
        let verified_hash = self.sha256 == wp::VERIFIED_STEAMCLIENT64_SHA256;
        for name in names {
            if let Some(online) = self.online.get(*name) {
                if let Some(addr) = self.scan_unique_or_rva(
                    module,
                    &online.sig,
                    verified_hash.then_some(online.rva).filter(|rva| *rva != 0),
                ) {
                    return Some(addr);
                }
            }
        }
        if let Some(addr) = self.scan_unique_or_rva(
            module,
            primary.pattern,
            verified_hash.then_some(primary.rva),
        ) {
            return Some(addr);
        }
        if let Some(alt) = alt {
            if let Some(addr) =
                self.scan_unique_or_rva(module, alt.pattern, verified_hash.then_some(alt.rva))
            {
                return Some(addr);
            }
        }
        None
    }

    fn scan_unique_or_rva(
        &self,
        module: &ModuleImage,
        signature: &str,
        preferred_rva: Option<u32>,
    ) -> Option<usize> {
        let matches = unsafe { module.find_matches(signature) };
        if matches.len() == 1 {
            return Some(matches[0]);
        }
        if let Some(rva) = preferred_rva {
            let expected = module.base.checked_add(rva as usize)?;
            if matches.contains(&expected) {
                return Some(expected);
            }
        }
        None
    }
}

fn download_pattern_toml(sha256: &str) -> Option<String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(4))
        .connect_timeout(Duration::from_secs(2))
        .user_agent("VigilanteLauncher/1.3")
        .build()
        .ok()?;
    let urls = [
        format!("https://raw.githubusercontent.com/JYM34/steam-monitor/pattern/steamclient/{sha256}.toml"),
        format!("https://raw.githubusercontent.com/OpenSteam001/steam-monitor/pattern/steamclient/{sha256}.toml"),
    ];
    for url in urls {
        if let Ok(resp) = client.get(&url).send() {
            if resp.status().is_success() {
                if let Ok(text) = resp.text() {
                    if !text.trim().is_empty() {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).ok()?;
    let digest = Sha256::digest(&bytes);
    Some(hex::encode(digest))
}

#[allow(dead_code)]
pub fn candidate_cache_paths(sha256: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = freebooter_core::config::pattern_cache_dir() {
        out.push(dir.join(format!("{sha256}.toml")));
    }
    out
}
