//! Steam `appcache/appinfo.vdf` binary VDF reader/writer and launch-options
//! editor. Port of `LuaToolsGui.Services.AppInfo.*`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::core::AppCore;
use crate::paths;
use crate::steam;

pub const MAGIC_27: u32 = 123_094_055;
pub const MAGIC_28: u32 = 123_094_056;
pub const MAGIC_29: u32 = 123_094_057;
const END: u8 = 8;
const END_ALT: u8 = 11;

#[derive(Debug, Clone, PartialEq)]
pub enum VdfValue {
    Table(VdfTable),
    String(Vec<u8>),
    Int32(i32),
    Float(f32),
    UInt32(u32),
    UInt64(u64),
    Int64(i64),
}

impl VdfValue {
    fn type_byte(&self) -> u8 {
        match self {
            VdfValue::Table(_) => 0,
            VdfValue::String(_) => 1,
            VdfValue::Int32(_) => 2,
            VdfValue::Float(_) => 3,
            VdfValue::UInt32(_) => 4,
            VdfValue::UInt64(_) => 7,
            VdfValue::Int64(_) => 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VdfProperty {
    pub name: String,
    pub value: VdfValue,
}

impl VdfProperty {
    pub fn text(name: &str, value: &str) -> Self {
        Self {
            name: name.to_string(),
            value: VdfValue::String(value.as_bytes().to_vec()),
        }
    }
    pub fn table(name: &str, value: VdfTable) -> Self {
        Self {
            name: name.to_string(),
            value: VdfValue::Table(value),
        }
    }
    pub fn as_text(&self) -> String {
        match &self.value {
            VdfValue::String(bytes) => String::from_utf8_lossy(bytes).to_string(),
            VdfValue::Int32(v) => v.to_string(),
            VdfValue::Float(v) => v.to_string(),
            VdfValue::UInt32(v) => v.to_string(),
            VdfValue::UInt64(v) => v.to_string(),
            VdfValue::Int64(v) => v.to_string(),
            VdfValue::Table(_) => String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VdfTable {
    pub items: Vec<VdfProperty>,
}

impl VdfTable {
    pub fn find(&self, name: &str) -> Option<&VdfProperty> {
        self.items
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
    pub fn find_mut(&mut self, name: &str) -> Option<&mut VdfProperty> {
        self.items
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
    pub fn get_table(&self, name: &str) -> Option<&VdfTable> {
        match &self.find(name)?.value {
            VdfValue::Table(t) => Some(t),
            _ => None,
        }
    }
    pub fn get_table_mut(&mut self, name: &str) -> Option<&mut VdfTable> {
        match &mut self.find_mut(name)?.value {
            VdfValue::Table(t) => Some(t),
            _ => None,
        }
    }
    pub fn get_text(&self, name: &str) -> Option<String> {
        self.find(name).map(|p| p.as_text())
    }
    pub fn ensure_table(&mut self, name: &str) -> &mut VdfTable {
        let idx = self
            .items
            .iter()
            .position(|p| {
                p.name.eq_ignore_ascii_case(name) && matches!(p.value, VdfValue::Table(_))
            })
            .unwrap_or_else(|| {
                self.items
                    .push(VdfProperty::table(name, VdfTable::default()));
                self.items.len() - 1
            });
        match &mut self.items[idx].value {
            VdfValue::Table(t) => t,
            _ => unreachable!(),
        }
    }
    pub fn set_text(&mut self, name: &str, value: &str) {
        if value.is_empty() {
            self.remove(name);
            return;
        }
        if let Some(p) = self.find_mut(name) {
            p.value = VdfValue::String(value.as_bytes().to_vec());
        } else {
            self.items.push(VdfProperty::text(name, value));
        }
    }
    pub fn remove(&mut self, name: &str) {
        self.items.retain(|p| !p.name.eq_ignore_ascii_case(name));
    }
    pub fn get_table_owned(&self, name: &str) -> Option<VdfTable> {
        self.get_table(name).cloned()
    }
    pub fn ensure_launch_table(&mut self, name: &str) -> &mut VdfTable {
        self.ensure_table(name)
    }
    pub fn get_table_or_create(&mut self, name: &str) -> &mut VdfTable {
        self.ensure_launch_table(name)
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }
    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn read_exact(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
    fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.read_exact(4)?.try_into().ok()?))
    }
    fn read_i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.read_exact(4)?.try_into().ok()?))
    }
    fn read_u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.read_exact(8)?.try_into().ok()?))
    }
    fn read_i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.read_exact(8)?.try_into().ok()?))
    }
    fn read_f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.read_exact(4)?.try_into().ok()?))
    }
    fn read_cstring_bytes(&mut self) -> Option<Vec<u8>> {
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        if self.pos >= self.data.len() {
            return None;
        }
        let bytes = self.data[start..self.pos].to_vec();
        self.pos += 1;
        Some(bytes)
    }
}

fn read_vdf_table(
    r: &mut Reader<'_>,
    strings: &[String],
    indexed_keys: bool,
) -> Result<VdfTable, String> {
    let mut table = VdfTable::default();
    loop {
        let Some(type_byte) = r.read_u8() else {
            return Err("unexpected end of VDF".into());
        };
        if type_byte == END || type_byte == END_ALT {
            break;
        }
        let name = if indexed_keys {
            let idx = r.read_u32().ok_or("truncated string index")? as usize;
            strings
                .get(idx)
                .cloned()
                .ok_or_else(|| format!("string index {idx} out of range"))?
        } else {
            let bytes = r.read_cstring_bytes().ok_or("truncated string name")?;
            String::from_utf8_lossy(&bytes).to_string()
        };
        let value = match type_byte {
            0 => VdfValue::Table(read_vdf_table(r, strings, indexed_keys)?),
            1 => VdfValue::String(r.read_cstring_bytes().ok_or("truncated string value")?),
            2 => VdfValue::Int32(r.read_i32().ok_or("truncated int32")?),
            3 => VdfValue::Float(r.read_f32().ok_or("truncated float")?),
            4 | 6 => VdfValue::UInt32(r.read_u32().ok_or("truncated u32")?),
            7 => VdfValue::UInt64(r.read_u64().ok_or("truncated u64")?),
            10 => VdfValue::Int64(r.read_i64().ok_or("truncated i64")?),
            other => return Err(format!("unsupported VDF value type 0x{other:02X}")),
        };
        table.items.push(VdfProperty { name, value });
    }
    Ok(table)
}

struct Writer {
    out: Vec<u8>,
    strings: Vec<Vec<u8>>,
    lookup: HashMap<String, u32>,
}

impl Writer {
    fn new(strings: Vec<Vec<u8>>) -> Self {
        let mut lookup = HashMap::new();
        for (i, s) in strings.iter().enumerate() {
            lookup
                .entry(String::from_utf8_lossy(s).to_string())
                .or_insert(i as u32);
        }
        Self {
            out: Vec::new(),
            strings,
            lookup,
        }
    }
    fn intern(&mut self, key: &str) -> u32 {
        if let Some(v) = self.lookup.get(key) {
            return *v;
        }
        let v = self.strings.len() as u32;
        self.strings.push(key.as_bytes().to_vec());
        self.lookup.insert(key.to_string(), v);
        v
    }
    fn write_cstring(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
        self.out.push(0);
    }
    fn write_table(&mut self, table: &VdfTable, indexed_keys: bool) -> Result<(), String> {
        for item in &table.items {
            let type_byte = item.value.type_byte();
            self.out.push(type_byte);
            if indexed_keys {
                let idx = self.intern(&item.name);
                self.out.extend_from_slice(&idx.to_le_bytes());
            } else {
                self.write_cstring(item.name.as_bytes());
            }
            match &item.value {
                VdfValue::Table(t) => self.write_table(t, indexed_keys)?,
                VdfValue::String(bytes) => self.write_cstring(bytes),
                VdfValue::Int32(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                VdfValue::Float(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                VdfValue::UInt32(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                VdfValue::UInt64(v) => self.out.extend_from_slice(&v.to_le_bytes()),
                VdfValue::Int64(v) => self.out.extend_from_slice(&v.to_le_bytes()),
            }
        }
        self.out.push(END);
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AppInfoEntry {
    pub app_id: i32,
    pub offset: usize,
    pub size: usize,
    pub change_number: u32,
}

pub struct AppInfoFile {
    pub path: PathBuf,
    data: Vec<u8>,
    pub magic: u32,
    pub universe: u32,
    strings: Vec<Vec<u8>>,
    string_names: Vec<String>,
    entries: Vec<AppInfoEntry>,
    meta_len: usize,
    pub indexed_keys: bool,
}

impl AppInfoFile {
    pub fn open(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|e| e.to_string())?;
        let mut r = Reader::new(&data, 0);
        let magic = r.read_u32().ok_or("truncated appinfo header")?;
        let universe = r.read_u32().ok_or("truncated appinfo header")?;
        if !(MAGIC_27..=MAGIC_29).contains(&magic) {
            return Err(format!("Unknown appinfo version 0x{magic:08X}."));
        }
        let indexed_keys = magic >= MAGIC_29;
        let meta_len = if magic < MAGIC_28 { 40 } else { 60 };
        let mut strings: Vec<Vec<u8>> = Vec::new();
        let mut string_names: Vec<String> = Vec::new();
        if indexed_keys {
            let str_offset = r.read_i64().ok_or("truncated string table offset")? as usize;
            let mut sr = Reader::new(&data, str_offset);
            let count = sr.read_u32().ok_or("truncated string table")?;
            for _ in 0..count {
                let bytes = sr.read_cstring_bytes().ok_or("truncated string entry")?;
                string_names.push(String::from_utf8_lossy(&bytes).to_string());
                strings.push(bytes);
            }
            r.pos = 16;
        }
        let apps_start = r.pos;
        let mut entries = Vec::new();
        let mut pos = apps_start;
        loop {
            if pos + 8 > data.len() {
                break;
            }
            let mut hr = Reader::new(&data, pos);
            let app_id = hr.read_i32().ok_or("truncated app entry")?;
            if app_id == 0 {
                break;
            }
            let size = hr.read_i32().ok_or("truncated app entry")? as usize;
            let meta = hr.read_exact(meta_len).ok_or("truncated app metadata")?;
            let change_number = u32::from_le_bytes(meta[36..40].try_into().unwrap());
            entries.push(AppInfoEntry {
                app_id,
                offset: pos,
                size,
                change_number,
            });
            let next = pos + 8 + size;
            if next <= pos || next > data.len() {
                break;
            }
            pos = next;
        }
        Ok(Self {
            path: path.to_path_buf(),
            data,
            magic,
            universe,
            strings,
            string_names,
            entries,
            meta_len,
            indexed_keys,
        })
    }

    pub fn entry(&self, app_id: i32) -> Option<AppInfoEntry> {
        self.entries.iter().find(|e| e.app_id == app_id).copied()
    }

    pub fn read_app(&self, app_id: i32) -> Option<VdfTable> {
        let entry = self.entry(app_id)?;
        let start = entry.offset + 8 + self.meta_len;
        let mut r = Reader::new(&self.data, start);
        read_vdf_table(&mut r, &self.string_names, self.indexed_keys).ok()
    }

    pub fn read_app_body(&self, app_id: i32) -> Option<VdfTable> {
        self.read_app(app_id)?.get_table_owned("appinfo")
    }

    /// Writes a new appinfo file, replacing full app tables for keys in `edits`.
    pub fn save_as(
        &self,
        destination: &Path,
        edits: &HashMap<i32, VdfTable>,
    ) -> Result<(), String> {
        let mut out: Vec<u8> = Vec::with_capacity(self.data.len());
        out.extend_from_slice(&self.magic.to_le_bytes());
        out.extend_from_slice(&self.universe.to_le_bytes());
        let string_offset_pos = if self.indexed_keys {
            let p = out.len();
            out.extend_from_slice(&0i64.to_le_bytes());
            Some(p)
        } else {
            None
        };
        let mut writer = Writer::new(self.strings.clone());
        let mut entries = self.entries.clone();
        entries.sort_by_key(|e| e.offset);
        for entry in entries {
            let mut meta = self.data[entry.offset + 8..entry.offset + 8 + self.meta_len].to_vec();
            if let Some(edited) = edits.get(&entry.app_id) {
                writer.out.clear();
                writer.write_table(edited, self.indexed_keys)?;
                let body = std::mem::take(&mut writer.out);
                if self.magic >= MAGIC_28 && meta.len() >= 60 {
                    let digest = Sha1::digest(&body);
                    meta[40..60].copy_from_slice(&digest);
                }
                out.extend_from_slice(&entry.app_id.to_le_bytes());
                out.extend_from_slice(&((self.meta_len + body.len()) as i32).to_le_bytes());
                out.extend_from_slice(&meta);
                out.extend_from_slice(&body);
            } else {
                out.extend_from_slice(&entry.app_id.to_le_bytes());
                out.extend_from_slice(&(entry.size as i32).to_le_bytes());
                out.extend_from_slice(&meta);
                let body_start = entry.offset + 8 + self.meta_len;
                let body_len = entry.size.saturating_sub(self.meta_len);
                if body_start + body_len <= self.data.len() {
                    out.extend_from_slice(&self.data[body_start..body_start + body_len]);
                }
            }
        }
        out.extend_from_slice(&0i32.to_le_bytes());
        if let Some(pos) = string_offset_pos {
            let string_table_pos = out.len() as i64;
            out.extend_from_slice(&(writer.strings.len() as i32).to_le_bytes());
            for s in &writer.strings {
                out.extend_from_slice(s);
                out.push(0);
            }
            out[pos..pos + 8].copy_from_slice(&string_table_pos.to_le_bytes());
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let tmp = PathBuf::from(format!("{}.vigilante.tmp", destination.display()));
        fs::write(&tmp, &out).map_err(|e| e.to_string())?;
        fs::rename(&tmp, destination).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LaunchOption {
    #[serde(rename = "Index")]
    pub index: String,
    #[serde(rename = "SourceIndex")]
    pub source_index: String,
    #[serde(rename = "Executable")]
    pub executable: String,
    #[serde(rename = "Arguments")]
    pub arguments: String,
    #[serde(rename = "WorkingDir")]
    pub working_dir: String,
    #[serde(rename = "Description")]
    pub description: String,
    #[serde(rename = "Type")]
    pub kind: String,
    #[serde(rename = "OsList")]
    pub os_list: String,
    #[serde(rename = "OsArch")]
    pub os_arch: String,
    #[serde(rename = "BetaKey")]
    pub beta_key: String,
    #[serde(rename = "OwnsDlc")]
    pub owns_dlc: String,
}

impl Default for LaunchOption {
    fn default() -> Self {
        Self {
            index: "0".into(),
            source_index: String::new(),
            executable: String::new(),
            arguments: String::new(),
            working_dir: String::new(),
            description: String::new(),
            kind: "default".into(),
            os_list: String::new(),
            os_arch: String::new(),
            beta_key: String::new(),
            owns_dlc: String::new(),
        }
    }
}

impl LaunchOption {
    pub fn summary(&self) -> String {
        let mut parts = vec![self.executable.clone()];
        if !self.arguments.trim().is_empty() {
            parts.push(self.arguments.clone());
        }
        if !self.os_list.trim().is_empty() {
            parts.push(self.os_list.clone());
        }
        parts.join("  ·  ")
    }
    pub fn from_table(index: &str, table: &VdfTable) -> Self {
        let cfg = table.get_table("config");
        let txt = |t: &VdfTable, k: &str| t.get_text(k).unwrap_or_default();
        Self {
            index: index.to_string(),
            source_index: index.to_string(),
            executable: txt(table, "executable"),
            arguments: txt(table, "arguments"),
            working_dir: txt(table, "workingdir"),
            description: txt(table, "description"),
            kind: txt(table, "type"),
            os_list: cfg.map(|c| txt(c, "oslist")).unwrap_or_default(),
            os_arch: cfg.map(|c| txt(c, "osarch")).unwrap_or_default(),
            beta_key: cfg.map(|c| txt(c, "BetaKey")).unwrap_or_default(),
            owns_dlc: cfg.map(|c| txt(c, "ownsdlc")).unwrap_or_default(),
        }
    }
    pub fn to_table(&self, existing: Option<&VdfTable>) -> VdfTable {
        let mut table = existing.cloned().unwrap_or_default();
        table.set_text("executable", &self.executable);
        table.set_text("arguments", &self.arguments);
        table.set_text("workingdir", &self.working_dir);
        table.set_text("description", &self.description);
        table.set_text("type", &self.kind);
        if !self.os_list.is_empty()
            || !self.os_arch.is_empty()
            || !self.beta_key.is_empty()
            || !self.owns_dlc.is_empty()
        {
            let cfg = table.ensure_table("config");
            cfg.set_text("oslist", &self.os_list);
            cfg.set_text("osarch", &self.os_arch);
            cfg.set_text("BetaKey", &self.beta_key);
            cfg.set_text("ownsdlc", &self.owns_dlc);
        } else if let Some(cfg) = table.get_table("config") {
            if cfg.items.is_empty() {
                table.remove("config");
            }
        }
        table
    }
    pub fn read_all(app_body: &VdfTable) -> Vec<LaunchOption> {
        let Some(launch) = app_body
            .get_table("config")
            .and_then(|c| c.get_table("launch"))
        else {
            return Vec::new();
        };
        launch
            .items
            .iter()
            .filter_map(|p| match &p.value {
                VdfValue::Table(t) => Some(LaunchOption::from_table(&p.name, t)),
                _ => None,
            })
            .collect()
    }
    pub fn write_all(app_body: &mut VdfTable, options: &[LaunchOption]) {
        let existing_launch = app_body
            .get_table("config")
            .and_then(|c| c.get_table("launch"))
            .cloned();
        let mut new_launch = VdfTable::default();
        for option in options {
            let name = if option.source_index.is_empty() {
                option.index.clone()
            } else {
                option.source_index.clone()
            };
            let existing = existing_launch
                .as_ref()
                .and_then(|l| l.get_table(&name))
                .cloned();
            new_launch.items.push(VdfProperty::table(
                &option.index,
                option.to_table(existing.as_ref()),
            ));
        }
        let config = app_body.ensure_table("config");
        config.remove("launch");
        config.items.push(VdfProperty::table("launch", new_launch));
    }
    pub fn renumber(options: &mut [LaunchOption]) {
        for (i, o) in options.iter_mut().enumerate() {
            o.index = i.to_string();
        }
    }
    pub fn next_index(options: &[LaunchOption]) -> String {
        let max = options
            .iter()
            .filter_map(|o| o.index.parse::<i32>().ok())
            .max()
            .unwrap_or(-1);
        (max + 1).to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchMod {
    #[serde(rename = "AppId")]
    pub app_id: i32,
    #[serde(rename = "ChangeNumber")]
    pub change_number: u32,
    #[serde(rename = "Original")]
    pub original: Vec<LaunchOption>,
    #[serde(rename = "Desired")]
    pub desired: Vec<LaunchOption>,
    #[serde(rename = "SavedAt")]
    pub saved_at: DateTime<Utc>,
}

impl Default for LaunchMod {
    fn default() -> Self {
        Self {
            app_id: 0,
            change_number: 0,
            original: Vec::new(),
            desired: Vec::new(),
            saved_at: Utc::now(),
        }
    }
}

#[derive(Clone)]
pub struct LaunchModStore {
    path: PathBuf,
    pub mods: Vec<LaunchMod>,
}

impl LaunchModStore {
    pub fn load() -> Self {
        Self::from_path(paths::config_dir().join("launchmods.json"))
    }
    pub fn from_path(path: PathBuf) -> Self {
        let mut mods = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<LaunchMod>>(&s).ok())
            .unwrap_or_default();
        mods.sort_by_key(|m| m.app_id);
        Self { path, mods }
    }
    pub fn is_empty(&self) -> bool {
        self.mods.is_empty()
    }
    pub fn all(&self) -> &[LaunchMod] {
        &self.mods
    }
    pub fn get(&self, app_id: i32) -> Option<&LaunchMod> {
        self.mods.iter().find(|m| m.app_id == app_id)
    }
    fn persist(&self) {
        if self.mods.is_empty() {
            let _ = fs::remove_file(&self.path);
            return;
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.mods) {
            let _ = paths::atomic_write_text(&self.path, &text);
        }
    }
    pub fn save(
        &mut self,
        app_id: i32,
        change_number: u32,
        current: &[LaunchOption],
        desired: &[LaunchOption],
    ) {
        if let Some(existing) = self.mods.iter_mut().find(|m| m.app_id == app_id) {
            existing.desired = desired.to_vec();
            existing.saved_at = Utc::now();
        } else {
            self.mods.push(LaunchMod {
                app_id,
                change_number,
                original: current.to_vec(),
                desired: desired.to_vec(),
                saved_at: Utc::now(),
            });
        }
        self.persist();
    }
    pub fn remove(&mut self, app_id: i32) {
        let before = self.mods.len();
        self.mods.retain(|m| m.app_id != app_id);
        if self.mods.len() != before {
            self.persist();
        }
    }
    pub fn rebase(&mut self, app_id: i32, change_number: u32, current: &[LaunchOption]) -> bool {
        if let Some(m) = self.mods.iter_mut().find(|m| m.app_id == app_id) {
            if m.change_number == change_number {
                return false;
            }
            m.change_number = change_number;
            m.original = current.to_vec();
            self.persist();
            true
        } else {
            false
        }
    }
    pub fn differs(a: &[LaunchOption], b: &[LaunchOption]) -> bool {
        if a.len() != b.len() {
            return true;
        }
        for (x, y) in a.iter().zip(b.iter()) {
            if x.index != y.index
                || x.executable != y.executable
                || x.arguments != y.arguments
                || x.working_dir != y.working_dir
                || x.description != y.description
                || x.kind != y.kind
                || x.os_list != y.os_list
                || x.os_arch != y.os_arch
                || x.beta_key != y.beta_key
                || x.owns_dlc != y.owns_dlc
            {
                return true;
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaunchState {
    pub app_id: i32,
    pub change_number: u32,
    pub current: Vec<LaunchOption>,
    pub install_dir: Option<String>,
    pub is_modded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyResult {
    pub ok: bool,
    pub error: Option<String>,
    pub steam_was_running: bool,
}

pub fn appinfo_path(core: &AppCore) -> Option<PathBuf> {
    core.valid_steam_root()
        .map(|r| r.join("appcache").join("appinfo.vdf"))
}

fn default_backup_dir(appinfo: &Path) -> PathBuf {
    appinfo
        .parent()
        .map(|p| p.join("vigilante-backup"))
        .unwrap_or_else(|| PathBuf::from("vigilante-backup"))
}

fn backup_appinfo(appinfo: &Path) {
    let backup_dir = default_backup_dir(appinfo);
    let _ = fs::create_dir_all(&backup_dir);
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let dest = backup_dir.join(format!("appinfo-{stamp}.vdf"));
    if fs::copy(appinfo, &dest).is_ok() {
        // Keep only the newest backup.
        if let Ok(entries) = fs::read_dir(&backup_dir) {
            let mut backups: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("appinfo-") && n.ends_with(".vdf"))
                        .unwrap_or(false)
                })
                .collect();
            backups.sort_by_key(|p| {
                fs::metadata(p)
                    .and_then(|m| m.modified())
                    .ok()
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
            });
            while backups.len() > 1 {
                let old = backups.remove(0);
                let _ = fs::remove_file(old);
            }
        }
    }
}

pub fn read_state(core: &AppCore, app_id: i64) -> Option<LaunchState> {
    let appinfo = appinfo_path(core)?;
    if !appinfo.exists() {
        return None;
    }
    let file = AppInfoFile::open(&appinfo).ok()?;
    let body = file.read_app_body(app_id as i32)?;
    let options = LaunchOption::read_all(&body);
    let change_number = file
        .entry(app_id as i32)
        .map(|e| e.change_number)
        .unwrap_or(0);
    let mut store = LaunchModStore::load();
    store.rebase(app_id as i32, change_number, &options);
    let install_dir = body
        .get_table("config")
        .and_then(|c| c.get_text("installdir"));
    Some(LaunchState {
        app_id: app_id as i32,
        change_number,
        current: options,
        install_dir,
        is_modded: store.get(app_id as i32).is_some(),
    })
}

pub fn stage(core: &AppCore, app_id: i64, edit: &LaunchEdit) {
    let Some(state) = read_state(core, app_id) else {
        return;
    };
    let mut store = LaunchModStore::load();
    store.save(
        state.app_id,
        state.change_number,
        &state.current,
        &edit.desired,
    );
}

#[derive(Debug, Clone, Default)]
pub struct LaunchEdit {
    pub desired: Vec<LaunchOption>,
}

/// Applies edits to appinfo.vdf, backing it up first. Optionally stops and
/// restarts Steam if it was running.
pub fn apply(
    core: &AppCore,
    edits: &HashMap<i32, Vec<LaunchOption>>,
    restart_steam: bool,
) -> ApplyResult {
    let Some(appinfo) = appinfo_path(core) else {
        return ApplyResult {
            ok: false,
            error: Some("Steam's appinfo cache wasn't found.".into()),
            steam_was_running: false,
        };
    };
    if !appinfo.exists() {
        return ApplyResult {
            ok: false,
            error: Some("Steam's appinfo cache wasn't found.".into()),
            steam_was_running: false,
        };
    }
    if edits.is_empty() {
        return ApplyResult {
            ok: true,
            error: None,
            steam_was_running: false,
        };
    }
    let was_running = steam::is_steam_running();
    if was_running {
        steam::stop_steam();
    }
    let result = (|| -> Result<(), String> {
        backup_appinfo(&appinfo);
        let file = AppInfoFile::open(&appinfo)?;
        let mut full_edits: HashMap<i32, VdfTable> = HashMap::new();
        for (app_id, options) in edits {
            if let Some(mut full) = file.read_app(*app_id) {
                if let Some(body) = full.get_table_mut("appinfo") {
                    LaunchOption::write_all(body, options);
                    full_edits.insert(*app_id, full);
                }
            }
        }
        if full_edits.is_empty() {
            return Ok(());
        }
        file.save_as(&appinfo, &full_edits)?;
        Ok(())
    })();
    if was_running && restart_steam {
        if let Some(root) = core.valid_steam_root() {
            steam::start_steam(&root);
        }
    }
    ApplyResult {
        ok: result.is_ok(),
        error: result.err(),
        steam_was_running: was_running,
    }
}

pub fn reapply(core: &AppCore, app_ids: &[i32], restart_steam: bool) -> ApplyResult {
    let store = LaunchModStore::load();
    let mut edits = HashMap::new();
    for id in app_ids {
        if let Some(m) = store.get(*id) {
            edits.insert(*id, m.desired.clone());
        }
    }
    apply(core, &edits, restart_steam)
}

pub fn restore_all(core: &AppCore, restart_steam: bool) -> ApplyResult {
    let mut store = LaunchModStore::load();
    let all = store.all().to_vec();
    let edits: HashMap<i32, Vec<LaunchOption>> =
        all.iter().map(|m| (m.app_id, m.original.clone())).collect();
    let result = apply(core, &edits, restart_steam);
    if result.ok {
        for m in all {
            store.remove(m.app_id);
        }
    }
    result
}

pub fn find_drifted(core: &AppCore) -> Vec<i32> {
    let store = LaunchModStore::load();
    if store.is_empty() {
        return Vec::new();
    }
    let Some(appinfo) = appinfo_path(core) else {
        return Vec::new();
    };
    if !appinfo.exists() {
        return Vec::new();
    }
    let Ok(file) = AppInfoFile::open(&appinfo) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in store.all() {
        if let Some(body) = file.read_app_body(m.app_id) {
            let current = LaunchOption::read_all(&body);
            if LaunchModStore::differs(&current, &m.desired) {
                out.push(m.app_id);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_test_appinfo(version: u32) -> Vec<u8> {
        let indexed = version >= MAGIC_29;
        let mut out = Vec::new();
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        let str_pos = if indexed {
            let p = out.len();
            out.extend_from_slice(&0i64.to_le_bytes());
            Some(p)
        } else {
            None
        };
        let mut w = Writer::new(Vec::new());
        let mut appinfo = VdfTable::default();
        let mut cfg = VdfTable::default();
        cfg.set_text("installdir", "TestGame");
        let mut launch = VdfTable::default();
        let mut opt = VdfTable::default();
        opt.set_text("executable", "game.exe");
        opt.set_text("arguments", "-foo");
        opt.set_text("type", "default");
        launch.items.push(VdfProperty::table("0", opt));
        cfg.items.push(VdfProperty::table("launch", launch));
        appinfo.items.push(VdfProperty::table("config", cfg));
        let mut root = VdfTable::default();
        root.items.push(VdfProperty::table("appinfo", appinfo));
        w.write_table(&root, indexed).unwrap();
        let body = std::mem::take(&mut w.out);
        let strings = w.strings.clone();
        let meta_len = if version < MAGIC_28 { 40 } else { 60 };
        let mut meta = vec![0u8; meta_len];
        if meta_len >= 60 {
            let digest = Sha1::digest(&body);
            meta[40..60].copy_from_slice(&digest);
        }
        out.extend_from_slice(&730i32.to_le_bytes());
        out.extend_from_slice(&((meta_len + body.len()) as i32).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend_from_slice(&body);
        out.extend_from_slice(&0i32.to_le_bytes());
        if let Some(p) = str_pos {
            let pos = out.len() as i64;
            out.extend_from_slice(&(strings.len() as i32).to_le_bytes());
            for s in &strings {
                out.extend_from_slice(s);
                out.push(0);
            }
            out[p..p + 8].copy_from_slice(&pos.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_and_writes_launch_options() {
        for version in [MAGIC_27, MAGIC_28, MAGIC_29] {
            let dir = std::env::temp_dir().join(format!(
                "vigilante-appinfo-test-{}-{version}",
                std::process::id()
            ));
            let _ = fs::create_dir_all(&dir);
            let path = dir.join("appinfo.vdf");
            fs::write(&path, build_test_appinfo(version)).unwrap();
            let file = AppInfoFile::open(&path).unwrap();
            assert_eq!(file.entry(730).unwrap().change_number, 0);
            let body = file.read_app_body(730).unwrap();
            let opts = LaunchOption::read_all(&body);
            assert_eq!(opts.len(), 1);
            assert_eq!(opts[0].executable, "game.exe");
            assert_eq!(opts[0].arguments, "-foo");
            assert_eq!(
                body.get_table("config")
                    .unwrap()
                    .get_text("installdir")
                    .as_deref(),
                Some("TestGame")
            );

            let mut full = file.read_app(730).unwrap();
            let mut edited = opts.clone();
            edited[0].arguments = "-bar -baz".into();
            edited.push(LaunchOption {
                index: "1".into(),
                executable: "tool.exe".into(),
                kind: "option1".into(),
                description: "Tool".into(),
                ..Default::default()
            });
            LaunchOption::write_all(full.get_table_mut("appinfo").unwrap(), &edited);
            let mut edits = HashMap::new();
            edits.insert(730, full);
            file.save_as(&path, &edits).unwrap();

            let file2 = AppInfoFile::open(&path).unwrap();
            let body2 = file2.read_app_body(730).unwrap();
            let opts2 = LaunchOption::read_all(&body2);
            assert_eq!(opts2.len(), 2);
            assert_eq!(opts2[0].arguments, "-bar -baz");
            assert_eq!(opts2[1].executable, "tool.exe");
            assert_eq!(opts2[1].kind, "option1");
            assert_eq!(opts2[1].description, "Tool");
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
