//! Local playtime reader/editor for Steam's `localconfig.vdf`.
//! Port of `LuaToolsGui.Services.GameData.PlaytimeService` and
//! `SteamAccount`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

const APPS_PATH: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
const STEAM_ID64_BASE: u64 = 76561197960265728;

pub fn current_account_id(steam_root: &Path) -> Option<u32> {
    let path = steam_root.join("config/loginusers.vdf");
    let text = fs::read_to_string(path).ok()?;
    from_login_users(&text)
}

pub fn from_login_users(vdf: &str) -> Option<u32> {
    static USER_RE: OnceLock<Regex> = OnceLock::new();
    static PAIR_RE: OnceLock<Regex> = OnceLock::new();
    let user_re = USER_RE.get_or_init(|| Regex::new(r#""(\d{17})"\s*\{([^}]*)\}"#).unwrap());
    let pair_re = PAIR_RE.get_or_init(|| Regex::new(r#""(\w+)"\s*"([^"]*)""#).unwrap());
    let mut best: Option<(u64, i64)> = None;
    for cap in user_re.captures_iter(vdf) {
        let Ok(steam_id) = cap[1].parse::<u64>() else {
            continue;
        };
        let block = &cap[2];
        let mut most_recent = false;
        let mut timestamp = 0i64;
        for p in pair_re.captures_iter(block) {
            let key = p[1].to_ascii_lowercase();
            let val = &p[2];
            if key == "mostrecent" && val == "1" {
                most_recent = true;
            } else if key == "timestamp" {
                timestamp = val.parse().unwrap_or(0);
            }
        }
        if most_recent {
            return to_account_id(steam_id);
        }
        match best {
            Some((_, ts)) if ts >= timestamp => {}
            _ => best = Some((steam_id, timestamp)),
        }
    }
    best.and_then(|(id, _)| to_account_id(id))
}

fn to_account_id(steam_id64: u64) -> Option<u32> {
    if steam_id64 <= STEAM_ID64_BASE {
        return None;
    }
    Some((steam_id64 - STEAM_ID64_BASE) as u32)
}

pub fn localconfig_path(steam_root: &Path) -> Option<PathBuf> {
    let acct = current_account_id(steam_root)?;
    Some(
        steam_root
            .join("userdata")
            .join(acct.to_string())
            .join("config/localconfig.vdf"),
    )
}

pub fn get_minutes(steam_root: &Path, app_id: i64) -> Option<i32> {
    let path = localconfig_path(steam_root)?;
    let bytes = fs::read(path).ok()?;
    let text = decode(&bytes).0;
    minutes_from_vdf(&text, app_id)
}

pub fn set_minutes(steam_root: &Path, app_id: i64, minutes: i32) -> Result<(), String> {
    if crate::steam::is_steam_running() {
        return Err("Steam is running; it would overwrite the file on exit.".into());
    }
    let path = localconfig_path(steam_root)
        .filter(|p| p.exists())
        .ok_or_else(|| "Steam's localconfig.vdf wasn't found.".to_string())?;
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    let (text, bom) = decode(&bytes);
    let updated = set_minutes_in_vdf(&text, app_id, minutes.max(0))
        .ok_or_else(|| "No apps section in localconfig.vdf.".to_string())?;
    let bak = PathBuf::from(format!("{}.bak", path.display()));
    if !bak.exists() {
        let _ = fs::copy(&path, &bak);
    }
    let mut out = Vec::with_capacity(bom.len() + updated.len());
    out.extend_from_slice(&bom);
    out.extend_from_slice(updated.as_bytes());
    crate::paths::atomic_write_bytes(&path, &out).map_err(|e| e.to_string())
}

fn decode(bytes: &[u8]) -> (String, Vec<u8>) {
    let has_bom = bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
    let text = String::from_utf8_lossy(if has_bom { &bytes[3..] } else { bytes }).to_string();
    let bom = if has_bom {
        vec![0xEF, 0xBB, 0xBF]
    } else {
        Vec::new()
    };
    (text, bom)
}

#[derive(Debug, Clone, Copy)]
struct Token {
    kind: char, // '{', '}', or '"'
    start: usize,
    length: usize,
}

fn tokens(s: &str) -> Vec<Token> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == '{' || c == '}' {
            out.push(Token {
                kind: c,
                start: i,
                length: 1,
            });
            i += 1;
        } else if c == '/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if c == '"' {
            let start = i + 1;
            i = start;
            while i < bytes.len() && bytes[i] != b'"' {
                if bytes[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            let end = i.min(bytes.len());
            out.push(Token {
                kind: '"',
                start,
                length: end.saturating_sub(start),
            });
            if i < bytes.len() {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn token_text(s: &str, t: Token) -> &str {
    &s[t.start..(t.start + t.length).min(s.len())]
}

fn matches_path(stack: &[String], path: &[&str]) -> bool {
    stack.len() == path.len()
        && stack
            .iter()
            .zip(path.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn find_block(s: &str, path: &[&str]) -> Option<(usize, usize)> {
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut open_pos: Option<usize> = None;
    for t in tokens(s) {
        match t.kind {
            '{' => {
                stack.push(pending.take().unwrap_or_default());
                if open_pos.is_none() && matches_path(&stack, path) {
                    open_pos = Some(t.start);
                }
            }
            '}' => {
                if let Some(open) = open_pos {
                    if matches_path(&stack, path) {
                        return Some((open, t.start));
                    }
                }
                stack.pop();
                pending = None;
            }
            _ => {
                if pending.is_none() {
                    pending = Some(token_text(s, t).to_string());
                } else {
                    pending = None;
                }
            }
        }
    }
    None
}

fn find_value(s: &str, open: usize, close: usize, key: &str) -> Option<(usize, usize)> {
    let mut depth = 0i32;
    let mut expect_key = false;
    let mut is_target = false;
    for t in tokens(s) {
        if t.start <= open {
            continue;
        }
        if t.start >= close {
            break;
        }
        match t.kind {
            '{' => {
                depth += 1;
                expect_key = false;
            }
            '}' => {
                depth -= 1;
            }
            _ => {
                if depth > 0 {
                    continue;
                }
                if expect_key {
                    if is_target {
                        return Some((t.start, t.length));
                    }
                    expect_key = false;
                } else {
                    is_target = token_text(s, t).eq_ignore_ascii_case(key);
                    expect_key = true;
                }
            }
        }
    }
    None
}

fn find_app(s: &str, app_id: i64) -> Option<(usize, usize)> {
    let app_text = app_id.to_string();
    let mut path: Vec<&str> = APPS_PATH.to_vec();
    path.push(&app_text);
    find_block(s, &path)
}

pub fn minutes_from_vdf(vdf: &str, app_id: i64) -> Option<i32> {
    let (open, close) = find_app(vdf, app_id)?;
    let (start, len) = find_value(vdf, open, close, "Playtime")?;
    vdf[start..start + len].parse::<i32>().ok()
}

fn line_start(s: &str, pos: usize) -> usize {
    match s[..pos.min(s.len())].rfind('\n') {
        Some(i) => i + 1,
        None => 0,
    }
}

fn indent_before(s: &str, pos: usize) -> String {
    let start = line_start(s, pos);
    let bytes = s.as_bytes();
    let mut end = start;
    while end < bytes.len() && (bytes[end] == b'\t' || bytes[end] == b' ') {
        end += 1;
    }
    s[start..end].to_string()
}

pub fn set_minutes_in_vdf(vdf: &str, app_id: i64, minutes: i32) -> Option<String> {
    let text = minutes.to_string();
    if let Some((open, close)) = find_app(vdf, app_id) {
        if let Some((start, len)) = find_value(vdf, open, close, "Playtime") {
            let mut out = String::with_capacity(vdf.len() + 32);
            out.push_str(&vdf[..start]);
            out.push_str(&text);
            out.push_str(&vdf[start + len..]);
            return Some(out);
        }
        let indent = format!("{}\t", indent_before(vdf, close));
        let insert_at = line_start(vdf, close);
        let mut out = String::with_capacity(vdf.len() + 64);
        out.push_str(&vdf[..insert_at]);
        out.push_str(&format!("{indent}\"Playtime\"\t\t\"{text}\"\n"));
        out.push_str(&vdf[insert_at..]);
        return Some(out);
    }
    if let Some((_, close)) = find_block(vdf, &APPS_PATH) {
        let indent = format!("{}\t", indent_before(vdf, close));
        let insert_at = line_start(vdf, close);
        let mut out = String::with_capacity(vdf.len() + 96);
        out.push_str(&vdf[..insert_at]);
        out.push_str(&format!(
            "{indent}\"{app_id}\"\n{indent}{{\n{indent}\t\"Playtime\"\t\t\"{text}\"\n{indent}}}\n"
        ));
        out.push_str(&vdf[insert_at..]);
        return Some(out);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_playtime() {
        let vdf = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"730\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"Playtime\"\t\t\"120\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
        assert_eq!(minutes_from_vdf(vdf, 730), Some(120));
        let updated = set_minutes_in_vdf(vdf, 730, 999).unwrap();
        assert_eq!(minutes_from_vdf(&updated, 730), Some(999));
        let inserted = set_minutes_in_vdf(&updated, 570, 42).unwrap();
        assert_eq!(minutes_from_vdf(&inserted, 570), Some(42));
        assert_eq!(minutes_from_vdf(&inserted, 730), Some(999));
    }

    #[test]
    fn picks_most_recent_account() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"MostRecent\"\t\t\"0\"\n\t\t\"timestamp\"\t\t\"10\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n";
        assert_eq!(
            from_login_users(vdf),
            Some((76561198000000002 - STEAM_ID64_BASE) as u32)
        );
    }
}
