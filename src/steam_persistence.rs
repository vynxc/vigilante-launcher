use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;

use crate::RuntimeIndex;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersistenceReport {
    pub depot_keys_added: u32,
    pub depot_keys_updated: u32,
    pub compat_added: u32,
    pub compat_updated: u32,
    pub platform_added: u32,
    pub platform_updated: u32,
}

impl PersistenceReport {
    pub fn changed(&self) -> bool {
        self.depot_keys_added
            + self.depot_keys_updated
            + self.compat_added
            + self.compat_updated
            + self.platform_added
            + self.platform_updated
            > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdfMerge {
    pub text: String,
    pub added: u32,
    pub updated: u32,
}

pub fn persist_runtime_state(
    index: &RuntimeIndex,
    steam_dir: &Path,
) -> io::Result<PersistenceReport> {
    persist_state(
        steam_dir,
        &index.managed_app_ids(),
        &index.snapshot_depot_keys(),
    )
}

pub fn persist_state(
    steam_dir: &Path,
    app_ids: &[u32],
    depot_keys: &HashMap<u32, Vec<u8>>,
) -> io::Result<PersistenceReport> {
    let mut report = PersistenceReport::default();

    #[cfg(windows)]
    if !depot_keys.is_empty() {
        for (depot_id, key) in depot_keys {
            if key.len() != 32 {
                continue;
            }
            let before = crate::windows_support::read_depot_key(*depot_id);
            if before.as_deref() == Some(key.as_slice()) {
                continue;
            }
            match crate::windows_support::write_depot_key(*depot_id, key) {
                Ok(()) => {
                    if before.is_some() {
                        report.depot_keys_updated += 1;
                    } else {
                        report.depot_keys_added += 1;
                    }
                }
                Err(_) => {}
            }
        }
    }

    let config_path = steam_dir.join("config/config.vdf");
    if config_path.is_file() {
        let mut text = std::fs::read_to_string(&config_path)?;
        if !depot_keys.is_empty() {
            if let Ok(merged) = merge_depot_keys(&text, depot_keys) {
                if merged.text != text {
                    text = merged.text;
                    report.depot_keys_added = merged.added;
                    report.depot_keys_updated = merged.updated;
                }
            }
        }

        if report.depot_keys_added
            + report.depot_keys_updated
            + report.compat_added
            + report.compat_updated
            > 0
        {
            atomic_write(&config_path, text.as_bytes())?;
        }
    }

    let app_ids = dedup_ids(app_ids);
    if app_ids.is_empty() || cfg!(windows) {
        return Ok(report);
    }

    let userdata = steam_dir.join("userdata");
    if userdata.is_dir() {
        for entry in std::fs::read_dir(userdata)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path().join("config/compat.vdf");
            let merged = if path.exists() {
                let original = std::fs::read_to_string(&path)?;
                let merged = merge_platform_overrides(&original, &app_ids);
                if merged.text == original {
                    continue;
                }
                merged
            } else {
                merge_platform_overrides("", &app_ids)
            };
            if merged.added == 0 && merged.updated == 0 {
                continue;
            }
            atomic_write(&path, merged.text.as_bytes())?;
            report.platform_added += merged.added;
            report.platform_updated += merged.updated;
        }
    }

    Ok(report)
}

pub fn merge_depot_keys(
    text: &str,
    keys: &HashMap<u32, Vec<u8>>,
) -> Result<VdfMerge, &'static str> {
    let mut working = match find_block(text, "depots") {
        Some(_) => text.to_string(),
        None => {
            let (_, steam_close) = find_block(text, "Steam").ok_or("no Steam block")?;
            let mut new_text = text.to_string();
            new_text.insert_str(steam_close, "\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t}");
            new_text
        }
    };

    let mut added = 0u32;
    let mut updated = 0u32;
    let mut keys: Vec<_> = keys.iter().collect();
    keys.sort_by_key(|(depot_id, _)| **depot_id);
    for (depot_id, key) in keys {
        if key.len() != 32 {
            continue;
        }
        let hex_key = hex::encode(key);
        let (block_start, block_end) = find_block(&working, "depots").ok_or("no depots block")?;
        let id = depot_id.to_string();
        if let Some((entry_start, entry_end)) =
            find_block_in_range(&working, &id, block_start, block_end)
        {
            let entry = &working[entry_start..entry_end];
            if let Some((value_start, value_end)) = find_string_value(entry, "DecryptionKey") {
                let abs_start = entry_start + value_start;
                let abs_end = entry_start + value_end;
                if working[abs_start..abs_end] != hex_key {
                    working.replace_range(abs_start..abs_end, &hex_key);
                    updated += 1;
                }
                continue;
            }
            working.insert_str(
                entry_end,
                &format!("\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"{hex_key}\""),
            );
            added += 1;
            continue;
        }

        let (_, current_end) = find_block(&working, "depots").ok_or("no depots block")?;
        let entry = format!(
            "\n\t\t\t\t\t\"{depot_id}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"{hex_key}\"\n\t\t\t\t\t}}",
        );
        working.insert_str(current_end, &entry);
        added += 1;
    }

    Ok(VdfMerge {
        text: working,
        added,
        updated,
    })
}

pub fn merge_compat_tool_mapping(
    text: &str,
    app_ids: &[u32],
    fallback_tool: &str,
) -> Result<VdfMerge, &'static str> {
    let mut working = text.to_string();
    if find_block(&working, "CompatToolMapping").is_none() {
        let (_, steam_close) = find_block(&working, "Steam").ok_or("no Steam block")?;
        working.insert_str(
            steam_close,
            "\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t}",
        );
    }

    let tool = preferred_compat_tool(&working).unwrap_or_else(|| fallback_tool.to_string());
    let mut added = 0u32;
    let updated = 0u32;

    for app_id in dedup_ids(app_ids) {
        let (block_start, block_end) =
            find_block(&working, "CompatToolMapping").ok_or("no CompatToolMapping block")?;
        let id = app_id.to_string();
        if let Some((entry_start, entry_end)) =
            find_block_in_range(&working, &id, block_start, block_end)
        {
            // Preserve an existing per-app Proton choice. Previously this
            // rewrote every managed app to the first mapping in the block,
            // which silently undid compatibility-mode changes made in Steam.
            let entry = &working[entry_start..entry_end];
            if find_string_value(entry, "name").is_none() {
                let insert_at = working[entry_start..entry_end]
                    .find('{')
                    .map(|offset| entry_start + offset + 1)
                    .unwrap_or(entry_start);
                let entry_text = format!("\n\t\t\t\t\t\t\"name\"\t\t\"{tool}\"");
                working.insert_str(insert_at, &entry_text);
                added += 1;
            }
            continue;
        }

        let (_, current_end) =
            find_block(&working, "CompatToolMapping").ok_or("no CompatToolMapping block")?;
        let entry = format!(
            "\n\t\t\t\t\t\"{app_id}\"\n\t\t\t\t\t{{\n\t\t\t\t\t\t\"name\"\t\t\"{tool}\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}}",
        );
        working.insert_str(current_end, &entry);
        added += 1;
    }

    Ok(VdfMerge {
        text: working,
        added,
        updated,
    })
}

/// Returns the explicit CompatToolMapping name configured for `app_id`, if any.
pub fn compat_tool_for_app(text: &str, app_id: u32) -> Option<String> {
    let (block_start, block_end) = find_block(text, "CompatToolMapping")?;
    let id = app_id.to_string();
    let (entry_start, entry_end) = find_block_in_range(text, &id, block_start, block_end)?;
    let entry = &text[entry_start..entry_end];
    let (value_start, value_end) = find_string_value(entry, "name")?;
    Some(entry[value_start..value_end].to_string())
}

/// The explicit Proton tool chosen for an app. No fallback: apps without a
/// per-app override should use Steam's own default compatibility tool
/// (Proton Experimental here), not whatever tool happens to be first in the
/// mapping block. Forcing the first mapping caused managed games to launch
/// with the wrong Proton (e.g. proton-cachyos-slr black screen).
pub fn desired_compat_tool_for_app(text: &str, app_id: u32) -> Option<String> {
    compat_tool_for_app(text, app_id)
}

pub fn merge_platform_overrides(text: &str, app_ids: &[u32]) -> VdfMerge {
    let mut working = text.to_string();
    if find_block(&working, "platform_overrides").is_none() {
        if !working.trim().is_empty() && !working.ends_with('\n') {
            working.push('\n');
        }
        working.push_str("\"platform_overrides\"\n{\n}\n");
    }

    let mut added = 0u32;
    let mut updated = 0u32;
    for app_id in dedup_ids(app_ids) {
        let (block_start, block_end) =
            find_block(&working, "platform_overrides").expect("platform_overrides block exists");
        let id = app_id.to_string();
        if let Some((entry_start, entry_end)) =
            find_block_in_range(&working, &id, block_start, block_end)
        {
            let entry = &working[entry_start..entry_end];
            if !entry.contains("\"dest\"\t\t\"linux\"") || !entry.contains("\"src\"\t\t\"windows\"")
            {
                let replacement = format!(
                    "\t\"{app_id}\"\n\t{{\n\t\t\"dest\"\t\t\"linux\"\n\t\t\"src\"\t\t\"windows\"\n\t}}"
                );
                working.replace_range(entry_start..entry_end + 1, &replacement);
                updated += 1;
            }
            continue;
        }
        let (_, current_end) =
            find_block(&working, "platform_overrides").expect("platform_overrides block exists");
        let entry = format!(
            "\n\t\"{app_id}\"\n\t{{\n\t\t\"dest\"\t\t\"linux\"\n\t\t\"src\"\t\t\"windows\"\n\t}}"
        );
        working.insert_str(current_end, &entry);
        added += 1;
    }

    VdfMerge {
        text: working,
        added,
        updated,
    }
}

fn atomic_write(path: &Path, contents: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("sf-tmp");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn dedup_ids(app_ids: &[u32]) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in app_ids {
        if *id != 0 && seen.insert(*id) {
            out.push(*id);
        }
    }
    out
}

fn preferred_compat_tool(text: &str) -> Option<String> {
    let (start, end) = find_block(text, "CompatToolMapping")?;
    let block = &text[start..end];
    find_string_value(block, "name").map(|(s, e)| block[s..e].to_string())
}

fn find_string_value(text: &str, key: &str) -> Option<(usize, usize)> {
    let token = format!("\"{key}\"");
    let key_pos = text.find(&token)?;
    let mut i = key_pos + token.len();
    let bytes = text.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'"' {
        return None;
    }
    let value_start = i + 1;
    let rel_end = text[value_start..].find('"')?;
    Some((value_start, value_start + rel_end))
}

fn find_block(text: &str, key: &str) -> Option<(usize, usize)> {
    find_block_in_range(text, key, 0, text.len())
}

fn find_block_in_range(
    text: &str,
    key: &str,
    range_start: usize,
    range_end: usize,
) -> Option<(usize, usize)> {
    let token = format!("\"{key}\"");
    let bytes = text.as_bytes();
    let mut search = range_start;
    while search < range_end {
        let rel = text[search..range_end].find(&token)?;
        let key_pos = search + rel;
        let mut open = key_pos + token.len();
        while open < range_end && bytes[open].is_ascii_whitespace() {
            open += 1;
        }
        if open >= range_end || bytes[open] != b'{' {
            search = key_pos + token.len();
            continue;
        }
        let content_start = open + 1;
        let mut depth = 1i32;
        let mut i = content_start;
        let mut in_string = false;
        while i < range_end {
            match bytes[i] {
                b'"' => in_string = !in_string,
                b'{' if !in_string => depth += 1,
                b'}' if !in_string => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((key_pos, i));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use crate::runtime::RuntimeUpdate;

    fn config_vdf_without_compat() -> &'static str {
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n"
    }

    #[test]
    fn depot_key_merge_adds_and_updates_entries() {
        let input = config_vdf_without_compat();
        let mut keys = HashMap::new();
        keys.insert(100, vec![0xab; 32]);

        let merged = merge_depot_keys(input, &keys).unwrap();

        assert_eq!(merged.added, 1);
        assert!(merged.text.contains("\"100\""));
        assert!(merged.text.contains(
            "\"DecryptionKey\"\t\t\"abababababababababababababababababababababababababababababababab\""
        ));

        keys.insert(100, vec![0xcd; 32]);
        let updated = merge_depot_keys(&merged.text, &keys).unwrap();

        assert_eq!(updated.added, 0);
        assert_eq!(updated.updated, 1);
        assert!(updated.text.contains(
            "\"DecryptionKey\"\t\t\"cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd\""
        ));
    }

    #[test]
    fn compat_tool_mapping_adds_missing_managed_app_with_existing_tool() {
        let input = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"4704690\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton-cachyos\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

        let merged = merge_compat_tool_mapping(input, &[1004490], "proton_experimental").unwrap();

        assert_eq!(merged.added, 1);
        assert!(merged.text.contains("\"1004490\""));
        assert!(merged.text.contains("\"name\"\t\t\"proton-cachyos\""));
        assert!(merged.text.contains("\"config\"\t\t\"\""));
        assert!(merged.text.contains("\"priority\"\t\t\"250\""));
    }

    #[test]
    fn compat_tool_mapping_preserves_existing_per_app_choice() {
        let input = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"1903340\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton_experimental\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

        let merged = merge_compat_tool_mapping(input, &[1903340], "proton-cachyos-slr").unwrap();

        assert_eq!(merged.added, 0);
        assert_eq!(merged.updated, 0);
        assert!(merged.text.contains("\"name\"\t\t\"proton_experimental\""));
        assert!(!merged.text.contains("proton-cachyos-slr"));
    }

    #[test]
    fn desired_compat_tool_uses_only_explicit_app_mapping() {
        let input = "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"CompatToolMapping\"\n\t\t\t\t{\n\t\t\t\t\t\"1808500\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton-cachyos-slr\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t\t\"1903340\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"name\"\t\t\"proton_experimental\"\n\t\t\t\t\t\t\"config\"\t\t\"\"\n\t\t\t\t\t\t\"priority\"\t\t\"250\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
        assert_eq!(
            desired_compat_tool_for_app(input, 1903340).as_deref(),
            Some("proton_experimental")
        );
        assert_eq!(desired_compat_tool_for_app(input, 1004490), None);
    }

    #[test]
    fn compat_tool_mapping_creates_block_when_missing() {
        let merged = merge_compat_tool_mapping(
            config_vdf_without_compat(),
            &[2592160],
            "proton_experimental",
        )
        .unwrap();

        assert_eq!(merged.added, 1);
        assert!(merged.text.contains("\"CompatToolMapping\""));
        assert!(merged.text.contains("\"2592160\""));
        assert!(merged.text.contains("\"name\"\t\t\"proton_experimental\""));
    }

    #[test]
    fn platform_overrides_adds_windows_to_linux_override() {
        let input = "\"platform_overrides\"\n{\n\t\"4704690\"\n\t{\n\t\t\"dest\"\t\t\"linux\"\n\t\t\"src\"\t\t\"windows\"\n\t}\n}\n";

        let merged = merge_platform_overrides(input, &[1004490]);

        assert_eq!(merged.added, 1);
        assert!(merged.text.contains("\"1004490\""));
        assert!(merged.text.contains("\"dest\"\t\t\"linux\""));
        assert!(merged.text.contains("\"src\"\t\t\"windows\""));
    }

    #[test]
    fn platform_overrides_repairs_existing_wrong_override() {
        let input = "\"platform_overrides\"\n{\n\t\"1004490\"\n\t{\n\t\t\"dest\"\t\t\"windows\"\n\t\t\"src\"\t\t\"linux\"\n\t}\n}\n";

        let merged = merge_platform_overrides(input, &[1004490]);

        assert_eq!(merged.added, 0);
        assert_eq!(merged.updated, 1);
        assert!(merged.text.contains("\"dest\"\t\t\"linux\""));
        assert!(merged.text.contains("\"src\"\t\t\"windows\""));
        assert!(!merged.text.contains("\"dest\"\t\t\"windows\""));
        assert!(!merged.text.contains("\"src\"\t\t\"linux\""));
        assert_eq!(merged.text.matches('}').count(), input.matches('}').count());
    }

    #[cfg(not(windows))]
    #[test]
    fn persist_runtime_state_writes_config_and_user_compat_files() {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join("config/config.vdf");
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(&config_path, config_vdf_without_compat()).unwrap();
        let user_config = root.path().join("userdata/123/config");
        std::fs::create_dir_all(&user_config).unwrap();

        let index = RuntimeIndex::new();
        index.set_configured_apps([2592160]);
        index.replace_source(
            "lua",
            RuntimeUpdate {
                depot_keys: vec![(100, vec![7; 32])],
                ..RuntimeUpdate::default()
            },
        );

        let report = persist_runtime_state(&index, root.path()).unwrap();

        assert!(report.changed());
        assert_eq!(report.depot_keys_added, 1);
        assert_eq!(report.compat_added, 0);
        assert_eq!(report.platform_added, 1);
        // No automatic per-app Proton mapping: leave Steam's default tool intact.
        assert!(!std::fs::read_to_string(&config_path)
            .unwrap()
            .contains("\"2592160\""));
        assert!(std::fs::read_to_string(&config_path)
            .unwrap()
            .contains(&hex::encode(vec![7; 32])));
        assert!(std::fs::read_to_string(user_config.join("compat.vdf"))
            .unwrap()
            .contains("\"2592160\""));
    }
}
