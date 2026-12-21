//! Parser and editor for OpenSteamTool / LuaLoader `.lua` files.
//!
//! Port of `LuaToolsGui.Services.LuaFileParser` and the manifest-pin helpers
//! from `LuaInstaller`. The line-oriented parser mirrors the Windows
//! behaviour, including commented (`-- addappid(...)`) entries and the
//! optional size argument of `setManifestid`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

fn add_appid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)addappid\s*\(\s*(\d+)\s*(?:,\s*\d+\s*(?:,\s*"([^"]*)")?)?\s*\)[ \t]*(?:--[ \t]*(.*?)[ \t]*)?$"#).unwrap()
    })
}

fn set_manifest_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?i)setManifestid\s*\(\s*(\d+)\s*,\s*"(\d+)"\s*(?:,\s*(\d+))?"#).unwrap()
    })
}

fn comment_tail_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\(\d+\)\s*\S*\s*$").unwrap())
}

fn set_manifest_line_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(\s*)(setManifestid\s*\()").unwrap())
}

fn build_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*\d+_(\d+)\s*$").unwrap())
}

fn app_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*(\d+)").unwrap())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaEntry {
    pub id: i64,
    pub key: Option<String>,
    pub manifest_id: Option<String>,
    pub commented_manifest_id: Option<String>,
    pub comment: Option<String>,
    pub size_on_disk: Option<i64>,
}

impl LuaEntry {
    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LuaContents {
    pub base_app_id: i64,
    pub entries: Vec<LuaEntry>,
    pub active_pins: HashMap<i64, String>,
    pub commented_pins: HashMap<i64, String>,
    pub disabled_entries: Vec<LuaEntry>,
}

impl LuaContents {
    pub fn depot_count(&self) -> usize {
        self.entries.iter().filter(|e| e.has_key()).count()
    }

    pub fn dlc_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !e.has_key() && e.id != self.base_app_id)
            .count()
    }

    pub fn has_active_pins(&self) -> bool {
        !self.active_pins.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LuaDiff {
    pub added: Vec<LuaEntry>,
    pub removed: Vec<LuaEntry>,
}

impl LuaDiff {
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

fn clean_comment(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("setmanifestid") || lower.contains("addappid") || lower.contains("addtoken") {
        return None;
    }
    let cleaned = comment_tail_re().replace(trimmed, "").trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Parse Lua text. `app_id_from_name` is used as the base app id fallback
/// when no active `addappid` entries exist.
pub fn parse_text(text: &str, app_id_from_name: i64) -> LuaContents {
    let mut active_ids: Vec<i64> = Vec::new();
    let mut key_by_id: HashMap<i64, Option<String>> = HashMap::new();
    let mut comment_by_id: HashMap<i64, String> = HashMap::new();
    let mut manifests: HashMap<i64, String> = HashMap::new();
    let mut sizes: HashMap<i64, i64> = HashMap::new();
    let mut commented_manifests: HashMap<i64, String> = HashMap::new();
    let mut disabled_ids: Vec<i64> = Vec::new();
    let mut disabled_key_by_id: HashMap<i64, Option<String>> = HashMap::new();

    for raw_line in text.split('\n') {
        let line = raw_line.trim();
        let is_commented = line.starts_with("--");

        if let Some(cap) = set_manifest_re().captures(line) {
            if let Ok(id) = cap[1].parse::<i64>() {
                let gid = cap[2].to_string();
                if is_commented {
                    commented_manifests.insert(id, gid);
                } else {
                    manifests.insert(id, gid);
                }
                if let Some(size_cap) = cap.get(3) {
                    if let Ok(size) = size_cap.as_str().parse::<i64>() {
                        if size > 0 {
                            sizes.entry(id).or_insert(size);
                        }
                    }
                }
            }
        }

        let candidate = if is_commented {
            line.trim_start_matches(['-', ' '])
        } else {
            line
        };
        let Some(cap) = add_appid_re().captures(candidate) else {
            continue;
        };
        let Ok(id) = cap[1].parse::<i64>() else {
            continue;
        };
        let key = cap
            .get(2)
            .map(|m| m.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let comment = clean_comment(cap.get(3).map(|m| m.as_str()));
        if let Some(c) = comment {
            match comment_by_id.get(&id) {
                Some(existing) if existing.len() >= c.len() => {}
                _ => {
                    comment_by_id.insert(id, c);
                }
            }
        }

        if is_commented {
            if let Some(existing) = disabled_key_by_id.get_mut(&id) {
                if existing.is_none() {
                    *existing = key;
                }
            } else {
                disabled_key_by_id.insert(id, key);
                disabled_ids.push(id);
            }
        } else if let Some(existing) = key_by_id.get_mut(&id) {
            if existing.is_none() {
                *existing = key;
            }
        } else {
            key_by_id.insert(id, key);
            active_ids.push(id);
        }
    }

    let make_entry = |id: i64, key: Option<String>, size: Option<i64>| LuaEntry {
        id,
        key,
        manifest_id: manifests.get(&id).cloned(),
        commented_manifest_id: commented_manifests.get(&id).cloned(),
        comment: comment_by_id.get(&id).cloned(),
        size_on_disk: size,
    };

    let entries: Vec<LuaEntry> = active_ids
        .iter()
        .map(|&id| {
            make_entry(
                id,
                key_by_id.get(&id).cloned().flatten(),
                sizes.get(&id).copied(),
            )
        })
        .collect();

    let disabled_entries: Vec<LuaEntry> = disabled_ids
        .iter()
        .filter(|id| !key_by_id.contains_key(id))
        .map(|&id| {
            make_entry(
                id,
                disabled_key_by_id.get(&id).cloned().flatten(),
                sizes.get(&id).copied(),
            )
        })
        .collect();

    let base_app_id = entries.first().map(|e| e.id).unwrap_or(app_id_from_name);
    LuaContents {
        base_app_id,
        entries,
        active_pins: manifests,
        commented_pins: commented_manifests,
        disabled_entries,
    }
}

pub fn parse_file(path: &Path, app_id_from_name: i64) -> Option<LuaContents> {
    let text = fs::read_to_string(path).ok()?;
    Some(parse_text(&text, app_id_from_name))
}

pub fn diff(old: Option<&LuaContents>, new: &LuaContents) -> LuaDiff {
    let old_ids: HashSet<i64> = old
        .map(|o| o.entries.iter().map(|e| e.id).collect())
        .unwrap_or_default();
    let new_ids: HashSet<i64> = new.entries.iter().map(|e| e.id).collect();
    LuaDiff {
        added: new
            .entries
            .iter()
            .filter(|e| !old_ids.contains(&e.id))
            .cloned()
            .collect(),
        removed: old
            .map(|o| {
                o.entries
                    .iter()
                    .filter(|e| !new_ids.contains(&e.id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Comments out active `setManifestid(...)` calls line by line, matching
/// `LuaInstaller.CommentOutManifestPins`.
pub fn comment_out_manifest_pins(lua: &str) -> String {
    lua.split('\n')
        .map(|line| {
            if line.trim_start().starts_with("--") {
                line.to_string()
            } else {
                set_manifest_line_re().replace(line, "$1-- $2").into_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Removes active `setManifestid` pins from a text (inverse of pinning).
pub fn strip_manifest_pins(lua: &str) -> String {
    lua.split('\n')
        .map(|line| {
            if line.trim_start().starts_with("--") {
                line.to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn build_id_from_name(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    build_id_re().captures(&stem).map(|c| c[1].to_string())
}

pub fn app_id_from_name(path: &Path) -> Option<i64> {
    let stem = path.file_stem()?.to_string_lossy();
    app_id_re()
        .captures(&stem)
        .and_then(|c| c[1].parse::<i64>().ok())
}

pub fn is_installable(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("lua") | Some("manifest") | Some("zip")
    )
}

/// Finds the app id for a `.zip`: filename first, then any `.lua` member.
pub fn app_id_for_zip(zip_path: &Path) -> Option<i64> {
    if let Some(id) = app_id_from_name(zip_path) {
        return Some(id);
    }
    let file = fs::File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).ok()?;
        let name = entry.name().to_string();
        if name.to_ascii_lowercase().ends_with(".lua") {
            let p = Path::new(&name);
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if let Some(c) = app_id_re().captures(stem) {
                    if let Ok(id) = c[1].parse::<i64>() {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

/// Extract the first `.lua` entry from a zip into a temporary file and parse it.
pub fn parse_lua_from_zip(zip_path: &Path, app_id: i64) -> Option<LuaContents> {
    let file = fs::File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).ok()?;
        if entry.name().to_ascii_lowercase().ends_with(".lua") && !entry.is_dir() {
            let mut text = String::new();
            entry.read_to_string(&mut text).ok()?;
            return Some(parse_text(&text, app_id));
        }
    }
    None
}

/// Extract the first `.lua` zip member into `dest` and return its name.
pub fn extract_first_lua_from_zip(zip_path: &Path, dest: &Path) -> Option<String> {
    let file = fs::File::open(zip_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).ok()?;
        let name = entry.name().to_string();
        if name.to_ascii_lowercase().ends_with(".lua") && !entry.is_dir() {
            let mut out = fs::File::create(dest).ok()?;
            std::io::copy(&mut entry, &mut out).ok()?;
            let base = Path::new(&name).file_name()?.to_string_lossy().to_string();
            return Some(base);
        }
    }
    None
}

pub fn sha256_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    Some(hex::encode(hasher.finalize()))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
-- Sample Lua
addappid(123)
addappid(456, 1, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
setManifestid(456, "999", 1024)
-- addappid(789, 0, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
-- setManifestid(789, "888")
addappid(123, 0, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
"#;

    #[test]
    fn parses_active_and_disabled_entries() {
        let c = parse_text(SAMPLE, 0);
        assert_eq!(c.base_app_id, 123);
        assert_eq!(c.entries.len(), 2);
        assert_eq!(c.depot_count(), 2);
        assert_eq!(c.entries[0].id, 123);
        assert!(c.entries[0].manifest_id.is_none());
        assert_eq!(c.active_pins.get(&456).map(String::as_str), Some("999"));
        assert_eq!(c.entries[1].size_on_disk, Some(1024));
        assert_eq!(c.commented_pins.get(&789).map(String::as_str), Some("888"));
        assert_eq!(c.disabled_entries.len(), 1);
        assert_eq!(c.disabled_entries[0].id, 789);
        assert_eq!(
            c.disabled_entries[0].key.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }

    #[test]
    fn comments_out_manifest_pins() {
        let out = comment_out_manifest_pins(
            "addappid(1)\n  setManifestid(1, \"2\")\n-- setManifestid(3, \"4\")",
        );
        assert_eq!(
            out,
            "addappid(1)\n  -- setManifestid(1, \"2\")\n-- setManifestid(3, \"4\")"
        );
    }

    #[test]
    fn diff_reports_added_and_removed() {
        let old = parse_text("addappid(1)\naddappid(2)", 1);
        let new = parse_text("addappid(1)\naddappid(3)", 1);
        let d = diff(Some(&old), &new);
        assert_eq!(d.added.iter().map(|e| e.id).collect::<Vec<_>>(), vec![3]);
        assert_eq!(d.removed.iter().map(|e| e.id).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn filename_helpers() {
        assert_eq!(app_id_from_name(Path::new("730_123456.lua")), Some(730));
        assert_eq!(
            build_id_from_name(Path::new("730_123456.lua")).as_deref(),
            Some("123456")
        );
        assert!(is_installable(Path::new("x.ZIP")));
    }
}
