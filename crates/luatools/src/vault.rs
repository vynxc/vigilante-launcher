//! Versioned store of `.lua` variants ("presets") and applied builds.
//! Port of `LuaToolsGui.Services.LuaVault`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;

use crate::lua;
use crate::models::{LuaVariant, VaultIndex};
use crate::paths;

pub struct LuaVault {
    root: PathBuf,
    st_plug_in_dir: Option<PathBuf>,
    gate: Mutex<()>,
}

impl LuaVault {
    pub fn new(st_plug_in_dir: Option<PathBuf>) -> Self {
        Self {
            root: paths::vault_dir(),
            st_plug_in_dir,
            gate: Mutex::new(()),
        }
    }

    pub fn with_root(root: PathBuf, st_plug_in_dir: Option<PathBuf>) -> Self {
        Self {
            root,
            st_plug_in_dir,
            gate: Mutex::new(()),
        }
    }

    pub fn set_st_plug_in_dir(&mut self, dir: Option<PathBuf>) {
        self.st_plug_in_dir = dir;
    }

    fn app_dir(&self, app_id: i64) -> PathBuf {
        self.root.join(app_id.to_string())
    }

    fn index_path(&self, app_id: i64) -> PathBuf {
        self.app_dir(app_id).join("index.json")
    }

    fn variant_path(&self, app_id: i64, hash: &str) -> PathBuf {
        self.app_dir(app_id).join(format!("{hash}.lua"))
    }

    pub fn live_path(&self, app_id: i64) -> Option<PathBuf> {
        self.st_plug_in_dir
            .as_ref()
            .map(|d| d.join(format!("{app_id}.lua")))
    }

    fn load_index(&self, app_id: i64) -> VaultIndex {
        let path = self.index_path(app_id);
        let mut index = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<VaultIndex>(&s).ok())
            .or_else(|| {
                fs::read_to_string(format!("{}.bak", path.display()))
                    .ok()
                    .and_then(|s| serde_json::from_str::<VaultIndex>(&s).ok())
            })
            .unwrap_or_default();
        index.app_id = app_id;
        index
    }

    fn save_index(&self, app_id: i64, index: &mut VaultIndex) {
        index.app_id = app_id;
        let _ = fs::create_dir_all(self.app_dir(app_id));
        if let Ok(text) = serde_json::to_string_pretty(index) {
            let _ = paths::atomic_write_text(&self.index_path(app_id), &text);
        }
    }

    pub fn get_variants(&self, app_id: i64) -> Vec<LuaVariant> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut variants = self.load_index(app_id).variants;
        variants.sort_by(|a, b| b.captured_at.cmp(&a.captured_at));
        variants
    }

    pub fn get_active_hash(&self, app_id: i64) -> Option<String> {
        let path = self.live_path(app_id)?;
        if !path.exists() {
            return None;
        }
        lua::sha256_file(&path)
    }

    pub fn has_variants(&self, app_id: i64) -> bool {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        !self.load_index(app_id).variants.is_empty()
    }

    pub fn get_active_variant(&self, app_id: i64) -> Option<LuaVariant> {
        let hash = self.get_active_hash(app_id)?;
        self.get_variants(app_id)
            .into_iter()
            .find(|v| v.hash == hash)
    }

    pub fn enumerate_loose_build_luas(&self) -> Vec<(i64, String, PathBuf)> {
        let Some(dir) = &self.st_plug_in_dir else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !name.starts_with(|c: char| c.is_ascii_digit()) || !name.ends_with(".lua") {
                continue;
            }
            // Match Windows glob "*_*.lua": stem must look like <appid>_<buildid>.
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !stem.contains('_') {
                continue;
            }
            if let (Some(app_id), Some(build_id)) =
                (lua::app_id_from_name(&path), lua::build_id_from_name(&path))
            {
                out.push((app_id, build_id, path));
            }
        }
        out
    }

    pub fn adopt_loose_build_luas(&self, app_id: i64) {
        for (id, build_id, lua_path) in self.enumerate_loose_build_luas() {
            if id == app_id {
                self.capture(app_id, &lua_path, "build", Some(&build_id), None);
            }
        }
    }

    pub fn apply_build_if_nothing_live(&self, app_id: i64) -> Option<LuaVariant> {
        if self.get_active_hash(app_id).is_some() {
            return None;
        }
        let variant = self
            .get_variants(app_id)
            .into_iter()
            .find(|v| v.build_id.is_some())?;
        if self.apply(app_id, &variant) {
            Some(variant)
        } else {
            None
        }
    }

    pub fn apps_with_variants(&self) -> Vec<i64> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else {
                continue;
            };
            let Ok(id) = name.parse::<i64>() else {
                continue;
            };
            if id > 0 && self.has_variants(id) {
                out.push(id);
            }
        }
        out
    }

    pub fn read_text(&self, app_id: i64, hash: &str) -> String {
        fs::read_to_string(self.variant_path(app_id, hash)).unwrap_or_default()
    }

    pub fn read_live_text(&self, app_id: i64) -> String {
        self.live_path(app_id)
            .and_then(|p| fs::read_to_string(p).ok())
            .unwrap_or_default()
    }

    pub fn capture(
        &self,
        app_id: i64,
        lua_path: &Path,
        kind: &str,
        build_id: Option<&str>,
        source: Option<&str>,
    ) -> Option<LuaVariant> {
        if !lua_path.exists() {
            return None;
        }
        let hash = lua::sha256_file(lua_path)?;
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        if let Some(pos) = index.variants.iter().position(|v| v.hash == hash) {
            let existing = index.variants[pos].clone();
            if existing.build_id.is_none() && build_id.is_some() {
                let updated = LuaVariant {
                    build_id: build_id.map(|s| s.to_string()),
                    kind: "build".to_string(),
                    source: existing
                        .source
                        .clone()
                        .or_else(|| source.map(|s| s.to_string())),
                    ..existing.clone()
                };
                index.variants[pos] = updated.clone();
                self.save_index(app_id, &mut index);
                return Some(updated);
            }
            return Some(existing);
        }
        let dest = self.variant_path(app_id, &hash);
        fs::create_dir_all(self.app_dir(app_id)).ok()?;
        fs::copy(lua_path, &dest).ok()?;
        let variant = describe(app_id, lua_path, &hash, kind, build_id, source);
        index.variants.push(variant.clone());
        self.save_index(app_id, &mut index);
        Some(variant)
    }

    pub fn sync_default_from_live(&self, app_id: i64) {
        let _ = self.sync_default_from_live_core(app_id);
    }

    fn sync_default_from_live_core(&self, app_id: i64) -> bool {
        let Some(live) = self.live_path(app_id) else {
            return false;
        };
        if !live.exists() {
            return false;
        }
        let Some(live_hash) = lua::sha256_file(&live) else {
            return false;
        };
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        let mut changed = self.collapse_defaults(app_id, &mut index, Some(&live_hash));
        let has_live = index.variants.iter().any(|v| v.hash == live_hash);
        let has_edit_base = index.edit_base_hash.is_some();
        if !has_live && !has_edit_base {
            let stale: Vec<String> = index
                .variants
                .iter()
                .filter(|v| v.kind == "default" && v.hash != live_hash)
                .map(|v| v.hash.clone())
                .collect();
            index
                .variants
                .retain(|v| !(v.kind == "default" && v.hash != live_hash));
            for h in &stale {
                let _ = fs::remove_file(self.variant_path(app_id, h));
            }
            let _ = fs::create_dir_all(self.app_dir(app_id));
            let dest = self.variant_path(app_id, &live_hash);
            if fs::copy(&live, &dest).is_ok() {
                index
                    .variants
                    .push(describe(app_id, &live, &live_hash, "default", None, None));
                changed = true;
            }
        }
        if changed {
            self.save_index(app_id, &mut index);
        }
        changed
    }

    fn collapse_defaults(
        &self,
        app_id: i64,
        index: &mut VaultIndex,
        live_hash: Option<&str>,
    ) -> bool {
        let defaults: Vec<LuaVariant> = index
            .variants
            .iter()
            .filter(|v| v.kind == "default")
            .cloned()
            .collect();
        if defaults.len() <= 1 {
            return false;
        }
        let keep_hash = defaults
            .iter()
            .find(|v| Some(v.hash.as_str()) == live_hash)
            .or_else(|| {
                defaults
                    .iter()
                    .max_by(|a, b| a.captured_at.cmp(&b.captured_at))
            })
            .map(|v| v.hash.clone())
            .unwrap_or_default();
        let remove: Vec<String> = defaults
            .iter()
            .filter(|v| v.hash != keep_hash && Some(v.hash.as_str()) != live_hash)
            .map(|v| v.hash.clone())
            .collect();
        if remove.is_empty() {
            return false;
        }
        index
            .variants
            .retain(|v| !(v.kind == "default" && remove.contains(&v.hash)));
        for h in &remove {
            let _ = fs::remove_file(self.variant_path(app_id, h));
        }
        true
    }

    pub fn apply(&self, app_id: i64, variant: &LuaVariant) -> bool {
        let Some(live) = self.live_path(app_id) else {
            return false;
        };
        let source = self.variant_path(app_id, &variant.hash);
        if !source.exists() {
            return false;
        }
        self.sync_default_from_live(app_id);
        if let Some(parent) = live.parent() {
            if fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        // The live file is watched by steam-freebooter's hot reload. Never
        // truncate it in place or the watcher can observe a zero-byte Lua file.
        let Ok(bytes) = fs::read(&source) else {
            return false;
        };
        if paths::atomic_write_bytes(&live, &bytes).is_err() {
            return false;
        }
        self.set_edit_base(app_id, None);
        true
    }

    pub fn write_live(&self, app_id: i64, text: &str) -> bool {
        let Some(live) = self.live_path(app_id) else {
            return false;
        };
        if let Some(parent) = live.parent() {
            if fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        if paths::atomic_write_bytes(&live, text.as_bytes()).is_err() {
            return false;
        }
        self.set_edit_base(app_id, None);
        true
    }

    pub fn save_text(&self, app_id: i64, text: &str, label: Option<&str>) -> Option<LuaVariant> {
        let tmp = std::env::temp_dir().join(format!(
            "luavault_{}_{}.lua",
            std::process::id(),
            rand::random::<u64>()
        ));
        fs::write(&tmp, text).ok()?;
        let mut variant = self.capture(app_id, &tmp, "preset", None, None);
        let _ = fs::remove_file(&tmp);
        self.set_edit_base(app_id, None);
        if let (Some(v), Some(label)) = (variant.as_mut(), label.filter(|l| !l.trim().is_empty())) {
            self.rename(app_id, &v.hash, Some(label));
            v.label = Some(label.trim().to_string());
        }
        variant
    }

    pub fn get_edit_base(&self, app_id: i64) -> Option<String> {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        self.load_index(app_id).edit_base_hash
    }

    pub fn set_edit_base(&self, app_id: i64, hash: Option<String>) {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        if index.edit_base_hash != hash {
            index.edit_base_hash = hash;
            self.save_index(app_id, &mut index);
        }
    }

    pub fn update_variant(&self, app_id: i64, old_hash: &str, text: &str) -> Option<LuaVariant> {
        let tmp = std::env::temp_dir().join(format!(
            "luavault_{}_{}.lua",
            std::process::id(),
            rand::random::<u64>()
        ));
        fs::write(&tmp, text).ok()?;
        let new_hash = lua::sha256_file(&tmp)?;
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        let Some(pos) = index.variants.iter().position(|v| v.hash == old_hash) else {
            let _ = fs::remove_file(&tmp);
            return None;
        };
        let old = index.variants[pos].clone();
        let updated = if let Some(new_pos) = index.variants.iter().position(|v| v.hash == new_hash)
        {
            if new_pos != pos {
                index.variants.remove(pos);
                index.variants[new_pos].clone()
            } else {
                old.clone()
            }
        } else {
            let _ = fs::create_dir_all(self.app_dir(app_id));
            fs::copy(&tmp, self.variant_path(app_id, &new_hash)).ok()?;
            let mut v = describe(
                app_id,
                &tmp,
                &new_hash,
                &old.kind,
                old.build_id.as_deref(),
                old.source.as_deref(),
            );
            v.label = old.label.clone();
            v.captured_at = old.captured_at.clone();
            index.variants[pos] = v.clone();
            v
        };
        index.edit_base_hash = None;
        self.save_index(app_id, &mut index);
        let _ = fs::remove_file(&tmp);
        if new_hash != old_hash {
            let _ = fs::remove_file(self.variant_path(app_id, old_hash));
        }
        Some(updated)
    }

    pub fn rename(&self, app_id: i64, hash: &str, label: Option<&str>) {
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        if let Some(v) = index.variants.iter_mut().find(|v| v.hash == hash) {
            v.label = label
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            self.save_index(app_id, &mut index);
        }
    }

    pub fn delete(&self, app_id: i64, hash: &str) -> bool {
        if self.get_active_hash(app_id).as_deref() == Some(hash) {
            return false;
        }
        let _g = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.load_index(app_id);
        let before = index.variants.len();
        index.variants.retain(|v| v.hash != hash);
        if index.variants.len() == before {
            return false;
        }
        if index.edit_base_hash.as_deref() == Some(hash) {
            index.edit_base_hash = None;
        }
        self.save_index(app_id, &mut index);
        let _ = fs::remove_file(self.variant_path(app_id, hash));
        true
    }
}

fn describe(
    app_id: i64,
    lua_path: &Path,
    hash: &str,
    kind: &str,
    build_id: Option<&str>,
    source: Option<&str>,
) -> LuaVariant {
    let contents = lua::parse_file(lua_path, app_id);
    let manifest_ids: BTreeMap<String, String> = contents
        .as_ref()
        .map(|c| {
            c.active_pins
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    let (depot_count, dlc_count) = contents
        .as_ref()
        .map(|c| (c.depot_count() as i32, c.dlc_count() as i32))
        .unwrap_or((0, 0));
    LuaVariant {
        hash: hash.to_string(),
        kind: if build_id.is_some() {
            "build".to_string()
        } else {
            kind.to_string()
        },
        build_id: build_id.map(|s| s.to_string()),
        label: None,
        captured_at: Utc::now().to_rfc3339(),
        source: source.map(|s| s.to_string()),
        manifest_ids,
        depot_count,
        dlc_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_writes_are_atomic_and_variant_apply_replaces_file() {
        let dir = std::env::temp_dir().join(format!(
            "luavault-atomic-test-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        let live_dir = dir.join("live");
        fs::create_dir_all(&live_dir).unwrap();
        let vault = LuaVault::with_root(dir.join("vault"), Some(live_dir.clone()));
        let live = live_dir.join("123.lua");
        fs::write(&live, "addappid(123)\n").unwrap();

        assert!(vault.write_live(123, "addappid(123)\naddappid(124)\n"));
        assert_eq!(
            fs::read_to_string(&live).unwrap(),
            "addappid(123)\naddappid(124)\n"
        );

        let variant = vault
            .save_text(123, "addappid(123)\n", Some("preset"))
            .unwrap();
        assert!(vault.write_live(123, "addappid(999)\n"));
        assert!(vault.apply(123, &variant));
        assert_eq!(fs::read_to_string(&live).unwrap(), "addappid(123)\n");

        let leftovers: Vec<_> = fs::read_dir(&live_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
