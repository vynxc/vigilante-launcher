use std::io::Read;
use std::path::Path;

use reqwest::blocking::Client;
use thiserror::Error;

use crate::lua::{parse_lua_update, LuaError};
use crate::RuntimeIndex;

pub const HUBCAP_BASE_URL: &str = "https://hubcapmanifest.com/api/v1";
pub const RYUU_BASE_URL: &str = "https://generator.ryuu.lol";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestBundleEntry {
    pub name: String,
    pub data: Vec<u8>,
}

pub trait HubcapClient {
    fn fetch_lua(&self, app_id: u32) -> Result<String, HubcapError>;
    fn fetch_manifest_bundle(&self, app_id: u32) -> Result<Vec<ManifestBundleEntry>, HubcapError>;
}

pub trait RyuuClient {
    fn fetch_bundle(&self, app_id: u32) -> Result<Vec<ProviderBundleEntry>, HubcapError>;
}

#[derive(Debug, Clone)]
pub struct ReqwestHubcapClient {
    client: Client,
    base_url: String,
    api_key: String,
}

impl ReqwestHubcapClient {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            client: Client::new(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
        }
    }

    pub fn lua_url(&self, app_id: u32) -> String {
        format!("{}/lua/{app_id}", self.base_url)
    }

    pub fn manifest_url(&self, app_id: u32) -> String {
        format!("{}/manifest/{app_id}", self.base_url)
    }

    fn get_bytes(&self, url: String) -> Result<Vec<u8>, HubcapError> {
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.api_key)
            .send()
            .map_err(HubcapError::Http)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(HubcapError::NotFound);
        }
        let response = response.error_for_status().map_err(HubcapError::Http)?;
        response
            .bytes()
            .map(|bytes| bytes.to_vec())
            .map_err(HubcapError::Http)
    }
}

impl HubcapClient for ReqwestHubcapClient {
    fn fetch_lua(&self, app_id: u32) -> Result<String, HubcapError> {
        let bytes = self.get_bytes(self.lua_url(app_id))?;
        String::from_utf8(bytes).map_err(|_| HubcapError::InvalidUtf8)
    }

    fn fetch_manifest_bundle(&self, app_id: u32) -> Result<Vec<ManifestBundleEntry>, HubcapError> {
        let bytes = self.get_bytes(self.manifest_url(app_id))?;
        if bytes.is_empty() {
            return Err(HubcapError::NotFound);
        }
        parse_manifest_zip(&bytes)
    }
}

#[derive(Debug, Clone)]
pub struct ReqwestRyuuClient {
    client: Client,
    base_url: String,
    api_key: String,
}

impl ReqwestRyuuClient {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            client: Client::new(),
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
        }
    }

    pub fn secure_download_url(&self) -> String {
        format!("{}/secure_download", self.base_url)
    }
}

impl RyuuClient for ReqwestRyuuClient {
    fn fetch_bundle(&self, app_id: u32) -> Result<Vec<ProviderBundleEntry>, HubcapError> {
        let response = self
            .client
            .get(self.secure_download_url())
            .query(&[
                ("appid", app_id.to_string()),
                ("auth_code", self.api_key.clone()),
            ])
            .send()
            .map_err(HubcapError::Http)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(HubcapError::NotFound);
        }
        let response = response.error_for_status().map_err(HubcapError::Http)?;
        let bytes = response.bytes().map_err(HubcapError::Http)?;
        if bytes.is_empty() {
            return Err(HubcapError::NotFound);
        }
        parse_provider_zip(&bytes)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubcapIngestReport {
    pub app_id: u32,
    pub wrote_lua: bool,
    pub manifests_written: usize,
    pub unsafe_entries_ignored: usize,
    pub runtime_items: u64,
    pub manifest_error: Option<String>,
}

#[derive(Debug, Error)]
pub enum HubcapError {
    #[error("hubcap item not found")]
    NotFound,
    #[error("hubcap returned invalid utf-8")]
    InvalidUtf8,
    #[error("hubcap bundle is invalid: {0}")]
    InvalidBundle(&'static str),
    #[error("hubcap http error: {0}")]
    Http(reqwest::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("lua parse error: {0}")]
    Lua(#[from] LuaError),
}

pub struct HubcapManifestProvider<C> {
    client: C,
}

impl<C> HubcapManifestProvider<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }
}

impl<C: HubcapClient> HubcapManifestProvider<C> {
    pub fn ingest_app(
        &self,
        index: &RuntimeIndex,
        app_id: u32,
        lua_dir: &Path,
        steam_dir: &Path,
    ) -> Result<HubcapIngestReport, HubcapError> {
        let lua_text = self.client.fetch_lua(app_id)?;
        ingest_lua_and_manifests(
            index,
            app_id,
            lua_dir,
            steam_dir,
            "hubcapmanifest",
            lua_text,
            self.client.fetch_manifest_bundle(app_id),
        )
    }
}

pub struct RyuuManifestProvider<C> {
    client: C,
}

impl<C> RyuuManifestProvider<C> {
    pub fn new(client: C) -> Self {
        Self { client }
    }
}

impl<C: RyuuClient> RyuuManifestProvider<C> {
    pub fn ingest_app(
        &self,
        index: &RuntimeIndex,
        app_id: u32,
        lua_dir: &Path,
        steam_dir: &Path,
    ) -> Result<HubcapIngestReport, HubcapError> {
        let entries = self.client.fetch_bundle(app_id)?;
        let lua_entry = select_lua_entry(app_id, &entries).ok_or(HubcapError::InvalidBundle(
            "provider bundle does not contain a lua file",
        ))?;
        let lua_text =
            String::from_utf8(lua_entry.data.clone()).map_err(|_| HubcapError::InvalidUtf8)?;
        let manifest_entries = entries
            .into_iter()
            .filter(|entry| provider_leaf_name_with_ext(&entry.name, ".manifest").is_some())
            .map(|entry| ManifestBundleEntry {
                name: entry.name,
                data: entry.data,
            })
            .collect();

        ingest_lua_and_manifests(
            index,
            app_id,
            lua_dir,
            steam_dir,
            "ryuu",
            lua_text,
            Ok(manifest_entries),
        )
    }
}

fn ingest_lua_and_manifests(
    index: &RuntimeIndex,
    app_id: u32,
    lua_dir: &Path,
    steam_dir: &Path,
    source: &str,
    lua_text: String,
    manifest_entries: Result<Vec<ManifestBundleEntry>, HubcapError>,
) -> Result<HubcapIngestReport, HubcapError> {
    if lua_text.trim().is_empty() {
        return Err(HubcapError::NotFound);
    }

    let depotcache_dir = steam_dir.join("depotcache");
    std::fs::create_dir_all(lua_dir)?;
    std::fs::create_dir_all(&depotcache_dir)?;

    let lua_path = lua_dir.join(format!("{app_id}.lua"));
    let wrote_lua = write_if_missing(&lua_path, lua_text.as_bytes())?;

    let mut manifests_written = 0usize;
    let mut unsafe_entries_ignored = 0usize;
    let mut manifest_error = None;
    match manifest_entries {
        Ok(entries) => {
            let report = write_manifest_entries(&depotcache_dir, entries)?;
            manifests_written = report.written;
            unsafe_entries_ignored = report.ignored;
        }
        Err(err) => {
            manifest_error = Some(err.to_string());
        }
    }

    let update = parse_lua_update(&lua_text, Some(steam_dir))?;
    let runtime_items = update.app_unlocks.len() as u64
        + update.depot_keys.len() as u64
        + update.manifest_pins.len() as u64
        + update.pics_tokens.len() as u64;
    index.replace_source(format!("{source}:{app_id}"), update);

    Ok(HubcapIngestReport {
        app_id,
        wrote_lua,
        manifests_written,
        unsafe_entries_ignored,
        runtime_items,
        manifest_error,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WriteManifestReport {
    written: usize,
    ignored: usize,
}

fn write_manifest_entries(
    depotcache_dir: &Path,
    entries: Vec<ManifestBundleEntry>,
) -> Result<WriteManifestReport, HubcapError> {
    let mut report = WriteManifestReport {
        written: 0,
        ignored: 0,
    };

    for entry in entries {
        let Some(leaf) = safe_bundle_leaf_name(&entry.name) else {
            report.ignored += 1;
            continue;
        };
        let path = depotcache_dir.join(&leaf);
        if write_if_missing(&path, &entry.data)? {
            report.written += 1;
        }
    }

    Ok(report)
}

fn safe_bundle_leaf_name(name: &str) -> Option<String> {
    provider_leaf_name_with_ext(name, ".manifest")
}

fn parse_manifest_zip(body: &[u8]) -> Result<Vec<ManifestBundleEntry>, HubcapError> {
    Ok(parse_provider_zip(body)?
        .into_iter()
        .filter(|entry| safe_bundle_leaf_name(&entry.name).is_some())
        .map(|entry| ManifestBundleEntry {
            name: entry.name,
            data: entry.data,
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderBundleEntry {
    pub name: String,
    pub data: Vec<u8>,
}

fn select_lua_entry(app_id: u32, entries: &[ProviderBundleEntry]) -> Option<&ProviderBundleEntry> {
    let app_lua = format!("{app_id}.lua");
    entries
        .iter()
        .find(|entry| {
            provider_leaf_name_with_ext(&entry.name, ".lua")
                .is_some_and(|leaf| leaf.eq_ignore_ascii_case(&app_lua))
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| provider_leaf_name_with_ext(&entry.name, ".lua").is_some())
        })
}

fn provider_leaf_name_with_ext(name: &str, extension: &str) -> Option<String> {
    let normalized = name.replace('\\', "/");
    let leaf = normalized.rsplit('/').next()?;
    if leaf.len() > extension.len()
        && leaf[leaf.len() - extension.len()..].eq_ignore_ascii_case(extension)
    {
        Some(leaf.to_string())
    } else {
        None
    }
}

fn parse_provider_zip(body: &[u8]) -> Result<Vec<ProviderBundleEntry>, HubcapError> {
    const LFH_MAGIC: u32 = 0x0403_4b50;
    const LFH_MIN: usize = 30;

    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + LFH_MIN <= body.len() {
        if rd32(&body[offset..]) != LFH_MAGIC {
            break;
        }

        let method = rd16(&body[offset + 8..]);
        let comp_size = rd32(&body[offset + 18..]) as usize;
        let uncomp_size = rd32(&body[offset + 22..]) as usize;
        let name_len = rd16(&body[offset + 26..]) as usize;
        let extra_len = rd16(&body[offset + 28..]) as usize;
        let Some(header_end) = offset
            .checked_add(LFH_MIN)
            .and_then(|value| value.checked_add(name_len))
            .and_then(|value| value.checked_add(extra_len))
        else {
            return Err(HubcapError::InvalidBundle("zip header overflow"));
        };
        let Some(data_end) = header_end.checked_add(comp_size) else {
            return Err(HubcapError::InvalidBundle("zip data overflow"));
        };
        if data_end > body.len() {
            return Err(HubcapError::InvalidBundle("truncated local file"));
        }

        let name = String::from_utf8_lossy(&body[offset + LFH_MIN..offset + LFH_MIN + name_len])
            .into_owned();
        let raw = &body[header_end..data_end];
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(raw);
                let mut inflated = Vec::with_capacity(uncomp_size);
                decoder.read_to_end(&mut inflated)?;
                inflated
            }
            _ => {
                offset = data_end;
                continue;
            }
        };

        if provider_leaf_name_with_ext(&name, ".manifest").is_some()
            || provider_leaf_name_with_ext(&name, ".lua").is_some()
        {
            out.push(ProviderBundleEntry { name, data });
        }
        offset = data_end;
    }

    Ok(out)
}

fn rd16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]])
}

fn rd32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn write_if_missing(path: &Path, bytes: &[u8]) -> Result<bool, HubcapError> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::io::Write;

    use tempfile::tempdir;

    use crate::manifest::synthetic_manifest_with_mapping_sizes;

    use super::*;

    #[derive(Clone)]
    enum FakeBundle {
        Entries(Vec<ManifestBundleEntry>),
        NotFound,
    }

    #[derive(Default)]
    struct FakeHubcapClient {
        lua: String,
        bundles: VecDeque<FakeBundle>,
    }

    #[derive(Default)]
    struct FakeRyuuClient {
        entries: Vec<ProviderBundleEntry>,
    }

    impl HubcapClient for FakeHubcapClient {
        fn fetch_lua(&self, _app_id: u32) -> Result<String, HubcapError> {
            Ok(self.lua.clone())
        }

        fn fetch_manifest_bundle(
            &self,
            _app_id: u32,
        ) -> Result<Vec<ManifestBundleEntry>, HubcapError> {
            match self
                .bundles
                .front()
                .cloned()
                .unwrap_or(FakeBundle::NotFound)
            {
                FakeBundle::Entries(entries) => Ok(entries),
                FakeBundle::NotFound => Err(HubcapError::NotFound),
            }
        }
    }

    impl RyuuClient for FakeRyuuClient {
        fn fetch_bundle(&self, _app_id: u32) -> Result<Vec<ProviderBundleEntry>, HubcapError> {
            Ok(self.entries.clone())
        }
    }

    #[test]
    fn reqwest_client_builds_expected_urls() {
        let client = ReqwestHubcapClient::new("https://hubcap.example/api/", "secret");

        assert_eq!(client.lua_url(480), "https://hubcap.example/api/lua/480");
        assert_eq!(
            client.manifest_url(480),
            "https://hubcap.example/api/manifest/480"
        );
    }

    #[test]
    fn ryuu_client_builds_expected_download_url_without_key() {
        let client = ReqwestRyuuClient::new("https://ryuu.example/", "secret");

        assert_eq!(
            client.secure_download_url(),
            "https://ryuu.example/secure_download"
        );
    }

    #[test]
    fn zip_parser_keeps_manifest_entries_from_stored_and_deflated_files() {
        let mut zip = Vec::new();
        zip.extend(local_zip_entry("depotcache/100_123.manifest", 0, b"stored"));
        zip.extend(local_zip_entry("notes.txt", 0, b"ignore"));
        zip.extend(local_zip_entry(
            "Steam\\config\\depotcache\\101_456.MANIFEST",
            8,
            b"deflated",
        ));

        let entries = parse_manifest_zip(&zip).unwrap();

        assert_eq!(
            entries,
            vec![
                ManifestBundleEntry {
                    name: "depotcache/100_123.manifest".to_string(),
                    data: b"stored".to_vec(),
                },
                ManifestBundleEntry {
                    name: "Steam\\config\\depotcache\\101_456.MANIFEST".to_string(),
                    data: b"deflated".to_vec(),
                },
            ]
        );
    }

    #[test]
    fn provider_zip_parser_keeps_lua_and_manifest_entries() {
        let mut zip = Vec::new();
        zip.extend(local_zip_entry("480.lua", 0, b"addappid(480)\n"));
        zip.extend(local_zip_entry("depotcache/100_123.manifest", 0, b"stored"));
        zip.extend(local_zip_entry("notes.txt", 0, b"ignore"));

        let entries = parse_provider_zip(&zip).unwrap();

        assert_eq!(
            entries,
            vec![
                ProviderBundleEntry {
                    name: "480.lua".to_string(),
                    data: b"addappid(480)\n".to_vec(),
                },
                ProviderBundleEntry {
                    name: "depotcache/100_123.manifest".to_string(),
                    data: b"stored".to_vec(),
                },
            ]
        );
    }

    #[test]
    fn zip_parser_rejects_truncated_local_file() {
        let mut zip = local_zip_entry("100_123.manifest", 0, b"stored");
        zip.truncate(zip.len() - 2);

        assert!(matches!(
            parse_manifest_zip(&zip),
            Err(HubcapError::InvalidBundle("truncated local file"))
        ));
    }

    #[test]
    fn ingest_writes_lua_manifest_leaf_and_runtime_source() {
        let root = tempdir().unwrap();
        let lua_dir = root.path().join("lua");
        let steam_dir = root.path().join("steam");
        let manifest = synthetic_manifest_with_mapping_sizes(&[40, 2]);
        let client = FakeHubcapClient {
            lua: "addappid(480)\nsetManifestid(100, \"12345\", 0)\n".to_string(),
            bundles: VecDeque::from([FakeBundle::Entries(vec![
                ManifestBundleEntry {
                    name: "depotcache/100_12345.manifest".to_string(),
                    data: manifest,
                },
                ManifestBundleEntry {
                    name: "../bad.txt".to_string(),
                    data: vec![1],
                },
            ])]),
        };
        let provider = HubcapManifestProvider::new(client);
        let index = RuntimeIndex::new();

        let report = provider
            .ingest_app(&index, 480, &lua_dir, &steam_dir)
            .unwrap();

        assert!(report.wrote_lua);
        assert_eq!(report.manifests_written, 1);
        assert_eq!(report.unsafe_entries_ignored, 1);
        assert!(lua_dir.join("480.lua").exists());
        assert!(steam_dir
            .join("depotcache")
            .join("100_12345.manifest")
            .exists());
        assert!(index.is_app_unlocked(480));
        assert_eq!(index.manifest_pin(100), Some(12345));
        assert_eq!(index.manifest_size(100), Some(42));
    }

    #[test]
    fn existing_lua_is_not_overwritten_and_manifest_failure_is_nonfatal() {
        let root = tempdir().unwrap();
        let lua_dir = root.path().join("lua");
        let steam_dir = root.path().join("steam");
        std::fs::create_dir_all(&lua_dir).unwrap();
        std::fs::write(lua_dir.join("480.lua"), "local = true\n").unwrap();
        let client = FakeHubcapClient {
            lua: "addappid(480)\nsetManifestid(100, \"12345\", 789)\n".to_string(),
            bundles: VecDeque::from([FakeBundle::NotFound]),
        };
        let provider = HubcapManifestProvider::new(client);
        let index = RuntimeIndex::new();

        let report = provider
            .ingest_app(&index, 480, &lua_dir, &steam_dir)
            .unwrap();

        assert!(!report.wrote_lua);
        assert!(report.manifest_error.is_some());
        assert_eq!(
            std::fs::read_to_string(lua_dir.join("480.lua")).unwrap(),
            "local = true\n"
        );
        assert_eq!(index.manifest_size(100), Some(789));
    }

    #[test]
    fn ryuu_ingest_uses_single_bundle_lua_and_manifest_entries() {
        let root = tempdir().unwrap();
        let lua_dir = root.path().join("lua");
        let steam_dir = root.path().join("steam");
        let manifest = synthetic_manifest_with_mapping_sizes(&[10, 5]);
        let client = FakeRyuuClient {
            entries: vec![
                ProviderBundleEntry {
                    name: "nested/480.lua".to_string(),
                    data: b"addappid(480)\nsetManifestid(100, \"12345\", 0)\n".to_vec(),
                },
                ProviderBundleEntry {
                    name: "depotcache/100_12345.manifest".to_string(),
                    data: manifest,
                },
            ],
        };
        let provider = RyuuManifestProvider::new(client);
        let index = RuntimeIndex::new();

        let report = provider
            .ingest_app(&index, 480, &lua_dir, &steam_dir)
            .unwrap();

        assert!(report.wrote_lua);
        assert_eq!(report.manifests_written, 1);
        assert_eq!(report.runtime_items, 3);
        assert!(lua_dir.join("480.lua").exists());
        assert!(steam_dir
            .join("depotcache")
            .join("100_12345.manifest")
            .exists());
        assert!(index.is_app_unlocked(480));
        assert_eq!(index.manifest_pin(100), Some(12345));
        assert_eq!(index.manifest_size(100), Some(15));
    }

    fn local_zip_entry(name: &str, method: u16, data: &[u8]) -> Vec<u8> {
        let compressed = match method {
            0 => data.to_vec(),
            8 => {
                let mut encoder =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap()
            }
            _ => unreachable!("test helper only supports stored and deflate"),
        };
        let mut out = Vec::new();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&compressed);
        out
    }
}
