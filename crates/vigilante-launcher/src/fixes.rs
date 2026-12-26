//! Port of the Denuvo fix apply/revert logic from
//! `ManifestJobFactory.cs` and `AppliedFixIndexService.cs`.
//!
//! Fix payloads are zip archives extracted inside an installed game folder.
//! Every modified file is backed up under `<game>/.vigilante-fix/` and an
//! index JSON records hashes so reverts are conflict-safe.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;

use crate::core::AppCore;
use crate::lua;
use crate::models::{AppliedFixIndex, AppliedFixIndexEntry, DenuvoFixRecord, DenuvoFixRecordEntry};
use crate::paths;
use crate::steam;

pub const FIX_RECORD_DIR: &str = ".vigilante-fix";

pub fn safe_fix_key(fix_id: &str) -> String {
    fix_id
        .chars()
        .map(|c| {
            if matches!(
                c,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
            ) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

pub fn fix_record_path(install_dir: &Path, fix_id: &str) -> PathBuf {
    install_dir
        .join(FIX_RECORD_DIR)
        .join(format!("{}.json", safe_fix_key(fix_id)))
}

/// Lexically resolves `relative` inside `root`, rejecting traversal and
/// absolute paths. Returns None when the path escapes the game folder.
pub fn resolve_inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let normalized = relative.replace('\\', "/");
    let rel = Path::new(&normalized);
    if rel.is_absolute() {
        return None;
    }
    let mut out = root.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

pub fn read_fix_record(record_path: &Path) -> Option<DenuvoFixRecord> {
    let text = fs::read_to_string(record_path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_record(path: &Path, record: &DenuvoFixRecord) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(record).map_err(io::Error::other)?;
    fs::write(path, text)
}

fn index_path() -> PathBuf {
    paths::config_dir().join("applied-fixes.json")
}

fn load_index() -> AppliedFixIndex {
    fs::read_to_string(index_path())
        .ok()
        .and_then(|s| serde_json::from_str::<AppliedFixIndex>(&s).ok())
        .unwrap_or_default()
}

fn save_index(index: &AppliedFixIndex) {
    if let Ok(text) = serde_json::to_string_pretty(index) {
        let _ = paths::atomic_write_text(&index_path(), &text);
    }
}

fn mutate_index<F: FnOnce(&mut Vec<AppliedFixIndexEntry>)>(f: F) {
    let mut index = load_index();
    f(&mut index.entries);
    save_index(&index);
}

fn add_to_index(entry: AppliedFixIndexEntry) {
    mutate_index(|entries| {
        entries.retain(|e| !(e.app_id == entry.app_id && e.fix_id == entry.fix_id));
        entries.push(entry);
    });
}

fn remove_from_index(app_id: i64, fix_id: &str) {
    mutate_index(|entries| {
        entries.retain(|e| !(e.app_id == app_id && e.fix_id == fix_id));
    });
}

/// Lists applied fixes whose record file still exists, pruning stale entries.
pub fn list_applied_fixes(_core: &AppCore) -> Vec<AppliedFixIndexEntry> {
    let mut index = load_index();
    let before = index.entries.len();
    index.entries.retain(|e| {
        !e.install_dir.is_empty() && fix_record_path(Path::new(&e.install_dir), &e.fix_id).exists()
    });
    if index.entries.len() != before {
        save_index(&index);
    }
    index
        .entries
        .sort_by(|a, b| b.applied_at.cmp(&a.applied_at));
    index.entries
}

/// Applies a downloaded fix zip to the game folder.
/// Returns `(message, installed_dir)` on success.
pub fn apply_denuvo_fix(
    core: &AppCore,
    app_id: i64,
    fix_id: &str,
    game_name: &str,
    zip_path: &Path,
) -> Result<(String, String), String> {
    let root = core
        .valid_steam_root()
        .ok_or_else(|| "Steam location not found.".to_string())?;
    let install_dir = steam::get_install_dir(&root, app_id)
        .ok_or_else(|| format!("Install {game_name} in Steam first, then apply the fix."))?;
    let key = safe_fix_key(fix_id);
    let record_dir = install_dir.join(FIX_RECORD_DIR);
    let record_path = record_dir.join(format!("{key}.json"));
    let applied_at = Utc::now().to_rfc3339();
    let mut record = DenuvoFixRecord {
        app_id,
        fix_id: fix_id.to_string(),
        applied_at: applied_at.clone(),
        files: Vec::new(),
    };

    let file = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;

    struct Pending {
        relative_path: String,
        target: PathBuf,
        backup_rel: Option<String>,
        index: usize,
    }
    let mut pending: Vec<Pending> = Vec::new();
    let mut failed = 0usize;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let full_name = entry.name().replace('\\', "/");
        if full_name.is_empty() {
            continue;
        }
        let Some(target) = resolve_inside(&install_dir, &full_name) else {
            failed += 1;
            continue;
        };
        let relative = full_name.trim_start_matches('/').to_string();
        let backup_rel = if target.exists() {
            Some(format!("{key}/{full_name}.bak"))
        } else {
            None
        };
        record.files.push(DenuvoFixRecordEntry {
            relative_path: relative.clone(),
            action: if backup_rel.is_some() {
                "modified"
            } else {
                "added"
            }
            .to_string(),
            backup_path: backup_rel.clone(),
            hash_before: None,
            hash_after: None,
        });
        pending.push(Pending {
            relative_path: relative,
            target,
            backup_rel,
            index: record.files.len() - 1,
        });
    }

    fs::create_dir_all(&record_dir).map_err(|e| e.to_string())?;
    write_record(&record_path, &record).map_err(|e| e.to_string())?;

    let mut final_entries: Vec<DenuvoFixRecordEntry> = Vec::new();
    for p in pending {
        let result: Result<DenuvoFixRecordEntry, String> = (|| {
            let mut entry = DenuvoFixRecordEntry {
                relative_path: p.relative_path.clone(),
                ..Default::default()
            };
            if let (Some(backup_rel), true) = (p.backup_rel.clone(), p.target.exists()) {
                let backup_path = record_dir.join(&backup_rel);
                if !backup_path.exists() {
                    if let Some(parent) = backup_path.parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    fs::copy(&p.target, &backup_path).map_err(|e| e.to_string())?;
                }
                entry.action = "modified".to_string();
                entry.backup_path = Some(backup_rel);
                entry.hash_before = lua::sha256_file(&p.target);
            } else {
                entry.action = "added".to_string();
            }
            if let Some(parent) = p.target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut src = archive.by_index(p.index).map_err(|e| e.to_string())?;
            let mut out = fs::File::create(&p.target).map_err(|e| e.to_string())?;
            io::copy(&mut src, &mut out).map_err(|e| e.to_string())?;
            entry.hash_after = lua::sha256_file(&p.target);
            Ok(entry)
        })();
        match result {
            Ok(entry) => final_entries.push(entry),
            Err(_) => failed += 1,
        }
    }
    record.files = final_entries;
    let _ = write_record(&record_path, &record);

    add_to_index(AppliedFixIndexEntry {
        app_id,
        fix_id: fix_id.to_string(),
        game_name: game_name.to_string(),
        install_dir: install_dir.to_string_lossy().to_string(),
        applied_at,
        file_count: record.files.len() as i32,
    });

    if failed > 0 {
        Err(format!(
            "{failed} file(s) couldn't be written. Close the game and try again."
        ))
    } else {
        Ok((
            format!("{game_name} fix extracted into the game folder."),
            install_dir.to_string_lossy().to_string(),
        ))
    }
}

/// Reverts an applied fix, refusing to overwrite files modified by the user.
pub fn revert_denuvo_fix(
    core: &AppCore,
    app_id: i64,
    fix_id: &str,
    game_name: &str,
) -> Result<(String, String), String> {
    let root = core
        .valid_steam_root()
        .ok_or_else(|| "Steam location not found.".to_string())?;
    let install_dir = steam::get_install_dir(&root, app_id)
        .ok_or_else(|| format!("Install {game_name} in Steam first, then apply the fix."))?;
    let record_path = fix_record_path(&install_dir, fix_id);
    let record = read_fix_record(&record_path).ok_or_else(|| {
        "No record of this fix being applied. It may already have been reverted.".to_string()
    })?;
    let record_dir = install_dir.join(FIX_RECORD_DIR);
    let mut restored = 0usize;
    let mut removed = 0usize;
    let mut errors = 0usize;
    let mut conflicts = 0usize;
    let mut first_conflict: Option<String> = None;

    for file in &record.files {
        let Some(target) = resolve_inside(&install_dir, &file.relative_path) else {
            errors += 1;
            continue;
        };
        if file.action == "modified" {
            let Some(backup_rel) = &file.backup_path else {
                errors += 1;
                continue;
            };
            let backup_path = record_dir.join(backup_rel);
            if !backup_path.exists() {
                errors += 1;
                continue;
            }
            let target_hash = lua::sha256_file(&target);
            let changed = target.exists()
                && target_hash != file.hash_after
                && target_hash != file.hash_before;
            if changed {
                conflicts += 1;
                first_conflict.get_or_insert_with(|| file.relative_path.clone());
            } else if fs::copy(&backup_path, &target).is_ok() {
                restored += 1;
            } else {
                errors += 1;
            }
        } else if file.action == "added" && target.exists() {
            let target_hash = lua::sha256_file(&target);
            if target_hash != file.hash_after {
                conflicts += 1;
                first_conflict.get_or_insert_with(|| file.relative_path.clone());
            } else if fs::remove_file(&target).is_ok() {
                removed += 1;
            } else {
                errors += 1;
            }
        }
    }
    if conflicts > 0 {
        return Err(format!(
            "{} has changed since this fix was applied, so restoring it would overwrite those changes. If you applied another fix on top, revert that one first. {} file(s) affected.",
            first_conflict.unwrap_or_else(|| "A file".into()),
            conflicts
        ));
    }
    if errors > 0 {
        return Err(format!(
            "{errors} file(s) couldn't be restored. Close the game and try again."
        ));
    }
    let key_dir = record_dir.join(safe_fix_key(fix_id));
    let _ = fs::remove_dir_all(&key_dir);
    let _ = fs::remove_file(&record_path);
    remove_from_index(app_id, fix_id);
    Ok((
        format!("{restored} restored, {removed} added files removed."),
        install_dir.to_string_lossy().to_string(),
    ))
}
