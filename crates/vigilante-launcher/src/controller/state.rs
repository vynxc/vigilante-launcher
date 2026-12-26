//! UI-agnostic application state shared by the desktop UI and the controller.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use crate::appinfo;
use crate::freebooter::FreebooterStatus;
use crate::gamestats;
use crate::lua::LuaContents;
use crate::models::*;
use crate::sources::{self, SourceCheckRow};
use crate::steam::LoaderHint;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Library,
    Game,
    Add,
    Fixes,
    Downloads,
    Settings,
    Sources,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Library => "Library",
            Page::Game => "Game",
            Page::Add => "Discover",
            Page::Fixes => "Fixes",
            Page::Downloads => "Downloads",
            Page::Settings => "Settings",
            Page::Sources => "Sources",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameTab {
    Overview,
    Depots,
    Achievements,
    Stats,
    Launch,
    Fixes,
}

impl GameTab {
    pub fn title(self) -> &'static str {
        match self {
            GameTab::Overview => "Overview",
            GameTab::Depots => "Depots",
            GameTab::Achievements => "Achievements",
            GameTab::Stats => "Stats",
            GameTab::Launch => "Launch options",
            GameTab::Fixes => "Fixes",
        }
    }
}

/// Cached per-game summary rendered on library cards and detail panes.
#[derive(Clone, Default)]
pub struct GameMeta {
    pub playtime_minutes: Option<i32>,
    pub playtime_two_weeks_minutes: Option<i32>,
    pub size_bytes: i64,
    pub depot_count: usize,
    pub dlc_count: usize,
    pub active_pins: usize,
    pub commented_pins: usize,
    pub disabled_count: usize,
    pub preset: String,
}

#[derive(Clone)]
pub struct Toast {
    pub title: String,
    pub body: String,
    pub error: bool,
    pub until: Instant,
}

#[derive(Clone)]
pub struct LuaTile {
    pub app_id: i64,
    pub name: String,
    pub path: PathBuf,
    pub badge: Option<String>,
    pub modified: Option<SystemTime>,
}

#[derive(Clone)]
pub struct SourceRowView {
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub needs_key: bool,
    pub locked: bool,
    pub stats: Option<String>,
    pub discord_url: Option<String>,
    pub kind: sources::SourceKind,
}

impl SourceRowView {
    pub fn available(&self) -> bool {
        self.status == "available"
    }
    pub fn can_download(&self) -> bool {
        self.available() && !self.locked
    }
    pub fn requires_luatools_auth(&self) -> bool {
        matches!(self.kind, sources::SourceKind::LuaToolsApi)
    }
    pub fn from_check(row: SourceCheckRow) -> Self {
        Self {
            name: row.id,
            display_name: row.display_name,
            status: row.status,
            needs_key: row.requires_key,
            locked: row.locked,
            stats: row.stats,
            discord_url: row.discord_url,
            kind: row.kind,
        }
    }
}

#[derive(Default)]
pub struct HomeState {
    pub recent: Vec<LuaTile>,
    pub game_count: usize,
}

pub struct AddState {
    pub search_text: String,
    pub results: Vec<SteamSearchResult>,
    pub results_open: bool,
    pub searching: bool,
    pub details: Option<GameDetails>,
    pub checking: bool,
    pub sources_loaded: bool,
    pub sources: Vec<SourceRowView>,
    pub dlc_info: Option<DlcInfo>,
    pub dlc_loading: bool,
    pub error: Option<String>,
    pub install_status: Option<String>,
    pub install_failed: bool,
    pub fast_fetch: bool,
    pub usage: Option<StandardUsage>,
    pub supporter: bool,
    pub hubcap_stats: Option<HubcapStats>,
    pub featured_top: Vec<SteamFeaturedItem>,
    pub featured_new: Vec<SteamFeaturedItem>,
    pub featured_loaded: bool,
    pub search_gen: u64,
    pub details_gen: u64,
    pub suppress_change: bool,
    pub auto_fetch_after_details: bool,
    pub silent_install: bool,
    pub download_after_sources: bool,
    pub depot_info: Option<AppDepotInfo>,
}

impl AddState {
    pub fn new(fast_fetch: bool) -> Self {
        Self {
            search_text: String::new(),
            results: Vec::new(),
            results_open: false,
            searching: false,
            details: None,
            checking: false,
            sources_loaded: false,
            sources: Vec::new(),
            dlc_info: None,
            dlc_loading: false,
            error: None,
            install_status: None,
            install_failed: false,
            fast_fetch,
            usage: None,
            supporter: false,
            hubcap_stats: None,
            featured_top: Vec::new(),
            featured_new: Vec::new(),
            featured_loaded: false,
            search_gen: 0,
            details_gen: 0,
            suppress_change: false,
            auto_fetch_after_details: false,
            silent_install: false,
            download_after_sources: false,
            depot_info: None,
        }
    }
}

pub struct ManageState {
    pub games: Vec<LuaTile>,
    pub selected: Option<i64>,
    pub search: String,
    pub loading: bool,
    pub filter_open: bool,
    pub selected_type: String,
    pub selected_genre: String,
    pub selected_year: String,
    pub selected_price: String,
    pub selected_content: String,
    pub selected_sort: String,
    pub page: usize,
    pub page_size: i32,
    pub backfill_started: bool,
    pub metas: HashMap<i64, GameMeta>,
}

impl Default for ManageState {
    fn default() -> Self {
        Self {
            games: Vec::new(),
            selected: None,
            search: String::new(),
            loading: false,
            filter_open: false,
            selected_type: "Any".into(),
            selected_genre: "Any".into(),
            selected_year: "Any".into(),
            selected_price: "Any".into(),
            selected_content: "Any".into(),
            selected_sort: "Recently added".into(),
            page: 0,
            page_size: 24,
            backfill_started: false,
            metas: HashMap::new(),
        }
    }
}

impl ManageState {
    pub fn has_active_filters(&self) -> bool {
        self.selected_type != "Any"
            || self.selected_genre != "Any"
            || self.selected_year != "Any"
            || self.selected_price != "Any"
            || self.selected_content != "Any"
    }
    pub fn clear_filters(&mut self) {
        self.selected_type = "Any".into();
        self.selected_genre = "Any".into();
        self.selected_year = "Any".into();
        self.selected_price = "Any".into();
        self.selected_content = "Any".into();
        self.page = 0;
    }
}

pub struct BuildsState {
    pub games: Vec<LuaTile>,
    pub selected: Option<i64>,
    pub contents: Option<LuaContents>,
    pub live_text: String,
    pub editor_text: String,
    pub editor_dirty: bool,
    pub variants: Vec<LuaVariant>,
    pub active_hash: Option<String>,
    pub selected_variant: Option<String>,
    pub depot_info: Option<AppDepotInfo>,
    pub depot_loading: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    pub preset_label: String,
    pub search: String,
    pub selected_depots: HashSet<i64>,
    pub fetching_manifests: bool,
    pub manifest_status: Option<String>,
    pub depot_out_dir: String,
}

impl Default for BuildsState {
    fn default() -> Self {
        Self {
            games: Vec::new(),
            selected: None,
            contents: None,
            live_text: String::new(),
            editor_text: String::new(),
            editor_dirty: false,
            variants: Vec::new(),
            active_hash: None,
            selected_variant: None,
            depot_info: None,
            depot_loading: false,
            error: None,
            status: None,
            preset_label: String::new(),
            search: String::new(),
            selected_depots: HashSet::new(),
            fetching_manifests: false,
            manifest_status: None,
            depot_out_dir: dirs::download_dir()
                .unwrap_or_else(|| {
                    dirs::home_dir()
                        .unwrap_or_else(|| PathBuf::from("."))
                        .join("Downloads")
                })
                .join("Vigilante Launcher")
                .to_string_lossy()
                .to_string(),
        }
    }
}

pub struct ToolsState {
    pub games: Vec<LuaTile>,
    pub selected: Option<i64>,
    pub playtime: Option<i32>,
    pub edit_hours: String,
    pub account_id: Option<u32>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub snapshot: Option<gamestats::GameStatsSnapshot>,
    pub stats_loading: bool,
    pub achievement_edits: HashMap<String, bool>,
    pub stat_inputs: HashMap<i32, String>,
    pub achievement_search: String,
    pub stat_search: String,
    pub launch_state: Option<appinfo::LaunchState>,
    pub launch_edit: Vec<appinfo::LaunchOption>,
    pub launch_loading: bool,
}

impl Default for ToolsState {
    fn default() -> Self {
        Self {
            games: Vec::new(),
            selected: None,
            playtime: None,
            edit_hours: String::new(),
            account_id: None,
            status: None,
            error: None,
            snapshot: None,
            stats_loading: false,
            achievement_edits: HashMap::new(),
            stat_inputs: HashMap::new(),
            achievement_search: String::new(),
            stat_search: String::new(),
            launch_state: None,
            launch_edit: Vec::new(),
            launch_loading: false,
        }
    }
}

#[derive(Default)]
pub struct FixesState {
    pub listings: Option<DenuvoListingsResponse>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected_app: Option<i64>,
    pub selected_name: Option<String>,
    pub fixes: Option<DenuvoFixesResponse>,
    pub fixes_loading: bool,
    pub applied: Vec<AppliedFixIndexEntry>,
    pub search: String,
}

pub struct SettingsState {
    pub steam_override_input: String,
    pub hubcap_key_input: String,
    pub github_token_input: String,
    pub ryuu_key_input: String,
    pub ryuu_status: Option<String>,
    pub ryuu_error: Option<String>,
    pub depotbox_key_input: String,
    pub depotbox_status: Option<String>,
    pub depotbox_error: Option<String>,
    pub steamtools_token_input: String,
    pub steamtools_status: Option<String>,
    pub steamtools_error: Option<String>,
    pub github_status: Option<String>,
    pub github_error: Option<String>,
    pub hubcap_status: Option<String>,
    pub hubcap_error: Option<String>,
    pub update_status: Option<String>,
    pub about_latest: Option<String>,
    pub extra_id: String,
    pub extra_name: String,
    pub extra_url: String,
    pub extra_key: String,
    pub extra_requires_key: bool,
    pub extra_discord: String,
    pub extra_error: Option<String>,
}

pub struct ModeState {
    pub loader: LoaderHint,
    pub sf_status: FreebooterStatus,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for ModeState {
    fn default() -> Self {
        Self {
            loader: LoaderHint::default(),
            sf_status: FreebooterStatus::default(),
            busy: false,
            error: None,
        }
    }
}

#[derive(Clone)]
pub enum ConfirmAction {
    DeleteLua(i64, String),
    RevertFix {
        app_id: i64,
        fix_id: String,
        game_name: String,
    },
    ClearHistory,
    SaveStats {
        app_id: i64,
        edit: gamestats::GameStatsEdit,
    },
    RestoreAllLaunch,
    RestoreLaunch {
        app_id: i64,
        original: Vec<appinfo::LaunchOption>,
    },
    RemoveSteamStub {
        app_id: i64,
        game_name: String,
    },
}

#[derive(Clone)]
pub struct ConfirmDialog {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub action: ConfirmAction,
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------
