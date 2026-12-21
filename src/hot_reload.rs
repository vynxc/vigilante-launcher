use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::lua::{parse_lua_update, LuaError};
use crate::runtime::RuntimeIndex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadeDiff {
    pub before: Vec<u32>,
    pub after: Vec<u32>,
    pub new_ids: Vec<u32>,
    pub removed_ids: Vec<u32>,
}

pub fn compute_diff(before: &[u32], after: &[u32]) -> CascadeDiff {
    let before_set: HashSet<u32> = before.iter().copied().collect();
    let after_set: HashSet<u32> = after.iter().copied().collect();
    let mut before_vec: Vec<u32> = before_set.iter().copied().collect();
    let mut after_vec: Vec<u32> = after_set.iter().copied().collect();
    let mut new_ids: Vec<u32> = after_set.difference(&before_set).copied().collect();
    let mut removed_ids: Vec<u32> = before_set.difference(&after_set).copied().collect();
    before_vec.sort_unstable();
    after_vec.sort_unstable();
    new_ids.sort_unstable();
    removed_ids.sort_unstable();
    CascadeDiff {
        before: before_vec,
        after: after_vec,
        new_ids,
        removed_ids,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadKind {
    Config,
    Lua,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadEvent {
    pub kind: ReloadKind,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotReloadOutcome {
    pub diff: CascadeDiff,
    pub notify_license_change: bool,
    pub refresh_manifest_metadata: bool,
}

pub fn apply_lua_file_change(
    index: &RuntimeIndex,
    source: &Path,
    steam_dir: Option<&Path>,
    previous_ids: &[u32],
) -> Result<HotReloadOutcome, LuaError> {
    if source.exists() {
        let text = std::fs::read_to_string(source)
            .map_err(|_| LuaError::InvalidNumber { name: "lua file" })?;
        let update = parse_lua_update(&text, steam_dir)?;
        index.replace_source(source_key(source), update);
    } else {
        index.remove_source(&source_key(source));
    }
    Ok(outcome_from_previous(index, previous_ids))
}

pub fn outcome_from_previous(index: &RuntimeIndex, previous_ids: &[u32]) -> HotReloadOutcome {
    let after = index.managed_app_ids();
    let diff = compute_diff(previous_ids, &after);
    let manifest_sizes = index.snapshot_manifest_sizes();
    HotReloadOutcome {
        notify_license_change: !diff.new_ids.is_empty() || !diff.removed_ids.is_empty(),
        refresh_manifest_metadata: !manifest_sizes.is_empty(),
        diff,
    }
}

pub fn coalesce_events(events: &[ReloadEvent]) -> HashMap<PathBuf, ReloadKind> {
    let mut out = HashMap::new();
    for event in events {
        out.insert(event.path.clone(), event.kind);
    }
    out
}

fn source_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::synthetic_manifest_with_mapping_sizes;

    #[test]
    fn compute_diff_deduplicates_and_sorts() {
        let diff = compute_diff(&[3, 1, 1], &[2, 3, 2]);

        assert_eq!(diff.before, vec![1, 3]);
        assert_eq!(diff.after, vec![2, 3]);
        assert_eq!(diff.new_ids, vec![2]);
        assert_eq!(diff.removed_ids, vec![1]);
    }

    #[test]
    fn lua_file_edit_updates_manifest_size_without_restart() {
        let index = RuntimeIndex::new();
        let dir = tempfile::tempdir().unwrap();
        let lua = dir.path().join("game.lua");
        let depotcache = dir.path().join("depotcache");
        std::fs::create_dir_all(&depotcache).unwrap();
        std::fs::write(
            depotcache.join("100_12345.manifest"),
            synthetic_manifest_with_mapping_sizes(&[10]),
        )
        .unwrap();
        std::fs::write(&lua, "setManifestid(100, \"12345\", 0)").unwrap();

        let first = apply_lua_file_change(&index, &lua, Some(dir.path()), &[]).unwrap();
        assert_eq!(index.manifest_size(100), Some(10));
        assert!(first.notify_license_change);

        std::fs::write(&lua, "setManifestid(100, \"12345\", 77)").unwrap();
        let second =
            apply_lua_file_change(&index, &lua, Some(dir.path()), &first.diff.after).unwrap();

        assert_eq!(index.manifest_size(100), Some(77));
        assert!(!second.notify_license_change);
        assert!(second.refresh_manifest_metadata);
    }

    #[test]
    fn deleting_lua_file_removes_only_that_file_contribution() {
        let index = RuntimeIndex::new();
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.lua");
        let b = dir.path().join("b.lua");
        std::fs::write(&a, "addappid(10)").unwrap();
        std::fs::write(&b, "addappid(10)\naddappid(11)").unwrap();

        let first = apply_lua_file_change(&index, &a, None, &[]).unwrap();
        let second = apply_lua_file_change(&index, &b, None, &first.diff.after).unwrap();
        std::fs::remove_file(&a).unwrap();
        let third = apply_lua_file_change(&index, &a, None, &second.diff.after).unwrap();

        assert!(index.is_app_unlocked(10));
        assert!(index.is_app_unlocked(11));
        assert!(third.diff.removed_ids.is_empty());
    }

    #[test]
    fn coalescing_keeps_last_event_per_path() {
        let path = PathBuf::from("a.lua");
        let events = vec![
            ReloadEvent {
                kind: ReloadKind::Config,
                path: path.clone(),
            },
            ReloadEvent {
                kind: ReloadKind::Lua,
                path: path.clone(),
            },
        ];

        let batch = coalesce_events(&events);

        assert_eq!(batch.get(&path), Some(&ReloadKind::Lua));
    }
}
