use std::path::PathBuf;

use futures_util::StreamExt;
use reqwest::header::CONTENT_DISPOSITION;
use reqwest::Response;
use tokio::io::AsyncWriteExt;

use crate::models::DownloadedFile;
use crate::paths;

pub fn sanitize_file_name(name: &str) -> String {
    let trimmed = name.trim().trim_matches('"');
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let mut out = String::new();
    for ch in base.chars() {
        if ch == '\0'
            || ch == '/'
            || ch == '\\'
            || ch == ':'
            || ch == '*'
            || ch == '?'
            || ch == '"'
            || ch == '<'
            || ch == '>'
            || ch == '|'
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "file.bin".to_string()
    } else {
        out
    }
}

fn content_disposition_filename(res: &Response) -> Option<String> {
    let raw = res.headers().get(CONTENT_DISPOSITION)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("filename=") {
            return Some(rest.trim().trim_matches('"').to_string());
        }
        if let Some(rest) = part.strip_prefix("filename*=") {
            // RFC 5987: UTF-8''name
            let value = rest.rsplit("''").next().unwrap_or(rest);
            if let Ok(decoded) = percent_encoding::percent_decode_str(value).decode_utf8() {
                return Some(decoded.to_string());
            }
        }
    }
    None
}

/// Stream a reqwest response into the shared staging directory.
pub type ProgressFn = std::sync::Arc<dyn Fn(i64, Option<i64>) + Send + Sync>;

pub async fn save_response_to_staging(
    res: Response,
    fallback_name: &str,
    progress: Option<&(dyn Fn(i64, Option<i64>) + Send + Sync)>,
) -> Result<DownloadedFile, String> {
    let file_name = content_disposition_filename(&res)
        .map(|s| sanitize_file_name(&s))
        .unwrap_or_else(|| sanitize_file_name(fallback_name));
    let total = res.content_length().map(|v| v as i64);
    let dir = paths::staging_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let path = dir.join(&file_name);
    let mut file = tokio::fs::File::create(&path)
        .await
        .map_err(|e| e.to_string())?;
    let mut stream = res.bytes_stream();
    let mut written: i64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        written += chunk.len() as i64;
        if let Some(cb) = progress {
            cb(written, total);
        }
    }
    file.flush().await.ok();
    if let Some(cb) = progress {
        cb(written, Some(total.unwrap_or(written)));
    }
    Ok(DownloadedFile {
        file_path: path,
        file_name,
    })
}

pub fn new_staging_path(file_name: &str) -> PathBuf {
    paths::staging_dir().join(sanitize_file_name(file_name))
}

pub fn delete_staged(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
}

pub fn is_zip(path: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 4 && bytes[0] == b'P' && bytes[1] == b'K' && bytes[2] == 3 && bytes[3] == 4
}

pub fn is_steam_manifest(path: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() >= 4 && bytes[0] == 208 && bytes[1] == 23 && bytes[2] == 246 && bytes[3] == 113
}
