//! Steam achievements/stats file reader/writer.
//! Port of `SAM.Game.KeyValue` and `LuaToolsGui.Services.GameData.GameStatsService`
//! for Linux: edits are written safely to Steam's local stats files while
//! Steam is closed (and Steam can be restarted afterwards).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::core::AppCore;
use crate::playtime;
use crate::steam;

// ---------------------------------------------------------------------------
// Binary KeyValue (Steam's binary VDF variant)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum KvValue {
    None,
    String(String),
    Int32(i32),
    Float32(f32),
    Pointer(u32),
    Color(u32),
    UInt64(u64),
    Int64(i64),
}

impl KvValue {
    fn type_byte(&self) -> u8 {
        match self {
            KvValue::None => 0,
            KvValue::String(_) => 1,
            KvValue::Int32(_) => 2,
            KvValue::Float32(_) => 3,
            KvValue::Pointer(_) => 4,
            KvValue::Color(_) => 6,
            KvValue::UInt64(_) => 7,
            KvValue::Int64(_) => 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KvNode {
    pub name: String,
    pub value: KvValue,
    pub children: Vec<KvNode>,
}

impl KvNode {
    pub fn section(name: &str) -> Self {
        Self {
            name: name.to_string(),
            value: KvValue::None,
            children: Vec::new(),
        }
    }
    pub fn leaf(name: &str, value: KvValue) -> Self {
        Self {
            name: name.to_string(),
            value,
            children: Vec::new(),
        }
    }
    pub fn find(&self, name: &str) -> Option<&KvNode> {
        self.children
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
    pub fn find_mut(&mut self, name: &str) -> Option<&mut KvNode> {
        self.children
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
    pub fn child(&self, name: &str) -> Option<&KvNode> {
        self.find(name)
    }
    pub fn child_mut(&mut self, name: &str) -> Option<&mut KvNode> {
        self.find_mut(name)
    }
    pub fn add(&mut self, node: KvNode) -> &mut KvNode {
        self.children.push(node);
        self.children.last_mut().unwrap()
    }
    pub fn get_or_add<F: FnOnce() -> KvNode>(&mut self, name: &str, make: F) -> &mut KvNode {
        let idx = self
            .children
            .iter()
            .position(|c| c.name == name)
            .unwrap_or_else(|| {
                self.children.push(make());
                self.children.len() - 1
            });
        &mut self.children[idx]
    }
    pub fn as_str(&self) -> String {
        match &self.value {
            KvValue::String(s) => s.clone(),
            KvValue::Int32(v) => v.to_string(),
            KvValue::Float32(v) => v.to_string(),
            KvValue::UInt64(v) => v.to_string(),
            KvValue::Int64(v) => v.to_string(),
            KvValue::Pointer(v) | KvValue::Color(v) => v.to_string(),
            KvValue::None => String::new(),
        }
    }
    pub fn as_int(&self) -> i32 {
        match &self.value {
            KvValue::String(s) => s.parse().unwrap_or(0),
            KvValue::Int32(v) => *v,
            KvValue::Float32(v) => *v as i32,
            KvValue::UInt64(v) => *v as i32,
            KvValue::Int64(v) => *v as i32,
            KvValue::Pointer(v) | KvValue::Color(v) => *v as i32,
            KvValue::None => 0,
        }
    }
    pub fn as_num(&self) -> f64 {
        match &self.value {
            KvValue::Float32(v) => *v as f64,
            KvValue::String(s) => s.parse().unwrap_or(0.0),
            _ => self.as_int() as f64,
        }
    }
}

fn read_utf8_cstring(data: &[u8], pos: &mut usize) -> Option<String> {
    let start = *pos;
    while *pos < data.len() && data[*pos] != 0 {
        *pos += 1;
    }
    if *pos >= data.len() && (start >= data.len() || data[data.len() - 1] != 0) {
        return None;
    }
    let bytes = &data[start..*pos];
    if *pos < data.len() {
        *pos += 1;
    }
    Some(String::from_utf8_lossy(bytes).to_string())
}

fn read_kv_children(data: &[u8], pos: &mut usize) -> Result<Vec<KvNode>, String> {
    let mut children = Vec::new();
    loop {
        if *pos >= data.len() {
            return Err("unexpected end of KeyValue".into());
        }
        let type_byte = data[*pos];
        *pos += 1;
        if type_byte == 8 {
            break;
        }
        let name = read_utf8_cstring(data, pos).ok_or("truncated KeyValue name")?;
        let value = match type_byte {
            0 => KvValue::None,
            1 => KvValue::String(read_utf8_cstring(data, pos).ok_or("truncated string")?),
            2 => {
                if *pos + 4 > data.len() {
                    return Err("truncated int32".into());
                }
                let v = i32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
                *pos += 4;
                KvValue::Int32(v)
            }
            3 => {
                if *pos + 4 > data.len() {
                    return Err("truncated float".into());
                }
                let v = f32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
                *pos += 4;
                KvValue::Float32(v)
            }
            4 => {
                if *pos + 4 > data.len() {
                    return Err("truncated pointer".into());
                }
                let v = u32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
                *pos += 4;
                KvValue::Pointer(v)
            }
            6 => {
                if *pos + 4 > data.len() {
                    return Err("truncated color".into());
                }
                let v = u32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap());
                *pos += 4;
                KvValue::Color(v)
            }
            7 => {
                if *pos + 8 > data.len() {
                    return Err("truncated uint64".into());
                }
                let v = u64::from_le_bytes(data[*pos..*pos + 8].try_into().unwrap());
                *pos += 8;
                KvValue::UInt64(v)
            }
            10 => {
                if *pos + 8 > data.len() {
                    return Err("truncated int64".into());
                }
                let v = i64::from_le_bytes(data[*pos..*pos + 8].try_into().unwrap());
                *pos += 8;
                KvValue::Int64(v)
            }
            other => return Err(format!("unsupported KeyValue type {other}")),
        };
        let mut node = KvNode {
            name,
            value,
            children: Vec::new(),
        };
        if matches!(node.value, KvValue::None) {
            node.children = read_kv_children(data, pos)?;
        }
        children.push(node);
        // Original SAM parser rejects files missing the final End byte.
        if *pos >= data.len() {
            return Err("missing KeyValue terminator".into());
        }
    }
    Ok(children)
}

pub fn load_binary_kv(path: &Path) -> Option<KvNode> {
    let data = fs::read(path).ok()?;
    let mut pos = 0usize;
    let children = read_kv_children(&data, &mut pos).ok()?;
    if pos != data.len() {
        return None;
    }
    Some(KvNode {
        name: "<root>".into(),
        value: KvValue::None,
        children,
    })
}

fn write_utf8_cstring(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn write_kv_children(out: &mut Vec<u8>, children: &[KvNode]) {
    for node in children {
        out.push(node.value.type_byte());
        write_utf8_cstring(out, &node.name);
        match &node.value {
            KvValue::None => write_kv_children(out, &node.children),
            KvValue::String(s) => write_utf8_cstring(out, s),
            KvValue::Int32(v) => out.extend_from_slice(&v.to_le_bytes()),
            KvValue::Float32(v) => out.extend_from_slice(&v.to_le_bytes()),
            KvValue::Pointer(v) | KvValue::Color(v) => out.extend_from_slice(&v.to_le_bytes()),
            KvValue::UInt64(v) => out.extend_from_slice(&v.to_le_bytes()),
            KvValue::Int64(v) => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
    out.push(8);
}

pub fn save_binary_kv(path: &Path, root: &KvNode) -> Result<(), String> {
    let mut out = Vec::new();
    write_kv_children(&mut out, &root.children);
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&tmp, &out).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Schema / snapshot / edits
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct AchievementProgress {
    pub stat_name: String,
    pub min_val: f64,
    pub max_val: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Default)]
pub struct AchievementInfo {
    pub api_name: String,
    pub stat_id: i32,
    pub bit: i32,
    pub name: String,
    pub description: String,
    pub hidden: bool,
    pub protected: bool,
    pub icon_url: Option<String>,
    pub icon_gray_url: Option<String>,
    pub unlocked: bool,
    pub unlocked_at: Option<i64>,
    pub group_id: Option<i32>,
    pub progress: Option<AchievementProgress>,
}

#[derive(Debug, Clone, Default)]
pub struct StatInfo {
    pub stat_id: i32,
    pub api_name: String,
    pub display_name: String,
    pub is_float: bool,
    pub default_value: f64,
    pub protected: bool,
    pub increment_only: bool,
    pub value: f64,
}

#[derive(Debug, Clone, Default)]
pub struct AchievementGroup {
    pub id: i32,
    pub name: String,
    pub dlc_app_id: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct GameStatsSnapshot {
    pub app_id: i64,
    pub account: Option<u32>,
    pub has_schema: bool,
    pub achievements: Vec<AchievementInfo>,
    pub stats: Vec<StatInfo>,
    pub groups: Vec<AchievementGroup>,
}

#[derive(Debug, Clone, Default)]
pub struct GameStatsEdit {
    pub achievements: HashMap<String, bool>,
    pub stats: HashMap<String, f64>,
}

impl GameStatsEdit {
    pub fn is_empty(&self) -> bool {
        self.achievements.is_empty() && self.stats.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
struct Schema {
    achievements: Vec<AchievementInfo>,
    stats: Vec<StatInfo>,
    groups: Vec<AchievementGroup>,
}

#[derive(Default)]
struct UserStats {
    bits: HashMap<i32, u32>,
    values: HashMap<i32, f64>,
    times: HashMap<(i32, i32), i64>,
}

fn stats_dir(core: &AppCore) -> Option<PathBuf> {
    core.valid_steam_root()
        .map(|r| r.join("appcache").join("stats"))
}

fn schema_path(core: &AppCore, app_id: i64) -> Option<PathBuf> {
    Some(stats_dir(core)?.join(format!("UserGameStatsSchema_{app_id}.bin")))
}

fn user_path(core: &AppCore, app_id: i64, account: u32) -> Option<PathBuf> {
    Some(stats_dir(core)?.join(format!("UserGameStats_{account}_{app_id}.bin")))
}

fn steam_language(core: &AppCore) -> String {
    core.valid_steam_root()
        .and_then(|r| fs::read_to_string(steam::config_vdf_path(&r)).ok())
        .and_then(|text| {
            let re = regex::Regex::new(r#"(?i)"Language"\s*"([^"]+)""#).ok()?;
            re.captures(&text).map(|c| c[1].to_ascii_lowercase())
        })
        .unwrap_or_else(|| "english".into())
}

fn localized(node: Option<&KvNode>, language: &str, fallback: &str) -> String {
    let Some(node) = node else {
        return fallback.to_string();
    };
    let mut text = node.find(language).map(|n| n.as_str()).unwrap_or_default();
    if text.is_empty() && language != "english" {
        text = node.find("english").map(|n| n.as_str()).unwrap_or_default();
    }
    if text.is_empty() && matches!(node.value, KvValue::String(_)) {
        text = node.as_str();
    }
    if text.is_empty() {
        fallback.to_string()
    } else {
        text
    }
}

fn stat_type(stat: &KvNode) -> i32 {
    if let Some(t) = stat.child("type") {
        if let KvValue::String(s) = &t.value {
            return match s.to_ascii_lowercase().as_str() {
                "integer" | "int" => 1,
                "float" => 2,
                "avgrate" | "averagerate" => 3,
                "achievements" => 4,
                "groupachievements" => 5,
                other => other.parse::<i32>().unwrap_or(0),
            };
        }
        if let Some(ti) = stat.child("type_int") {
            return ti.as_int();
        }
        return t.as_int();
    }
    0
}

fn read_progress(progress: Option<&KvNode>) -> Option<AchievementProgress> {
    let progress = progress?;
    let value = progress.child("value")?;
    if !value
        .child("operation")
        .map(|o| o.as_str().eq_ignore_ascii_case("statvalue"))
        .unwrap_or(false)
    {
        return None;
    }
    let stat_name = value
        .child("operand1")
        .map(|n| n.as_str())
        .unwrap_or_default();
    let min_val = progress.child("min_val").map(|n| n.as_num()).unwrap_or(0.0);
    let max_val = progress.child("max_val").map(|n| n.as_num()).unwrap_or(0.0);
    if stat_name.is_empty() || max_val.partial_cmp(&min_val) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    Some(AchievementProgress {
        stat_name,
        min_val,
        max_val,
        value: min_val,
    })
}

fn read_schema(core: &AppCore, app_id: i64) -> Option<Schema> {
    let path = schema_path(core, app_id)?;
    let root = load_binary_kv(&path)?;
    let kv = root
        .child(&app_id.to_string())
        .filter(|n| n.child("stats").is_some())
        .or_else(|| root.children.iter().find(|c| c.child("stats").is_some()))?;
    let stats_node = kv.child("stats")?;
    let language = steam_language(core);
    let groups: Vec<AchievementGroup> = kv
        .child("groups")
        .map(|g| {
            g.children
                .iter()
                .filter_map(|grp| {
                    let id = grp.name.parse::<i32>().ok()?;
                    let name = localized(grp.child("name"), &language, "");
                    let dlc = grp
                        .child("dlcappid")
                        .map(|d| d.as_int() as i64)
                        .filter(|v| *v > 0);
                    Some(AchievementGroup {
                        id,
                        name,
                        dlc_app_id: dlc,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut achievements = Vec::new();
    let mut stats = Vec::new();
    for child in &stats_node.children {
        let Ok(stat_id) = child.name.parse::<i32>() else {
            continue;
        };
        let api_name = child.child("name").map(|n| n.as_str()).unwrap_or_default();
        let protected = (child.child("permission").map(|n| n.as_int()).unwrap_or(0) & 3) != 0;
        match stat_type(child) {
            1..=3 => {
                let display_name = localized(
                    child.child("display").and_then(|d| d.child("name")),
                    &language,
                    &api_name,
                );
                stats.push(StatInfo {
                    stat_id,
                    api_name,
                    display_name,
                    is_float: stat_type(child) != 1,
                    default_value: child.child("default").map(|n| n.as_num()).unwrap_or(0.0),
                    protected,
                    increment_only: child
                        .child("incrementonly")
                        .map(|n| n.as_int())
                        .unwrap_or(0)
                        != 0,
                    value: 0.0,
                });
            }
            4 | 5 => {
                let Some(bits) = child.child("bits") else {
                    continue;
                };
                for bit_node in &bits.children {
                    let Ok(bit) = bit_node.name.parse::<i32>() else {
                        continue;
                    };
                    if !(0..=31).contains(&bit) {
                        continue;
                    }
                    let display = bit_node.child("display");
                    let api = bit_node
                        .child("name")
                        .map(|n| n.as_str())
                        .unwrap_or_default();
                    let icon = display
                        .and_then(|d| d.child("icon"))
                        .map(|n| n.as_str())
                        .unwrap_or_default();
                    let icon_gray = display
                        .and_then(|d| d.child("icon_gray"))
                        .map(|n| n.as_str())
                        .unwrap_or_default();
                    let name = localized(display.and_then(|d| d.child("name")), &language, &api);
                    let description =
                        localized(display.and_then(|d| d.child("desc")), &language, "");
                    let hidden = display
                        .and_then(|d| d.child("hidden"))
                        .map(|n| n.as_int())
                        .unwrap_or(0)
                        != 0;
                    let bit_protected = (bit_node
                        .child("permission")
                        .map(|n| n.as_int())
                        .unwrap_or(0)
                        & 3)
                        != 0;
                    let icon_url = if icon.is_empty() {
                        None
                    } else {
                        Some(format!(
                            "https://shared.akamai.steamstatic.com/community_assets/images/apps/{app_id}/{icon}"
                        ))
                    };
                    let icon_gray_url = if icon_gray.is_empty() {
                        None
                    } else {
                        Some(format!(
                            "https://shared.akamai.steamstatic.com/community_assets/images/apps/{app_id}/{icon_gray}"
                        ))
                    };
                    let group_id = bit_node.child("groupid").map(|n| n.as_int());
                    let progress = read_progress(bit_node.child("progress"));
                    achievements.push(AchievementInfo {
                        api_name: api,
                        stat_id,
                        bit,
                        name,
                        description,
                        hidden,
                        protected: bit_protected || protected,
                        icon_url,
                        icon_gray_url,
                        unlocked: false,
                        unlocked_at: None,
                        group_id,
                        progress,
                    });
                }
            }
            _ => {}
        }
    }
    Some(Schema {
        achievements,
        stats,
        groups,
    })
}

fn read_user(core: &AppCore, app_id: i64, account: Option<u32>) -> UserStats {
    let mut out = UserStats::default();
    let Some(account) = account else {
        return out;
    };
    let Some(path) = user_path(core, app_id, account) else {
        return out;
    };
    let Some(root) = load_binary_kv(&path) else {
        return out;
    };
    let Some(cache) = root.find("cache") else {
        return out;
    };
    for item in &cache.children {
        let Ok(stat_id) = item.name.parse::<i32>() else {
            continue;
        };
        if let Some(data) = item.find("data") {
            let bits = match data.value {
                KvValue::Float32(_) => 0,
                _ => data.as_int() as u32,
            };
            out.bits.insert(stat_id, bits);
            out.values.insert(stat_id, data.as_num());
        }
        if let Some(times) = item.find("AchievementTimes") {
            for t in &times.children {
                if let Ok(bit) = t.name.parse::<i32>() {
                    out.times.insert((stat_id, bit), t.as_int() as i64);
                }
            }
        }
    }
    out
}

pub fn load_snapshot(core: &AppCore, app_id: i64) -> GameStatsSnapshot {
    let root = core.valid_steam_root();
    let account = root.as_deref().and_then(playtime::current_account_id);
    let Some(schema) = read_schema(core, app_id) else {
        return GameStatsSnapshot {
            app_id,
            account,
            has_schema: false,
            ..Default::default()
        };
    };
    let user = read_user(core, app_id, account);
    let stat_values: HashMap<String, f64> = schema
        .stats
        .iter()
        .map(|s| {
            (
                s.api_name.clone(),
                user.values
                    .get(&s.stat_id)
                    .copied()
                    .unwrap_or(s.default_value),
            )
        })
        .collect();
    let achievements: Vec<AchievementInfo> = schema
        .achievements
        .into_iter()
        .map(|mut a| {
            let bit_set = ((user.bits.get(&a.stat_id).copied().unwrap_or(0) >> a.bit) & 1) == 1;
            let at = user
                .times
                .get(&(a.stat_id, a.bit))
                .copied()
                .filter(|t| *t != 0);
            a.unlocked = bit_set || at.is_some();
            a.unlocked_at = at;
            if let Some(progress) = &mut a.progress {
                if let Some(v) = stat_values.get(&progress.stat_name) {
                    progress.value = *v;
                }
            }
            a
        })
        .collect();
    let mut stats = schema.stats;
    for s in &mut stats {
        if let Some(v) = user.values.get(&s.stat_id) {
            s.value = *v;
        } else {
            s.value = s.default_value;
        }
    }
    GameStatsSnapshot {
        app_id,
        account,
        has_schema: true,
        achievements,
        stats,
        groups: schema.groups,
    }
}

/// Writes changed achievements/stats to Steam's local stats file.
/// Steam must not be running (the UI/CLI prompts to close it first).
pub fn save_to_file(core: &AppCore, app_id: i64, edit: &GameStatsEdit) -> Result<String, String> {
    if steam::is_steam_running() {
        return Err("Steam is running; it would overwrite the file on exit.".into());
    }
    let Some(root) = core.valid_steam_root() else {
        return Err("Steam location not found.".into());
    };
    let Some(account) = playtime::current_account_id(&root) else {
        return Err("No Steam account found.".into());
    };
    let Some(schema) = read_schema(core, app_id) else {
        return Err("No achievement schema for this game.".into());
    };
    let Some(path) = user_path(core, app_id, account) else {
        return Err("Steam location not found.".into());
    };
    let ach_by_name: HashMap<&str, &AchievementInfo> = schema
        .achievements
        .iter()
        .map(|a| (a.api_name.as_str(), a))
        .collect();
    let stat_by_name: HashMap<&str, &StatInfo> = schema
        .stats
        .iter()
        .map(|s| (s.api_name.as_str(), s))
        .collect();
    let mut root_kv = if path.exists() {
        load_binary_kv(&path)
            .ok_or_else(|| "The stats file couldn't be read; left untouched.".to_string())?
    } else {
        KvNode::section("<root>")
    };
    if path.exists() {
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        if !bak.exists() {
            let _ = fs::copy(&path, &bak);
        }
    }
    let now = Utc::now().timestamp() as i32;
    let cache = root_kv.get_or_add("cache", || KvNode::section("cache"));
    for (api, unlocked) in &edit.achievements {
        let Some(a) = ach_by_name.get(api.as_str()) else {
            continue;
        };
        let stat_key = a.stat_id.to_string();
        let stat_node = cache.get_or_add(&stat_key, || KvNode::section(&stat_key));
        let data = stat_node.get_or_add("data", || KvNode::leaf("data", KvValue::Int32(0)));
        let mut bits = match data.value {
            KvValue::Int32(v) => v as u32,
            KvValue::UInt64(v) => v as u32,
            KvValue::Float32(v) => v as u32,
            _ => 0,
        };
        if *unlocked {
            bits |= 1u32 << a.bit;
        } else {
            bits &= !(1u32 << a.bit);
        }
        data.value = KvValue::Int32(bits as i32);
        let bit_key = a.bit.to_string();
        if *unlocked {
            let times =
                stat_node.get_or_add("AchievementTimes", || KvNode::section("AchievementTimes"));
            if times.find(&bit_key).is_none() {
                times.add(KvNode::leaf(&bit_key, KvValue::Int32(now)));
            }
        } else if let Some(times) = stat_node.child_mut("AchievementTimes") {
            times.children.retain(|t| t.name != bit_key);
        }
    }
    for (api, value) in &edit.stats {
        let Some(s) = stat_by_name.get(api.as_str()) else {
            continue;
        };
        let stat_key = s.stat_id.to_string();
        let stat_node = cache.get_or_add(&stat_key, || KvNode::section(&stat_key));
        let default_type = if s.is_float {
            KvValue::Float32(0.0)
        } else {
            KvValue::Int32(0)
        };
        let data = stat_node.get_or_add("data", || KvNode::leaf("data", default_type));
        if matches!(data.value, KvValue::Float32(_)) {
            data.value = KvValue::Float32(*value as f32);
        } else {
            data.value = KvValue::Int32(value.round() as i32);
        }
    }
    if let Some(pending) = cache.child_mut("PendingChanges") {
        pending.value = KvValue::Int32(0);
    }
    save_binary_kv(&path, &root_kv)?;
    Ok("Saved to Steam's files.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, value: KvValue, children: Vec<KvNode>) -> KvNode {
        KvNode {
            name: name.into(),
            value,
            children,
        }
    }

    #[test]
    fn binary_kv_roundtrip() {
        let root = node(
            "<root>",
            KvValue::None,
            vec![node(
                "cache",
                KvValue::None,
                vec![node(
                    "10",
                    KvValue::None,
                    vec![
                        node("data", KvValue::Int32(5), vec![]),
                        node(
                            "AchievementTimes",
                            KvValue::None,
                            vec![node("1", KvValue::Int32(99), vec![])],
                        ),
                    ],
                )],
            )],
        );
        let dir = std::env::temp_dir().join(format!("vigilante-kv-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.bin");
        save_binary_kv(&path, &root).unwrap();
        let loaded = load_binary_kv(&path).unwrap();
        assert_eq!(loaded, root);
        let _ = fs::remove_dir_all(&dir);
    }
}
