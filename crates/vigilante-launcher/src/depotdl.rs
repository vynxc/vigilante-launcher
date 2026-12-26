//! Native Linux integration for DepotDownloaderMod content downloads.
//!
//! Port of `LuaToolsGui.Services.DepotDownloaderService` plus depot selection
//! preparation from `ManifestJobFactory`. The Linux sidecar is bundled under
//! `vendor/depotdownloader` (framework-dependent .NET 10 build of
//! SteamAutoCracks/DepotDownloaderMod) and installed next to the app.

use std::collections::BTreeMap;
#[cfg(unix)]
use std::ffi::CString;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::api::ServiceError;
use crate::config;
use crate::core::AppCore;
use crate::http_util::{self, ProgressFn};
use crate::installer::LuaInstaller;
use crate::lua;
use crate::manifest;
use crate::models::{DepotSelection, DownloadedFile};
use crate::paths;
use crate::steam;

const SILENCE_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_CHUNK_DOWNLOADS: &str = "32";

#[derive(Debug, Clone)]
pub struct DepotTool {
    pub program: PathBuf,
    pub prefix_args: Vec<String>,
    pub dir: PathBuf,
}

fn tool_dir_candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(v) = std::env::var("VIGILANTE_DEPOT_DOWNLOADER") {
        let p = PathBuf::from(v);
        if p.is_dir() {
            dirs.push(p);
        } else if let Some(parent) = p.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    dirs.push(paths::config_dir().join("depotdownloader"));
    if let Some(data) = dirs::data_local_dir() {
        dirs.push(data.join("vigilante-launcher").join("depotdownloader"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("depotdownloader"));
            dirs.push(dir.to_path_buf());
            if let Some(prefix) = dir.parent() {
                dirs.push(
                    prefix
                        .join("share")
                        .join("vigilante-launcher")
                        .join("depotdownloader"),
                );
            }
            let mut anc = dir.parent();
            for _ in 0..4 {
                if let Some(a) = anc {
                    dirs.push(a.join("vendor").join("depotdownloader"));
                    anc = a.parent();
                } else {
                    break;
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("vendor").join("depotdownloader"));
    }
    dirs
}

fn dotnet_available() -> bool {
    std::process::Command::new("dotnet")
        .arg("--list-runtimes")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn find_tool() -> Option<DepotTool> {
    for dir in tool_dir_candidates() {
        let dll = dir.join("DepotDownloaderMod.dll");
        let exe = if cfg!(windows) {
            dir.join("DepotDownloaderMod.exe")
        } else {
            dir.join("DepotDownloaderMod")
        };
        if exe.exists() {
            return Some(DepotTool {
                program: exe,
                prefix_args: Vec::new(),
                dir,
            });
        }
        if dll.exists() && dotnet_available() {
            return Some(DepotTool {
                program: PathBuf::from("dotnet"),
                prefix_args: vec![dll.to_string_lossy().to_string()],
                dir,
            });
        }
        if dll.exists() {
            return Some(DepotTool {
                program: PathBuf::from("dotnet"),
                prefix_args: vec![dll.to_string_lossy().to_string()],
                dir,
            });
        }
    }
    None
}

/// Collects depot decryption keys from the active lua (active + disabled
/// entries) and falls back to Steam's `config.vdf`.
pub fn resolve_keys(core: &AppCore, app_id: i64) -> BTreeMap<i64, String> {
    let mut keys: BTreeMap<i64, String> = BTreeMap::new();
    if let Some(dir) = core.lua_dir() {
        let lua_path = dir.join(format!("{app_id}.lua"));
        if let Some(contents) = lua::parse_file(&lua_path, app_id) {
            for e in contents
                .entries
                .iter()
                .chain(contents.disabled_entries.iter())
            {
                if let Some(k) = &e.key {
                    if !k.is_empty() {
                        keys.insert(e.id, k.clone());
                    }
                }
            }
        }
    }
    if let Some(root) = core.valid_steam_root() {
        if let Ok(text) = std::fs::read_to_string(steam::config_vdf_path(&root)) {
            for (app, key) in steam::extract_decryption_keys(&text) {
                if let Ok(id) = app.parse::<i64>() {
                    keys.entry(id).or_insert(key);
                }
            }
        }
    }
    keys
}

pub fn write_keys_file(keys: &BTreeMap<i64, String>) -> Result<PathBuf, String> {
    let dir = paths::staging_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!(
        "depotkeys_{:016x}{:016x}.txt",
        rand::random::<u64>(),
        rand::random::<u64>()
    ));
    let mut text = String::new();
    for (depot, key) in keys {
        text.push_str(&format!("{depot};{key}\n"));
    }
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn resolve_manifest_path(core: &AppCore, depot_id: i64, manifest_id: &str) -> Option<PathBuf> {
    let root = core.valid_steam_root()?;
    for dir in [
        steam::depot_cache_dir(&root),
        steam::legacy_depot_cache_dir(&root),
    ] {
        let path = dir.join(format!("{depot_id}_{manifest_id}.manifest"));
        if path.exists() {
            return Some(path);
        }
    }
    None
}

pub fn cached_manifest_path(core: &AppCore, depot_id: i64, manifest_id: &str) -> Option<PathBuf> {
    let root = core.valid_steam_root()?;
    for dir in [
        steam::depot_cache_dir(&root),
        steam::legacy_depot_cache_dir(&root),
    ] {
        let path = dir.join(format!("{depot_id}_{manifest_id}.manifest"));
        if path.exists() {
            return Some(path);
        }
    }
    Some(steam::depot_cache_dir(&root).join(format!("{depot_id}_{manifest_id}.manifest")))
}

pub fn discard_cached_manifest(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Resolves a depot selection (shared depots, cached manifest, or API
/// manifest download) and returns `(manifest_path, size_on_disk)`.
pub async fn ensure_manifest(
    core: &AppCore,
    selection: &DepotSelection,
    progress: Option<ProgressFn>,
) -> Result<(PathBuf, i64), ServiceError> {
    let mut depot_id = selection.depot_id;
    let mut manifest_id = selection.manifest_id.clone();
    let mut size = selection.size;
    if manifest_id.is_none() {
        if let Some(from_app) = selection.from_app_id {
            if let Some(info) = core.depot_info.get(from_app).await {
                if let Some(d) = info.depots.into_iter().find(|d| d.id == depot_id) {
                    manifest_id = d.public_manifest_id;
                    size = d.size;
                }
            }
            if manifest_id.is_none() {
                return Err(ServiceError::Aborted {
                    message: "Couldn't get this depot's manifest.".into(),
                    is_cancellation: false,
                });
            }
        }
    }
    let Some(manifest_id) = manifest_id else {
        return Err(ServiceError::Aborted {
            message: "Couldn't get this depot's manifest.".into(),
            is_cancellation: false,
        });
    };
    if let Some(path) = resolve_manifest_path(core, depot_id, &manifest_id) {
        if manifest::matches(&path, depot_id, &manifest_id) {
            let info = manifest::try_read(&path);
            if let Some(info) = info {
                if info.size_on_disk > 0 {
                    size = info.size_on_disk;
                }
            }
            return Ok((path, size));
        }
        discard_cached_manifest(&path);
    }
    if let Some(path) = cached_manifest_path(core, depot_id, &manifest_id) {
        discard_cached_manifest(&path);
    }
    if core.auth.is_guest() {
        return Err(ServiceError::Aborted {
            message: "Sign in to download depots.".into(),
            is_cancellation: false,
        });
    }
    let downloaded = core
        .api
        .download_depot_manifest(depot_id, &manifest_id, progress)
        .await
        .map_err(|e| match e {
            ServiceError::Auth(_)
            | ServiceError::Api {
                status: Some(401), ..
            } => ServiceError::Aborted {
                message: "Sign in to download depots.".into(),
                is_cancellation: false,
            },
            other => other,
        })?;
    let staging = downloaded.file_path.clone();
    let result = (|| -> Result<PathBuf, String> {
        let mut manifest_path = staging.clone();
        if http_util::is_zip(&staging) {
            let tmp_dir =
                std::env::temp_dir().join(format!("vigilante-mf-{:016x}", rand::random::<u64>()));
            std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
            let extracted = tmp_dir.join(format!("{depot_id}_{manifest_id}.manifest"));
            let file = std::fs::File::open(&staging).map_err(|e| e.to_string())?;
            let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            let mut found = false;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
                if entry.is_dir() {
                    continue;
                }
                let mut out = std::fs::File::create(&extracted).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
                found = true;
                break;
            }
            if !found {
                return Err("Couldn't get this depot's manifest.".into());
            }
            manifest_path = extracted;
        }
        if !http_util::is_steam_manifest(&manifest_path) {
            return Err("Couldn't get this depot's manifest.".into());
        }
        let installer = LuaInstaller::new(
            core.valid_steam_root(),
            core.lua_dir(),
            core.settings.auto_update_apps(),
            core.vault(),
            core.cache.clone(),
        );
        let r = installer.install_manifest_file(&manifest_path);
        if r.error.is_some() || r.any_failed() {
            return Err(r
                .error
                .unwrap_or_else(|| "Couldn't get this depot's manifest.".into()));
        }
        resolve_manifest_path(core, depot_id, &manifest_id)
            .ok_or_else(|| "Couldn't get this depot's manifest.".to_string())
    })();
    http_util::delete_staged(&staging);
    let path = result.map_err(|message| ServiceError::Aborted {
        message,
        is_cancellation: false,
    })?;
    if let Some(info) = manifest::try_read(&path) {
        if info.size_on_disk > 0 {
            size = info.size_on_disk;
        }
    }
    let _ = &mut depot_id;
    Ok((path, size))
}

pub fn free_space_for(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        probe = probe.parent()?.to_path_buf();
        if probe.as_os_str().is_empty() {
            return None;
        }
    }
    #[cfg(unix)]
    {
        let c = CString::new(probe.to_string_lossy().as_bytes()).ok()?;
        unsafe {
            let mut stat: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut stat) == 0 {
                Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
            } else {
                None
            }
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let mut wide: Vec<u16> = probe.as_os_str().encode_wide().collect();
        wide.push(0);
        let mut free = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok =
            unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
        let _ = (total, total_free);
        (ok != 0).then_some(free)
    }
}

pub fn has_downloaded_content(dir: &Path) -> bool {
    dir.join(".DepotDownloader").is_dir()
}

pub struct DepotRunCallbacks<'a> {
    pub progress: Option<&'a (dyn Fn(f64) + Send + Sync)>,
    pub phase: Option<&'a (dyn Fn(&str) + Send + Sync)>,
    pub created_file: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

#[derive(Debug, Clone)]
pub struct DepotRunResult {
    pub ok: bool,
    pub error: Option<String>,
}

fn progress_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*([0-9]+(?:\.[0-9]+)?)%\s+(.+)$").unwrap())
}

fn phase_of(line: &str) -> Option<&'static str> {
    if line.starts_with("Pre-allocating ") {
        Some("Pre-allocating")
    } else if line.starts_with("Validating ") {
        Some("Validating")
    } else if line.starts_with("Downloading depot ") && line.ends_with(" manifest") {
        Some("Manifest")
    } else if line.starts_with("Downloading depot ") {
        Some("Downloading")
    } else {
        None
    }
}

/// Runs DepotDownloaderMod for one depot. Cancels by killing the child.
#[allow(clippy::too_many_arguments)]
pub async fn run_depot(
    _core: &AppCore,
    app_id: i64,
    depot_id: i64,
    manifest_id: &str,
    manifest_path: &Path,
    keys_file: &Path,
    out_dir: &Path,
    validate: bool,
    callbacks: DepotRunCallbacks<'_>,
    cancel: CancellationToken,
) -> DepotRunResult {
    let Some(tool) = find_tool() else {
        return DepotRunResult {
            ok: false,
            error: Some("tool".into()),
        };
    };
    if let Err(e) = std::fs::create_dir_all(out_dir) {
        return DepotRunResult {
            ok: false,
            error: Some(e.to_string()),
        };
    }
    let mut cmd = tokio::process::Command::new(&tool.program);
    for a in &tool.prefix_args {
        cmd.arg(a);
    }
    let manifest_file = manifest_path.to_string_lossy().to_string();
    cmd.args([
        "-app",
        &app_id.to_string(),
        "-depot",
        &depot_id.to_string(),
        "-manifest",
        manifest_id,
        "-depotkeys",
        &keys_file.to_string_lossy(),
        "-manifestfile",
        &manifest_file,
        "-dir",
        &out_dir.to_string_lossy(),
        "-max-downloads",
        MAX_CHUNK_DOWNLOADS,
    ]);
    if validate {
        cmd.arg("-validate");
    }
    cmd.current_dir(&tool.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return DepotRunResult {
                ok: false,
                error: Some(e.to_string()),
            };
        }
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill().await;
        return DepotRunResult {
            ok: false,
            error: Some("spawn".into()),
        };
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill().await;
        return DepotRunResult {
            ok: false,
            error: Some("spawn".into()),
        };
    };
    let (line_tx, mut line_rx) = tokio::sync::mpsc::unbounded_channel::<(bool, String)>();
    let out_tx = line_tx.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if out_tx.send((false, line)).is_err() {
                break;
            }
        }
    });
    let err_tx = line_tx.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if err_tx.send((true, line)).is_err() {
                break;
            }
        }
    });
    drop(line_tx);

    let mut last_activity = Instant::now();
    let mut last_phase: Option<&'static str> = None;
    let mut last_line: Option<String> = None;
    let mut last_error: Option<String> = None;
    let mut timed_out = false;
    let mut cancelled = false;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                cancelled = true;
                let _ = child.kill().await;
                break;
            }
            msg = line_rx.recv() => {
                match msg {
                    Some((is_err, line)) => {
                        last_activity = Instant::now();
                        if is_err {
                            let trimmed = line.trim().to_string();
                            if !trimmed.is_empty() {
                                last_error = Some(trimmed);
                            }
                            continue;
                        }
                        if let Some(cap) = progress_regex().captures(&line) {
                            if let Ok(pct) = cap[1].parse::<f64>() {
                                if last_phase != Some("Downloading") {
                                    last_phase = Some("Downloading");
                                    if let Some(cb) = callbacks.phase {
                                        cb("Downloading");
                                    }
                                }
                                if let Some(cb) = callbacks.progress {
                                    cb((pct / 100.0).clamp(0.0, 1.0));
                                }
                            }
                        } else {
                            let trimmed = line.trim().to_string();
                            if let Some(created) = trimmed.strip_prefix("Pre-allocating ") {
                                let created = created.trim();
                                if !created.is_empty() {
                                    if let Some(cb) = callbacks.created_file {
                                        cb(created.to_string());
                                    }
                                }
                            }
                            if let Some(phase) = phase_of(&trimmed) {
                                if last_phase != Some(phase) {
                                    last_phase = Some(phase);
                                    if let Some(cb) = callbacks.phase {
                                        cb(phase);
                                    }
                                }
                            }
                            if !trimmed.is_empty() && !trimmed.starts_with("at ") {
                                last_line = Some(trimmed);
                            }
                        }
                    }
                    None => break,
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                if last_activity.elapsed() > SILENCE_TIMEOUT {
                    timed_out = true;
                    let _ = child.kill().await;
                    break;
                }
            }
        }
    }
    let status = child.wait().await;
    if cancelled {
        return DepotRunResult {
            ok: false,
            error: Some("cancelled".into()),
        };
    }
    if timed_out {
        return DepotRunResult {
            ok: false,
            error: Some("timeout".into()),
        };
    }
    match status {
        Ok(st) if st.success() => {
            if let Some(cb) = callbacks.progress {
                cb(1.0);
            }
            DepotRunResult {
                ok: true,
                error: None,
            }
        }
        Ok(st) => {
            let msg = last_error
                .or(last_line)
                .unwrap_or_else(|| format!("exit {}", st.code().unwrap_or(-1)));
            let msg = if msg.len() > 300 {
                msg[..300].to_string()
            } else {
                msg
            };
            DepotRunResult {
                ok: false,
                error: Some(msg),
            }
        }
        Err(e) => DepotRunResult {
            ok: false,
            error: Some(e.to_string()),
        },
    }
}

/// Downloads selected depots, preparing manifests first. Returns number done.
#[allow(clippy::too_many_arguments)]
pub async fn download_depots(
    core: &AppCore,
    app_id: i64,
    game_name: &str,
    selections: &[DepotSelection],
    out_dir: &Path,
    cancel: CancellationToken,
    progress: &(dyn Fn(i64, Option<i64>) + Send + Sync),
    phase: &(dyn Fn(String) + Send + Sync),
    on_depot_done: &(dyn Fn(i64) + Send + Sync),
) -> Result<usize, ServiceError> {
    let keys = resolve_keys(core, app_id);
    if keys.is_empty() {
        return Err(ServiceError::Aborted {
            message: "No decryption keys found for this game.".into(),
            is_cancellation: false,
        });
    }
    if find_tool().is_none() {
        return Err(ServiceError::Aborted {
            message: "Couldn't get the depot downloader.".into(),
            is_cancellation: false,
        });
    }
    let out_existed = out_dir.exists();
    tokio::fs::create_dir_all(out_dir)
        .await
        .map_err(|e| ServiceError::Aborted {
            message: e.to_string(),
            is_cancellation: false,
        })?;
    let keys_file = write_keys_file(&keys).map_err(|e| ServiceError::Aborted {
        message: e.to_string(),
        is_cancellation: false,
    })?;
    let result = async {
        let mut resolved: Vec<(DepotSelection, PathBuf, i64, Vec<u8>)> = Vec::new();
        for (idx, sel) in selections.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(ServiceError::Aborted {
                    message: "Cancelled by user.".into(),
                    is_cancellation: true,
                });
            }
            let step = format!("Preparing · {} of {}", idx + 1, selections.len());
            phase(step.clone());
            let (path, size) = ensure_manifest(core, sel, None).await?;
            let Some(manifest_id) = sel.manifest_id.clone().or_else(|| {
                manifest::try_read(&path).and_then(|info| {
                    if info.depot_id == sel.depot_id {
                        Some(info.gid_manifest.to_string())
                    } else {
                        None
                    }
                })
            }) else {
                return Err(ServiceError::Aborted {
                    message: "Couldn't get this depot's manifest.".to_string(),
                    is_cancellation: false,
                });
            };
            let key_hex = keys.get(&sel.depot_id).cloned().unwrap_or_default();
            let key_bytes = hex::decode(&key_hex).unwrap_or_default();
            if key_bytes.len() != 32 || !manifest::key_looks_valid(&path, &key_bytes) {
                return Err(ServiceError::Aborted {
                    message: format!("The decryption key for depot {} is wrong.", sel.depot_id),
                    is_cancellation: false,
                });
            }
            let _ = manifest_id;
            resolved.push((sel.clone(), path, size.max(0), key_bytes));
        }
        let total_size: i64 = resolved.iter().map(|(_, _, size, _)| *size).sum();
        if total_size > 0 {
            if let Some(free) = free_space_for(out_dir) {
                if (free as i64) < total_size {
                    return Err(ServiceError::Aborted {
                        message: format!(
                            "Not enough disk space: needs {}, only {} free.",
                            format_size(total_size),
                            format_size(free as i64)
                        ),
                        is_cancellation: false,
                    });
                }
            }
        }
        let mut done_bytes: i64 = 0;
        let mut done_count = 0usize;
        for (idx, (sel, path, size, key_bytes)) in resolved.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(ServiceError::Aborted {
                    message: "Cancelled by user.".into(),
                    is_cancellation: true,
                });
            }
            let step = format!("Depots · {} of {}", idx + 1, resolved.len());
            phase(step.clone());
            if *size > 0 {
                if let Some(free) = free_space_for(out_dir) {
                    if (free as i64) < *size {
                        return Err(ServiceError::Aborted {
                            message: format!(
                                "Not enough disk space: needs {}, only {} free.",
                                format_size(*size),
                                format_size(free as i64)
                            ),
                            is_cancellation: false,
                        });
                    }
                }
            }
            let manifest_id = manifest::try_read(path)
                .map(|i| i.gid_manifest.to_string())
                .unwrap_or_default();
            let base_bytes = done_bytes;
            let total = total_size.max(1);
            let phase_cb = |ph: &str| {
                let labels = match ph {
                    "Pre-allocating" => "allocating files",
                    "Validating" => "checking existing files",
                    "Manifest" => "fetching manifest",
                    _ => "",
                };
                if labels.is_empty() {
                    phase(step.clone());
                } else {
                    phase(format!("{step} · {labels}"));
                }
            };
            let progress_cb = |f: f64| {
                progress(base_bytes + (f * *size as f64) as i64, Some(total));
            };
            let callbacks = DepotRunCallbacks {
                progress: Some(&progress_cb),
                phase: Some(&phase_cb),
                created_file: None,
            };
            let validate = out_existed || idx > 0;
            let _ = key_bytes;
            let run = run_depot(
                core,
                app_id,
                sel.depot_id,
                &manifest_id,
                path,
                &keys_file,
                out_dir,
                validate,
                callbacks,
                cancel.clone(),
            )
            .await;
            if !run.ok {
                let err = run.error.unwrap_or_default();
                if err == "cancelled" {
                    return Err(ServiceError::Aborted {
                        message: "Cancelled by user.".into(),
                        is_cancellation: true,
                    });
                }
                return Err(ServiceError::Aborted {
                    message: if err == "tool" {
                        "Couldn't get the depot downloader.".into()
                    } else {
                        format!("Depot {} failed: {}", sel.depot_id, err)
                    },
                    is_cancellation: false,
                });
            }
            done_bytes += *size;
            done_count += 1;
            progress(done_bytes, Some(total));
            on_depot_done(sel.depot_id);
        }
        let _ = game_name;
        let _ = config::APP_VERSION;
        Ok(done_count)
    }
    .await;
    http_util::delete_staged(&keys_file);
    result
}

fn format_size(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut idx = 0;
    while value >= 1024.0 && idx < units.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{}{}", value as i64, units[idx])
    } else {
        format!("{:.1} {}", value, units[idx])
    }
}

pub fn downloaded_file_for_dir(out_dir: &Path, game_name: &str) -> DownloadedFile {
    DownloadedFile {
        file_path: out_dir.to_path_buf(),
        file_name: game_name.to_string(),
    }
}
