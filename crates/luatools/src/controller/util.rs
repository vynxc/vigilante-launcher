//! Pure helpers shared between controller logic and the desktop UI.

use std::hash::{Hash, Hasher};

use regex::Regex;

use crate::steam::LoaderHint;

/// Vertical 2:3 Steam library capsule used by the grid view.
pub fn game_cover_url(app_id: i64) -> String {
    format!(
        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/{app_id}/library_600x900_2x.jpg"
    )
}

/// Formats bytes with binary units as shown in the library/detail panes.
pub fn format_size_binary(bytes: i64) -> String {
    if bytes <= 0 {
        return "—".into();
    }
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut idx = 0;
    while value >= 1024.0 && idx < units.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", value as i64, units[idx])
    } else {
        format!("{value:.1} {}", units[idx])
    }
}

pub fn format_playtime(minutes: i32) -> String {
    let mins = minutes.max(0);
    if mins >= 60 {
        format!("{}h {}m", mins / 60, mins % 60)
    } else {
        format!("{mins}m")
    }
}

pub fn format_bytes(bytes: i64) -> String {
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

pub fn format_size_mb(bytes: i64) -> String {
    if bytes <= 0 {
        return String::new();
    }
    let gb = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

pub fn pretty_os(os: &str) -> String {
    match os.to_ascii_lowercase().as_str() {
        "windows" => "Windows".into(),
        "macos" | "macosx" => "macOS".into(),
        "linux" => "Linux".into(),
        _ => os.to_string(),
    }
}

pub fn extract_app_id(input: &str) -> Option<i64> {
    let t = input.trim();
    if t.len() >= 5 && t.bytes().all(|b| b.is_ascii_digit()) {
        return t.parse::<i64>().ok();
    }
    let re = Regex::new(r"(?i)/app/(\d+)").ok()?;
    re.captures(t).and_then(|c| c[1].parse::<i64>().ok())
}

pub fn extract_app_id_any(input: &str) -> Option<i64> {
    if let Some(id) = extract_app_id(input) {
        return Some(id);
    }
    let t = input.trim();
    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
        return t.parse::<i64>().ok();
    }
    let re = Regex::new(r"(?i)(?:steamdb\.info/app/|steamcommunity\.com/app/|steam://(?:store|install|run|rungameid)/)(\d+)").ok()?;
    re.captures(t).and_then(|c| c[1].parse::<i64>().ok())
}

// ---------------------------------------------------------------------------
// Chrome: top bar, sidebar, overlays
// ---------------------------------------------------------------------------

pub fn loader_name(loader: LoaderHint) -> &'static str {
    match loader {
        LoaderHint::SteamFreebooter => "steam-freebooter",
        LoaderHint::SlsSteam => "SLSsteam",
        LoaderHint::None => "None",
    }
}

pub fn mode_display_name(mode: &str) -> String {
    match mode {
        "Bst" => "BetterSteamTools".into(),
        "SteamFreebooter" => "steam-freebooter".into(),
        "SlsSteam" => "SLSsteam".into(),
        "Custom" => "Custom Unlocker".into(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Add
// ---------------------------------------------------------------------------

pub fn steam_header_url(appid: &i64) -> String {
    format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg")
}

// ---------------------------------------------------------------------------
// Manage
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

pub fn cua_extract_first_zip_entry(zip_path: &std::path::Path, dest: &std::path::Path) -> bool {
    let Ok(file) = std::fs::File::open(zip_path) else {
        return false;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    for i in 0..archive.len() {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(mut out) = std::fs::File::create(dest) else {
            return false;
        };
        return std::io::copy(&mut entry, &mut out).is_ok();
    }
    false
}

pub fn toggle_manifest_pin_text(text: &str, depot_id: i64) -> String {
    let re_sig = format!(r"(?i)^setmanifestid\s*\(\s*{depot_id}\s*,");
    let Ok(re) = Regex::new(&re_sig) else {
        return text.to_string();
    };
    let mut active_exists = false;
    let mut commented_exists = false;
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("--") {
            if re.is_match(rest.trim_start()) {
                commented_exists = true;
            }
        } else if re.is_match(trimmed) {
            active_exists = true;
        }
    }
    let comment = active_exists;
    if !active_exists && !commented_exists {
        return text.to_string();
    }
    text.split('\n')
        .map(|line| {
            let trimmed = line.trim_start();
            let indent_len = line.len() - trimmed.len();
            let indent = &line[..indent_len];
            if let Some(rest) = trimmed.strip_prefix("--") {
                if re.is_match(rest.trim_start()) {
                    if comment {
                        return line.to_string();
                    }
                    let rest = rest.strip_prefix(' ').unwrap_or(rest);
                    return format!("{indent}{rest}");
                }
            } else if re.is_match(trimmed) && comment {
                return format!("{indent}-- {trimmed}");
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn toggle_addappid_text(text: &str, depot_id: i64) -> String {
    let re_sig = format!(r"(?i)^addappid\s*\(\s*{depot_id}\s*[,)]");
    let Ok(re) = Regex::new(&re_sig) else {
        return text.to_string();
    };
    let mut active_exists = false;
    let mut commented_exists = false;
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("--") {
            if re.is_match(rest.trim_start()) {
                commented_exists = true;
            }
        } else if re.is_match(trimmed) {
            active_exists = true;
        }
    }
    let comment = active_exists;
    if !active_exists && !commented_exists {
        return text.to_string();
    }
    text.split('\n')
        .map(|line| {
            let trimmed = line.trim_start();
            let indent_len = line.len() - trimmed.len();
            let indent = &line[..indent_len];
            if let Some(rest) = trimmed.strip_prefix("--") {
                if re.is_match(rest.trim_start()) {
                    if comment {
                        return line.to_string();
                    }
                    let rest = rest.strip_prefix(' ').unwrap_or(rest);
                    return format!("{indent}{rest}");
                }
            } else if re.is_match(trimmed) && comment {
                return format!("{indent}-- {trimmed}");
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn lua_dir_fingerprint(dir: &std::path::Path) -> u64 {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .map(|x| x.eq_ignore_ascii_case("lua"))
                        .unwrap_or(false)
                })
                .filter_map(|e| {
                    let meta = e.metadata().ok()?;
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    Some((e.file_name(), meta.len(), modified))
                })
                .collect()
        })
        .unwrap_or_default();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    entries.hash(&mut hasher);
    hasher.finish()
}
