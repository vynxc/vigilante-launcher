//! Download queue and history. Functional port of `DownloadQueue`,
//! `ManifestJobFactory` and `HttpFileDownloader`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::api::ServiceError;
use crate::core::AppCore;
use crate::depotdl;
use crate::fixes;
use crate::freebooter;
use crate::http_util::{self, ProgressFn};
use crate::installer::{InstallResult, LuaInstaller};
use crate::lua::{self, LuaEntry};
use crate::models::{DownloadHistoryRecord, DownloadStatus, DownloadedFile};
use crate::paths;
use crate::sources;
use crate::steam;

#[derive(Debug, Clone)]
pub enum JobSpec {
    Manifest {
        app_id: i64,
        game_name: Option<String>,
        source: String,
        needs_key: bool,
        confirm_overwrite: bool,
    },
    Dlc {
        app_id: i64,
        base_app_id: String,
        game_name: Option<String>,
    },
    DenuvoManifest {
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
    },
    DenuvoFix {
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
    },
    DenuvoFixUrl {
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
        url: String,
    },
    Depot {
        app_id: i64,
        game_name: String,
        selections: Vec<crate::models::DepotSelection>,
        out_dir: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct OverwriteDiff {
    pub added: Vec<LuaEntry>,
    pub removed: Vec<LuaEntry>,
}

impl OverwriteDiff {
    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct DownloadItemView {
    pub id: String,
    pub kind: String,
    pub dedupe_key: String,
    pub app_id: i64,
    pub title: String,
    pub subtitle: String,
    pub status: DownloadStatus,
    pub bytes_read: i64,
    pub total_bytes: Option<i64>,
    pub detail: Option<String>,
    pub message: Option<String>,
    pub installed_path: Option<String>,
    pub output_path: Option<String>,
    pub diff: Option<OverwriteDiff>,
    pub job: JobSpec,
}

impl DownloadItemView {
    pub fn reveal_path(&self) -> Option<&str> {
        self.installed_path
            .as_deref()
            .or(self.output_path.as_deref())
    }
    pub fn percent(&self) -> f32 {
        match self.total_bytes {
            Some(total) if total > 0 => {
                (self.bytes_read as f32 / total as f32 * 100.0).clamp(0.0, 100.0)
            }
            _ => 0.0,
        }
    }
}

struct QueueState {
    items: Vec<DownloadItemView>,
    history: Vec<DownloadHistoryRecord>,
}

#[derive(Clone)]
pub struct DownloadManager {
    pub core: AppCore,
    state: Arc<Mutex<QueueState>>,
    cancels: Arc<Mutex<HashMap<String, CancellationToken>>>,
    confirms: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    pause_flags: Arc<Mutex<std::collections::HashSet<String>>>,
    runtime: Arc<Mutex<Option<tokio::runtime::Handle>>>,
}

impl DownloadManager {
    pub fn new(core: AppCore) -> Self {
        let mut history = core.cache.download_history();
        history.sort_by_key(|a| std::cmp::Reverse(a.completed_at_ms));
        Self {
            core,
            state: Arc::new(Mutex::new(QueueState {
                items: Vec::new(),
                history,
            })),
            cancels: Arc::new(Mutex::new(HashMap::new())),
            confirms: Arc::new(Mutex::new(HashMap::new())),
            pause_flags: Arc::new(Mutex::new(std::collections::HashSet::new())),
            runtime: Arc::new(Mutex::new(tokio::runtime::Handle::try_current().ok())),
        }
    }

    /// Bind the Tokio runtime that should own download jobs. The GUI calls
    /// this from the UI thread, where no runtime is entered.
    pub fn bind_runtime(&self, handle: tokio::runtime::Handle) {
        *self.runtime.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    fn spawn_job<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(handle) = self
            .runtime
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            handle.spawn(fut);
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(fut);
            return;
        }
        static FALLBACK_RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> =
            std::sync::OnceLock::new();
        let rt = FALLBACK_RUNTIME.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("download runtime")
        });
        rt.spawn(fut);
    }

    pub fn items(&self) -> Vec<DownloadItemView> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .clone()
    }

    pub fn history(&self) -> Vec<DownloadHistoryRecord> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .history
            .clone()
    }

    pub fn active_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .iter()
            .filter(|i| i.status.is_active())
            .count()
    }

    pub fn get(&self, id: &str) -> Option<DownloadItemView> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .iter()
            .find(|i| i.id == id)
            .cloned()
    }

    fn describe_job(job: &JobSpec) -> (String, String, i64, String, String) {
        match job {
            JobSpec::Manifest {
                app_id,
                game_name,
                source,
                ..
            } => (
                "Manifest".into(),
                format!("manifest:{app_id}"),
                *app_id,
                game_name.clone().unwrap_or_else(|| app_id.to_string()),
                source_display_name(source),
            ),
            JobSpec::Dlc {
                app_id, game_name, ..
            } => (
                "Dlc".into(),
                format!("dlc:{app_id}"),
                *app_id,
                game_name.clone().unwrap_or_else(|| app_id.to_string()),
                "DLC".into(),
            ),
            JobSpec::DenuvoManifest {
                app_id,
                fix_id,
                game_name,
                ..
            } => (
                "DenuvoManifest".into(),
                format!("denuvo:{fix_id}:manifest"),
                *app_id,
                game_name.clone(),
                "Denuvo manifest".into(),
            ),
            JobSpec::DenuvoFix {
                app_id,
                fix_id,
                game_name,
                ..
            } => (
                "DenuvoFix".into(),
                format!("denuvo:{fix_id}:fix"),
                *app_id,
                game_name.clone(),
                "Denuvo fix".into(),
            ),
            JobSpec::DenuvoFixUrl {
                app_id,
                fix_id,
                game_name,
                ..
            } => (
                "DenuvoFix".into(),
                format!("denuvo:{fix_id}:fix"),
                *app_id,
                game_name.clone(),
                "Denuvo fix".into(),
            ),
            JobSpec::Depot {
                app_id, game_name, ..
            } => (
                "Depot".into(),
                format!("depot:{app_id}"),
                *app_id,
                game_name.clone(),
                "Depot files".into(),
            ),
        }
    }

    pub fn enqueue(&self, job: JobSpec) -> String {
        let (kind, dedupe_key, app_id, title, subtitle) = Self::describe_job(&job);
        {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = state
                .items
                .iter()
                .find(|i| i.status.is_active() && i.dedupe_key.eq_ignore_ascii_case(&dedupe_key))
            {
                return existing.id.clone();
            }
        }
        let id = format!(
            "{:016x}{:016x}",
            rand::random::<u64>(),
            rand::random::<u64>()
        );
        let item = DownloadItemView {
            id: id.clone(),
            kind,
            dedupe_key,
            app_id,
            title,
            subtitle,
            status: DownloadStatus::Queued,
            bytes_read: 0,
            total_bytes: None,
            detail: None,
            message: None,
            installed_path: None,
            output_path: None,
            diff: None,
            job: job.clone(),
        };
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.items.push(item);
        }
        let token = CancellationToken::new();
        {
            let mut cancels = self.cancels.lock().unwrap_or_else(|e| e.into_inner());
            cancels.insert(id.clone(), token.clone());
        }
        let manager = self.clone();
        let task_id = id.clone();
        self.spawn_job(async move {
            manager.run_job(task_id, job, token).await;
        });
        id
    }

    pub fn confirm_overwrite(&self, id: &str, ok: bool) {
        let sender = self
            .confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        if let Some(tx) = sender {
            let _ = tx.send(ok);
        }
    }

    pub fn cancel(&self, id: &str) {
        let paused = self
            .get(id)
            .map(|i| i.status == DownloadStatus::Paused)
            .unwrap_or(false);
        if paused {
            self.pause_flags
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
            self.finish(
                id,
                DownloadStatus::Cancelled,
                Some("Cancelled by user.".into()),
                None,
                None,
                self.current_bytes(id),
            );
            return;
        }
        let token = self
            .cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        if let Some(token) = token {
            token.cancel();
        }
        self.confirm_overwrite(id, false);
    }

    pub fn pause(&self, id: &str) {
        let can_pause = self
            .get(id)
            .map(|i| {
                i.kind == "Depot"
                    && matches!(
                        i.status,
                        DownloadStatus::Downloading | DownloadStatus::Queued
                    )
            })
            .unwrap_or(false);
        if !can_pause {
            return;
        }
        self.pause_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string());
        let token = self
            .cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        if let Some(token) = token {
            token.cancel();
        }
    }

    pub fn resume(&self, id: &str) -> Option<String> {
        let job = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let item = state.items.iter_mut().find(|i| i.id == id)?;
            if item.status != DownloadStatus::Paused {
                return None;
            }
            item.status = DownloadStatus::Queued;
            item.detail = None;
            item.message = None;
            item.diff = None;
            item.job.clone()
        };
        self.pause_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        let token = CancellationToken::new();
        self.cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.to_string(), token.clone());
        let manager = self.clone();
        let task_id = id.to_string();
        self.spawn_job(async move {
            manager.run_job(task_id, job, token).await;
        });
        Some(id.to_string())
    }

    fn is_pause_requested(&self, id: &str) -> bool {
        self.pause_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(id)
    }

    pub fn remove(&self, id: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = state.items.iter().position(|i| i.id == id) {
            if !state.items[pos].status.is_active() {
                state.items.remove(pos);
            }
        }
    }

    pub fn retry(&self, id: &str) -> Option<String> {
        let job = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let pos = state
                .items
                .iter()
                .position(|i| i.id == id && !i.status.is_active())?;
            let item = state.items.remove(pos);
            item.job
        };
        Some(self.enqueue(job))
    }

    pub fn clear_history(&self) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.history.clear();
        }
        self.core.cache.save_download_history(Vec::new());
    }

    fn update_item<F: FnOnce(&mut DownloadItemView)>(&self, id: &str, f: F) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(item) = state.items.iter_mut().find(|i| i.id == id) {
            f(item);
        }
    }

    fn set_status(&self, id: &str, status: DownloadStatus, detail: Option<String>) {
        self.update_item(id, |i| {
            i.status = status;
            if detail.is_some() {
                i.detail = detail;
            }
        });
    }

    fn finish(
        &self,
        id: &str,
        status: DownloadStatus,
        message: Option<String>,
        installed_path: Option<String>,
        output_path: Option<String>,
        bytes: i64,
    ) {
        let record = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(pos) = state.items.iter().position(|i| i.id == id) else {
                return;
            };
            let item = &mut state.items[pos];
            if !item.status.is_active() {
                return;
            }
            item.status = status;
            item.message = message.clone();
            item.installed_path = installed_path.clone();
            item.output_path = output_path.clone();
            item.bytes_read = bytes.max(item.bytes_read);
            item.detail = None;
            let record = DownloadHistoryRecord {
                id: item.id.clone(),
                kind: item.kind.clone(),
                app_id: item.app_id,
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                bytes: item.bytes_read,
                status: status.as_str().to_string(),
                message: message.clone(),
                completed_at_ms: paths::now_unix_ms(),
                reveal_path: item.installed_path.clone().or(item.output_path.clone()),
            };
            state.history.insert(0, record.clone());
            state.history.truncate(100);
            let history = state.history.clone();
            drop(state);
            self.core.cache.save_download_history(history);
            record
        };
        let _ = record;
        self.cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        self.confirms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    fn installer(&self) -> LuaInstaller {
        LuaInstaller::new(
            self.core.valid_steam_root(),
            self.core.lua_dir(),
            self.core.settings.auto_update_apps(),
            self.core.vault(),
            self.core.cache.clone(),
        )
    }

    async fn run_job(&self, id: String, job: JobSpec, token: CancellationToken) {
        let progress: ProgressFn = {
            let manager = self.clone();
            let id = id.clone();
            Arc::new(move |bytes, total| {
                manager.update_item(&id, |i| {
                    i.bytes_read = bytes;
                    if total.is_some() {
                        i.total_bytes = total;
                    }
                });
            })
        };

        match job {
            JobSpec::Manifest {
                app_id,
                game_name,
                source,
                needs_key,
                confirm_overwrite,
            } => {
                self.run_manifest(
                    &id,
                    app_id,
                    game_name,
                    source,
                    needs_key,
                    confirm_overwrite,
                    progress,
                    token,
                )
                .await;
            }
            JobSpec::Dlc {
                app_id,
                base_app_id,
                game_name,
            } => {
                self.run_dlc(&id, app_id, base_app_id, game_name, progress, token)
                    .await;
            }
            JobSpec::DenuvoManifest {
                app_id,
                fix_id,
                game_name,
                fallback_name,
            } => {
                self.run_denuvo_manifest(
                    &id,
                    app_id,
                    fix_id,
                    game_name,
                    fallback_name,
                    progress,
                    token,
                )
                .await;
            }
            JobSpec::DenuvoFix {
                app_id,
                fix_id,
                game_name,
                fallback_name,
            } => {
                self.run_denuvo_fix(
                    &id,
                    app_id,
                    fix_id,
                    game_name,
                    fallback_name,
                    progress,
                    token,
                )
                .await;
            }
            JobSpec::DenuvoFixUrl {
                app_id,
                fix_id,
                game_name,
                fallback_name,
                url,
            } => {
                self.run_denuvo_fix_url(
                    &id,
                    app_id,
                    fix_id,
                    game_name,
                    fallback_name,
                    url,
                    progress,
                    token,
                )
                .await;
            }
            JobSpec::Depot {
                app_id,
                game_name,
                selections,
                out_dir,
            } => {
                self.run_depot_job(&id, app_id, game_name, selections, out_dir, token)
                    .await;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_manifest(
        &self,
        id: &str,
        app_id: i64,
        game_name: Option<String>,
        source: String,
        needs_key: bool,
        confirm_overwrite: bool,
        progress: ProgressFn,
        token: CancellationToken,
    ) {
        self.set_status(id, DownloadStatus::Downloading, None);
        let game_title = game_name.clone().unwrap_or_else(|| app_id.to_string());
        let fut = async {
            sources::download_by_name(
                &self.core.api,
                &self.core.hubcap,
                &self.core.settings,
                &source,
                needs_key,
                &app_id.to_string(),
                game_name.as_deref(),
                Some(progress.clone()),
            )
            .await
        };
        let file = tokio::select! {
            _ = token.cancelled() => {
                self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                return;
            }
            res = fut => match res {
                Ok(f) => f,
                Err(e) => {
                    self.fail_from_error(id, &e, token.is_cancelled());
                    return;
                }
            }
        };
        if token.is_cancelled() {
            http_util::delete_staged(&file.file_path);
            self.finish(
                id,
                DownloadStatus::Cancelled,
                Some("Cancelled by user.".into()),
                None,
                None,
                self.current_bytes(id),
            );
            return;
        }
        if confirm_overwrite {
            if let Some(existing) = self.installer().read_installed_lua(app_id) {
                let new_lua = if http_util::is_zip(&file.file_path) {
                    lua::parse_lua_from_zip(&file.file_path, app_id)
                } else {
                    lua::parse_file(&file.file_path, app_id)
                };
                if let Some(new_lua) = new_lua {
                    let old = lua::parse_file(&existing, app_id);
                    let diff = lua::diff(old.as_ref(), &new_lua);
                    let overwrite = OverwriteDiff {
                        added: diff.added.clone(),
                        removed: diff.removed.clone(),
                    };
                    let (tx, rx) = oneshot::channel::<bool>();
                    {
                        let mut confirms = self.confirms.lock().unwrap_or_else(|e| e.into_inner());
                        confirms.insert(id.to_string(), tx);
                    }
                    self.update_item(id, |item| {
                        item.status = DownloadStatus::AwaitingConfirmation;
                        item.diff = Some(overwrite);
                        item.detail = Some("Review changes".into());
                    });
                    let answer = tokio::select! {
                        _ = token.cancelled() => false,
                        r = rx => r.unwrap_or(false),
                    };
                    self.confirms
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                    if !answer || token.is_cancelled() {
                        http_util::delete_staged(&file.file_path);
                        self.finish(
                            id,
                            DownloadStatus::Cancelled,
                            Some("Install cancelled. Existing files left unchanged.".into()),
                            None,
                            None,
                            self.current_bytes(id),
                        );
                        return;
                    }
                }
            }
        }
        self.install_manifest_file(
            id,
            &file,
            app_id,
            &game_title,
            &source,
            false,
            token.is_cancelled(),
            false,
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_manifest_file(
        &self,
        id: &str,
        file: &DownloadedFile,
        app_id: i64,
        game_title: &str,
        source: &str,
        force_locked: bool,
        cancelled: bool,
        denuvo: bool,
    ) {
        self.set_status(id, DownloadStatus::Installing, None);
        let installer = self.installer();
        let file_path = file.file_path.clone();
        let game_title_owned = game_title.to_string();
        let source_owned = source.to_string();
        let is_zip = http_util::is_zip(&file_path);
        let result: std::result::Result<(String, Option<String>), String> =
            tokio::task::spawn_blocking(move || {
                let r: InstallResult = if is_zip {
                    installer.install_zip(
                        &file_path,
                        app_id,
                        force_locked,
                        if denuvo {
                            None
                        } else {
                            Some(source_owned.as_str())
                        },
                    )
                } else {
                    installer.install_lua_file(
                        &file_path,
                        app_id,
                        force_locked,
                        if denuvo {
                            None
                        } else {
                            Some(source_owned.as_str())
                        },
                    )
                };
                let installed = installer
                    .read_installed_lua(app_id)
                    .map(|p| p.to_string_lossy().to_string());
                if let Some(err) = r.error {
                    return Err(err);
                }
                if r.any_failed() {
                    return Err(format!("{} file(s) failed to install.", r.failed.len()));
                }
                let msg = if denuvo {
                    format!("{game_title_owned} manifest installed.")
                } else if r.manifest_count > 0 {
                    format!(
                        "Added {game_title_owned}. {} manifest(s) installed.",
                        r.manifest_count
                    )
                } else {
                    format!("Added {game_title_owned}. Steam will fetch manifests.")
                };
                Ok((msg, installed))
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()));
        http_util::delete_staged(&file.file_path);
        if cancelled {
            self.finish(
                id,
                DownloadStatus::Cancelled,
                Some("Cancelled by user.".into()),
                None,
                None,
                self.current_bytes(id),
            );
            return;
        }
        match result {
            Ok((msg, installed)) => {
                if self.core.uses_freebooter() && installed.is_some() {
                    freebooter::add_entry(app_id, Some(game_title));
                    // If the game is already installed (re-adding / updating a
                    // manifest), strip SteamStub right away. New Steam installs
                    // are handled automatically by the injector watcher and
                    // pre-launch hook.
                    if let Some(dir) = self
                        .core
                        .valid_steam_root()
                        .and_then(|root| steam::get_install_dir(&root, app_id))
                    {
                        let _ = tokio::task::spawn_blocking(move || {
                            freebooter::remove_steamstub_in_dir(&dir)
                        })
                        .await;
                    }
                }
                self.finish(
                    id,
                    DownloadStatus::Completed,
                    Some(msg),
                    installed,
                    None,
                    self.current_bytes(id),
                );
            }
            Err(msg) => {
                self.finish(
                    id,
                    DownloadStatus::Failed,
                    Some(msg),
                    None,
                    None,
                    self.current_bytes(id),
                );
            }
        }
    }

    async fn run_dlc(
        &self,
        id: &str,
        app_id: i64,
        base_app_id: String,
        game_name: Option<String>,
        progress: ProgressFn,
        token: CancellationToken,
    ) {
        self.set_status(id, DownloadStatus::Downloading, None);
        let game_title = game_name.clone().unwrap_or_else(|| app_id.to_string());
        let app_id_text = app_id.to_string();
        let fut = self.core.api.generate_dlc(
            &app_id_text,
            &base_app_id,
            game_name.as_deref(),
            Some(progress),
        );
        let file = tokio::select! {
            _ = token.cancelled() => {
                self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                return;
            }
            res = fut => match res {
                Ok(f) => f,
                Err(e) => {
                    self.fail_from_error(id, &e, token.is_cancelled());
                    return;
                }
            }
        };
        self.install_manifest_file(
            id,
            &file,
            app_id,
            &game_title,
            "DLC",
            false,
            token.is_cancelled(),
            false,
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_denuvo_manifest(
        &self,
        id: &str,
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
        progress: ProgressFn,
        token: CancellationToken,
    ) {
        self.set_status(id, DownloadStatus::Downloading, None);
        let fut =
            self.core
                .api
                .download_denuvo(&fix_id, "manifest", &fallback_name, Some(progress));
        let file = tokio::select! {
            _ = token.cancelled() => {
                self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                return;
            }
            res = fut => match res {
                Ok(f) => f,
                Err(e) => {
                    self.fail_from_error(id, &e, token.is_cancelled());
                    return;
                }
            }
        };
        self.install_manifest_file(
            id,
            &file,
            app_id,
            &game_name,
            "Denuvo",
            true,
            token.is_cancelled(),
            true,
        )
        .await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_denuvo_fix(
        &self,
        id: &str,
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
        progress: ProgressFn,
        token: CancellationToken,
    ) {
        if self
            .core
            .valid_steam_root()
            .and_then(|root| steam::get_install_dir(&root, app_id))
            .is_none()
        {
            self.finish(
                id,
                DownloadStatus::Failed,
                Some(format!(
                    "Install {game_name} in Steam first, then apply the fix."
                )),
                None,
                None,
                self.current_bytes(id),
            );
            return;
        }
        self.set_status(id, DownloadStatus::Downloading, None);
        let fut = self
            .core
            .api
            .download_denuvo(&fix_id, "fix", &fallback_name, Some(progress));
        let file = tokio::select! {
            _ = token.cancelled() => {
                self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                return;
            }
            res = fut => match res {
                Ok(f) => f,
                Err(e) => {
                    self.fail_from_error(id, &e, token.is_cancelled());
                    return;
                }
            }
        };
        self.set_status(id, DownloadStatus::Installing, None);
        let core = self.core.clone();
        let fix_id_cl = fix_id.clone();
        let game_cl = game_name.clone();
        let path = file.file_path.clone();
        let result = tokio::task::spawn_blocking(move || {
            fixes::apply_denuvo_fix(&core, app_id, &fix_id_cl, &game_cl, &path)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        http_util::delete_staged(&file.file_path);
        match result {
            Ok((msg, installed)) => {
                self.finish(
                    id,
                    DownloadStatus::Completed,
                    Some(msg),
                    Some(installed),
                    None,
                    self.current_bytes(id),
                );
            }
            Err(msg) => {
                self.finish(
                    id,
                    DownloadStatus::Failed,
                    Some(msg),
                    None,
                    None,
                    self.current_bytes(id),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_denuvo_fix_url(
        &self,
        id: &str,
        app_id: i64,
        fix_id: String,
        game_name: String,
        fallback_name: String,
        url: String,
        progress: ProgressFn,
        token: CancellationToken,
    ) {
        if self
            .core
            .valid_steam_root()
            .and_then(|root| steam::get_install_dir(&root, app_id))
            .is_none()
        {
            self.finish(
                id,
                DownloadStatus::Failed,
                Some(format!(
                    "Install {game_name} in Steam first, then apply the fix."
                )),
                None,
                None,
                self.current_bytes(id),
            );
            return;
        }
        self.set_status(id, DownloadStatus::Downloading, None);
        let fut = self
            .core
            .api
            .download_from_url(&url, &fallback_name, Some(progress));
        let file = tokio::select! {
            _ = token.cancelled() => {
                self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                return;
            }
            res = fut => match res {
                Ok(f) => f,
                Err(e) => {
                    self.fail_from_error(id, &e, token.is_cancelled());
                    return;
                }
            }
        };
        self.set_status(id, DownloadStatus::Installing, None);
        let core = self.core.clone();
        let fix_id_cl = fix_id.clone();
        let game_cl = game_name.clone();
        let path = file.file_path.clone();
        let result = tokio::task::spawn_blocking(move || {
            fixes::apply_denuvo_fix(&core, app_id, &fix_id_cl, &game_cl, &path)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        http_util::delete_staged(&file.file_path);
        match result {
            Ok((msg, installed)) => {
                self.finish(
                    id,
                    DownloadStatus::Completed,
                    Some(msg),
                    Some(installed),
                    None,
                    self.current_bytes(id),
                );
            }
            Err(msg) => {
                self.finish(
                    id,
                    DownloadStatus::Failed,
                    Some(msg),
                    None,
                    None,
                    self.current_bytes(id),
                );
            }
        }
    }

    async fn run_depot_job(
        &self,
        id: &str,
        app_id: i64,
        game_name: String,
        selections: Vec<crate::models::DepotSelection>,
        out_dir: String,
        token: CancellationToken,
    ) {
        self.set_status(id, DownloadStatus::Downloading, None);
        let manager = self.clone();
        let item_id = id.to_string();
        let progress = {
            let manager = manager.clone();
            let item_id = item_id.clone();
            move |bytes: i64, total: Option<i64>| {
                manager.update_item(&item_id, |i| {
                    i.bytes_read = bytes;
                    if total.is_some() {
                        i.total_bytes = total;
                    }
                });
            }
        };
        let phase = {
            let manager = manager.clone();
            let item_id = item_id.clone();
            move |detail: String| {
                manager.update_item(&item_id, |i| {
                    i.detail = Some(detail.clone());
                });
            }
        };
        let noop = |_depot: i64| {};
        let out_path = PathBuf::from(&out_dir);
        let fut = depotdl::download_depots(
            &self.core,
            app_id,
            &game_name,
            &selections,
            &out_path,
            token.clone(),
            &progress,
            &phase,
            &noop,
        );
        let res = tokio::select! {
            _ = token.cancelled() => {
                if self.is_pause_requested(id) {
                    self.update_item(id, |i| {
                        i.status = DownloadStatus::Paused;
                        i.detail = Some("Paused".into());
                    });
                    self.cancels
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                } else {
                    self.finish(id, DownloadStatus::Cancelled, Some("Cancelled by user.".into()), None, None, self.current_bytes(id));
                }
                return;
            }
            r = fut => r,
        };
        match res {
            Ok(n) => {
                let scan_dir = PathBuf::from(&out_dir);
                if scan_dir.is_dir() {
                    let _ = tokio::task::spawn_blocking(move || {
                        freebooter::remove_steamstub_in_dir(&scan_dir)
                    })
                    .await;
                }
                let msg = format!("Downloaded {n} depot(s) to {out_dir}.");
                self.finish(
                    id,
                    DownloadStatus::Completed,
                    Some(msg),
                    None,
                    Some(out_dir),
                    self.current_bytes(id),
                );
            }
            Err(e) => {
                self.fail_from_error(id, &e, token.is_cancelled());
            }
        }
    }

    fn fail_from_error(&self, id: &str, err: &ServiceError, cancelled: bool) {
        let (status, message) = if cancelled {
            (DownloadStatus::Cancelled, "Cancelled by user.".to_string())
        } else {
            match err {
                ServiceError::Aborted {
                    message,
                    is_cancellation,
                } => {
                    if *is_cancellation {
                        (DownloadStatus::Cancelled, message.clone())
                    } else {
                        (DownloadStatus::Failed, message.clone())
                    }
                }
                ServiceError::Api { message, .. }
                | ServiceError::Auth(message)
                | ServiceError::Download(message) => (DownloadStatus::Failed, message.clone()),
                ServiceError::Other(m) => (DownloadStatus::Failed, format!("Download failed. {m}")),
            }
        };
        self.finish(
            id,
            status,
            Some(message),
            None,
            None,
            self.current_bytes(id),
        );
    }

    fn current_bytes(&self, id: &str) -> i64 {
        self.get(id).map(|i| i.bytes_read).unwrap_or(0)
    }

    /// Poll helper used by the CLI: waits until the job is no longer active.
    pub async fn wait_for(&self, id: &str) -> Option<DownloadHistoryRecord> {
        loop {
            {
                let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(item) = state.items.iter().find(|i| i.id == id) {
                    if item.status == DownloadStatus::AwaitingConfirmation {
                        return None;
                    }
                    if !item.status.is_active() {
                        return state.history.iter().find(|h| h.id == id).cloned();
                    }
                } else {
                    return state.history.iter().find(|h| h.id == id).cloned();
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    }
}

pub fn source_display_name(name: &str) -> String {
    match name {
        "Sadie (Morrenus)" => "Sadie (Hubcap)".to_string(),
        other => other.to_string(),
    }
}

pub fn source_needs_key(name: &str) -> bool {
    name == "Sadie (Morrenus)"
}

pub fn source_discord_url(name: &str) -> Option<&'static str> {
    match name {
        "Ryuu" => Some("https://discord.gg/manifests"),
        "TwentyTwo Cloud" => Some("https://discord.gg/RrukXPyv5b"),
        "Sushi" => Some("https://discord.gg/hMdv5dQhcN"),
        "Skyflare" => Some("https://discord.gg/luatools"),
        "Sadie (Morrenus)" => Some("https://discord.gg/hubcapsmanifest"),
        _ => None,
    }
}
