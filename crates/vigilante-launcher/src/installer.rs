//! Installs `.lua`, `.manifest` and `.zip` payloads into a Steam folder.
//! Port of `LuaToolsGui.Services.LuaInstaller`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cache::CacheService;
use crate::lua;
use crate::steam;
use crate::vault::LuaVault;

#[derive(Debug, Clone, Default)]
pub struct InstallResult {
    pub lua_installed: bool,
    pub manifest_count: i32,
    pub failed: Vec<String>,
    pub error: Option<String>,
}

impl InstallResult {
    pub fn fail(error: impl Into<String>) -> Self {
        Self {
            error: Some(error.into()),
            ..Default::default()
        }
    }
    pub fn any_failed(&self) -> bool {
        !self.failed.is_empty()
    }
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.failed.is_empty()
    }
}

pub struct LuaInstaller {
    pub steam_root: Option<PathBuf>,
    pub lua_dir: Option<PathBuf>,
    pub auto_update: bool,
    pub vault: LuaVault,
    pub cache: CacheService,
}

impl LuaInstaller {
    pub fn new(
        steam_root: Option<PathBuf>,
        lua_dir: Option<PathBuf>,
        auto_update: bool,
        vault: LuaVault,
        cache: CacheService,
    ) -> Self {
        Self {
            steam_root,
            lua_dir,
            auto_update,
            vault,
            cache,
        }
    }

    fn st_plug_in_dir(&self) -> Option<PathBuf> {
        self.lua_dir.clone()
    }

    fn depot_cache_dir(&self) -> Option<PathBuf> {
        self.steam_root.as_ref().map(|r| steam::depot_cache_dir(r))
    }

    fn capture_installed(
        &self,
        app_id: i64,
        installed: &Path,
        build_id: Option<&str>,
        source: Option<&str>,
    ) {
        if let Some(bid) = build_id {
            self.vault
                .capture(app_id, installed, "build", Some(bid), source);
        } else {
            self.vault.sync_default_from_live(app_id);
        }
    }

    fn record_loaded(&self, app_id: i64) {
        let mut ids = self.cache.loaded_app_ids();
        if !ids.contains(&app_id) {
            ids.push(app_id);
        }
        self.cache.save_loaded_app_ids(ids);
    }

    fn write_lua(&self, source_lua: &Path, dest: &Path, force_locked: bool) -> io::Result<()> {
        // Never truncate the watched Lua file in place: the injector's hot-reload
        // watcher can read it between truncate and write and parse a partial file.
        let bytes = if self.auto_update && !force_locked {
            let text = fs::read_to_string(source_lua)?;
            lua::comment_out_manifest_pins(&text).into_bytes()
        } else {
            fs::read(source_lua)?
        };
        write_atomic(dest, &bytes)
    }

    pub fn read_installed_lua(&self, app_id: i64) -> Option<PathBuf> {
        let dir = self.st_plug_in_dir()?;
        let path = dir.join(format!("{app_id}.lua"));
        if path.exists() {
            Some(path)
        } else {
            None
        }
    }

    pub fn ensure_dirs(&self) -> io::Result<()> {
        if let Some(dir) = self.st_plug_in_dir() {
            fs::create_dir_all(dir)?;
        }
        if let Some(dir) = self.depot_cache_dir() {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn install_lua(
        &self,
        lua_path: &Path,
        app_id: i64,
        force_locked: bool,
        source: Option<&str>,
    ) -> InstallResult {
        let Some(dir) = self.st_plug_in_dir() else {
            return InstallResult::fail("Steam location not found. Set it in Settings.");
        };
        if let Err(e) = fs::create_dir_all(&dir) {
            return InstallResult::fail(e.to_string());
        }
        let dest = dir.join(format!("{app_id}.lua"));
        let build_id = lua::build_id_from_name(lua_path);
        // `KeepPinsFor(buildId, forceLocked)` maps to the `forceLocked`
        // argument of WriteLua, which skips commenting manifest pins.
        let keep_pins = force_locked || build_id.is_some();
        if let Err(e) = self.write_lua(lua_path, &dest, keep_pins) {
            return InstallResult::fail(e.to_string());
        }
        self.capture_installed(app_id, &dest, build_id.as_deref(), source);
        self.record_loaded(app_id);
        InstallResult {
            lua_installed: true,
            ..Default::default()
        }
    }

    pub fn install_lua_file(
        &self,
        lua_path: &Path,
        app_id: i64,
        force_locked: bool,
        source: Option<&str>,
    ) -> InstallResult {
        self.install_lua(lua_path, app_id, force_locked, source)
    }

    pub fn install_manifest_file(&self, manifest_path: &Path) -> InstallResult {
        let Some(dir) = self.depot_cache_dir() else {
            return InstallResult::fail("Steam location not found. Set it in Settings.");
        };
        if let Err(e) = fs::create_dir_all(&dir) {
            return InstallResult::fail(e.to_string());
        }
        let Some(name) = manifest_path.file_name() else {
            return InstallResult::fail("Invalid manifest file name.");
        };
        let dest = dir.join(name);
        let mut file = match fs::File::open(manifest_path) {
            Ok(f) => f,
            Err(e) => return InstallResult::fail(e.to_string()),
        };
        if let Err(e) = extract_entry_to_atomic(&mut file, &dest) {
            return InstallResult::fail(e.to_string());
        }
        InstallResult {
            manifest_count: 1,
            ..Default::default()
        }
    }

    pub fn install_zip(
        &self,
        zip_path: &Path,
        app_id: i64,
        force_locked: bool,
        source: Option<&str>,
    ) -> InstallResult {
        let Some(st_dir) = self.st_plug_in_dir() else {
            return InstallResult::fail("Steam location not found. Set it in Settings.");
        };
        let Some(depot_dir) = self.depot_cache_dir() else {
            return InstallResult::fail("Steam location not found. Set it in Settings.");
        };
        let file = match fs::File::open(zip_path) {
            Ok(f) => f,
            Err(e) => {
                return InstallResult::fail(format!("Couldn't open the downloaded file. {e}"));
            }
        };
        let mut archive = match zip::ZipArchive::new(file) {
            Ok(a) => a,
            Err(e) => {
                return InstallResult::fail(format!("Couldn't open the downloaded file. {e}"));
            }
        };
        let _ = fs::create_dir_all(&st_dir);
        let _ = fs::create_dir_all(&depot_dir);
        let mut result = InstallResult::default();
        for i in 0..archive.len() {
            let mut entry = match archive.by_index(i) {
                Ok(e) => e,
                Err(_) => continue,
            };
            if entry.is_dir() {
                continue;
            }
            let full_name = entry.name().to_string();
            let Some(base) = Path::new(&full_name).file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let lower = base.to_ascii_lowercase();
            let is_lua = lower.ends_with(".lua");
            let is_manifest = lower.ends_with(".manifest");
            if !is_lua && !is_manifest {
                continue;
            }
            if is_manifest {
                let dest = depot_dir.join(base);
                // Always replace atomically: a previously interrupted, truncated
                // manifest must not survive as "already installed".
                match extract_entry_to_atomic(&mut entry, &dest) {
                    Ok(()) => result.manifest_count += 1,
                    Err(_) => result.failed.push(base.to_string()),
                }
                continue;
            }
            let dest = st_dir.join(format!("{app_id}.lua"));
            let tmp = std::env::temp_dir().join(format!(
                "vigilante_{}_{}.lua",
                std::process::id(),
                rand::random::<u64>()
            ));
            match extract_entry_to(&mut entry, &tmp) {
                Ok(()) => {
                    let build_id = lua::build_id_from_name(Path::new(base));
                    let keep_pins = force_locked || build_id.is_some();
                    let write_res = self.write_lua(&tmp, &dest, keep_pins);
                    let _ = fs::remove_file(&tmp);
                    match write_res {
                        Ok(()) => {
                            self.capture_installed(app_id, &dest, build_id.as_deref(), source);
                            result.lua_installed = true;
                            self.record_loaded(app_id);
                        }
                        Err(_) => result.failed.push(base.to_string()),
                    }
                }
                Err(_) => {
                    let _ = fs::remove_file(&tmp);
                    result.failed.push(base.to_string());
                }
            }
        }
        result
    }

    pub fn enumerate_installed(st_plug_in_dir: &Path) -> Vec<(i64, PathBuf)> {
        let Ok(entries) = fs::read_dir(st_plug_in_dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("lua") {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                if let Ok(id) = stem.parse::<i64>() {
                    out.push((id, path));
                }
            }
        }
        out
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = sibling_tmp_path(dest);
    let result = (|| -> io::Result<()> {
        let mut out = fs::File::create(&tmp)?;
        out.write_all(bytes)?;
        out.sync_all().ok();
        fs::rename(&tmp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn sibling_tmp_path(dest: &Path) -> std::path::PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(format!(
        ".tmp-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    std::path::PathBuf::from(s)
}

fn extract_entry_to_atomic<R: io::Read>(entry: &mut R, dest: &Path) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = sibling_tmp_path(dest);
    let result = (|| -> io::Result<()> {
        let mut out = fs::File::create(&tmp)?;
        io::copy(entry, &mut out)?;
        out.sync_all().ok();
        fs::rename(&tmp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn extract_entry_to<R: io::Read>(entry: &mut R, dest: &Path) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = fs::File::create(dest)?;
    io::copy(entry, &mut out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_install_extracts_lua_and_manifests() {
        let dir =
            std::env::temp_dir().join(format!("vigilante-installer-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("steam");
        fs::create_dir_all(root.join("config")).unwrap();
        fs::create_dir_all(root.join("depotcache")).unwrap();
        fs::write(root.join("steam.sh"), "#!/bin/sh\n").unwrap();

        let zip_path = dir.join("123.zip");
        fs::create_dir_all(&dir).unwrap();
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            use std::io::Write;
            zw.start_file("123.lua", opts).unwrap();
            zw.write_all(b"addappid(123)\nsetManifestid(123, \"42\")\n")
                .unwrap();
            zw.start_file("123_42.manifest", opts).unwrap();
            zw.write_all(b"PK\x03\x04fake").unwrap();
            zw.finish().unwrap();
        }
        let vault = LuaVault::with_root(dir.join("vault"), Some(root.join("config/stplug-in")));
        let cache = CacheService::from_path(dir.join("cache.json"));
        let lua_dir = steam::st_plug_in_dir(&root);
        let installer = LuaInstaller::new(Some(root.clone()), Some(lua_dir), true, vault, cache);
        let r = installer.install_zip(&zip_path, 123, false, None);
        assert!(r.ok(), "{r:?}");
        assert!(r.lua_installed);
        assert_eq!(r.manifest_count, 1);
        let lua = fs::read_to_string(root.join("config/stplug-in/123.lua")).unwrap();
        assert!(lua.contains("-- setManifestid(123"));
        assert!(root.join("depotcache/123_42.manifest").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn zip_install_replaces_truncated_existing_manifest_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "vigilante-installer-repair-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("steam");
        fs::create_dir_all(root.join("config")).unwrap();
        fs::create_dir_all(root.join("depotcache")).unwrap();
        fs::write(root.join("steam.sh"), "#!/bin/sh\n").unwrap();
        let manifest = root.join("depotcache/123_42.manifest");
        fs::write(&manifest, b"PK\x03\x04").unwrap(); // simulate old truncated file

        let zip_path = dir.join("123.zip");
        fs::create_dir_all(&dir).unwrap();
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            use std::io::Write;
            zw.start_file("123.lua", opts).unwrap();
            zw.write_all(b"addappid(123)\n").unwrap();
            zw.start_file("123_42.manifest", opts).unwrap();
            zw.write_all(b"PK\x03\x04complete-manifest-data").unwrap();
            zw.finish().unwrap();
        }
        let vault = LuaVault::with_root(dir.join("vault"), Some(root.join("config/stplug-in")));
        let cache = CacheService::from_path(dir.join("cache.json"));
        let lua_dir = steam::st_plug_in_dir(&root);
        let installer = LuaInstaller::new(Some(root.clone()), Some(lua_dir), true, vault, cache);
        let r = installer.install_zip(&zip_path, 123, false, None);
        assert!(r.ok(), "{r:?}");
        assert_eq!(
            fs::read(&manifest).unwrap(),
            b"PK\x03\x04complete-manifest-data"
        );
        assert!(fs::read_dir(root.join("depotcache"))
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".tmp-")));
        let _ = fs::remove_dir_all(&dir);
    }
}
