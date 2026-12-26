use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_DIR_NAME: &str = "vigilante-launcher";

/// Config/data directory. On Windows the app used `%APPDATA%\LuaToolsGui`;
/// on Linux we follow the XDG base directory spec.
pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("VIGILANTE_CONFIG_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR_NAME)
}

pub fn ensure_config_dir() -> std::io::Result<PathBuf> {
    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn vault_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("VIGILANTE_VAULT_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    config_dir().join("luavault")
}

pub fn details_dir() -> PathBuf {
    config_dir().join("details")
}

/// Local metadata caches used to keep pages populated while offline.
pub fn metadata_cache_dir() -> PathBuf {
    config_dir().join("cache").join("metadata")
}

/// Downloaded cover/header images are kept on disk keyed by URL hash.
pub fn media_cache_dir() -> PathBuf {
    config_dir().join("cache").join("media")
}

pub fn cached_media_path(url: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(url.as_bytes());
    media_cache_dir().join(format!("{}.img", hex::encode(digest)))
}

pub fn plugin_dir() -> PathBuf {
    config_dir().join("plugin")
}

pub fn staging_dir() -> PathBuf {
    std::env::temp_dir()
        .join("vigilante-launcher")
        .join("downloads")
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Write via a sibling temporary file and rename so a crash cannot leave a
/// truncated config file behind. Mirrors the Windows atomic-save pattern.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = PathBuf::from(format!(
        "{}.tmp-{}-{}",
        path.display(),
        std::process::id(),
        rand::random::<u64>()
    ));
    let result = (|| -> std::io::Result<()> {
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all().ok();
        }
        if path.exists() {
            let bak = PathBuf::from(format!("{}.bak", path.display()));
            let _ = fs::copy(path, bak);
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn atomic_write_text(path: &Path, text: &str) -> std::io::Result<()> {
    atomic_write_bytes(path, text.as_bytes())
}

/// Write a private file readable only by the current user (auth tokens).
pub fn atomic_write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::fs::PermissionsExt;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = PathBuf::from(format!("{}.tmp", path.display()));
        {
            let mut f = fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all().ok();
        }
        fs::rename(&tmp, path)?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        atomic_write_bytes(path, bytes)
    }
}

/// Remove files under the shared download staging folder older than 24h.
pub fn sweep_staging() {
    let dir = staging_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let cutoff = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs().saturating_sub(24 * 3600))
        .unwrap_or(0);
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if modified < cutoff {
            let _ = fs::remove_file(entry.path());
        }
    }
}
