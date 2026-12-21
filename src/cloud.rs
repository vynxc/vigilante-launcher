//! Local Steam Cloud backend.
//!
//! Steam's AutoCloud talks to `CClientUnifiedServiceTransport` RPCs
//! (`Cloud.GetAppFileChangelist#1`, `Cloud.ClientBeginFileUpload#1`, ...).
//! For spoofed/unowned apps the real Steam backend rejects uploads with
//! `Access Denied`. This module implements those RPCs in-process against a
//! local filesystem store (and a tiny loopback HTTP server for the blob PUT/GET
//! requests Steam issues after the RPC handshake). No S3 or remote service is
//! involved; saves are kept under `~/.config/steam-freebooter/cloudsave`.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
struct StoredCloudFile {
    name: String,
    sha: Vec<u8>,
    timestamp: u64,
    size: u32,
}

struct CloudInner {
    root: PathBuf,
    steam_id: String,
}

pub struct LocalCloud {
    inner: Arc<CloudInner>,
    port: u16,
}

impl LocalCloud {
    pub fn start(steam_dir: &Path) -> io::Result<Arc<Self>> {
        Self::start_in(steam_dir, local_cloud_dir())
    }

    pub fn start_in(steam_dir: &Path, root: PathBuf) -> io::Result<Arc<Self>> {
        let steam_id = steam_account_id(steam_dir);
        fs::create_dir_all(root.join(&steam_id))?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let inner = Arc::new(CloudInner { root, steam_id });
        let thread_inner = inner.clone();
        std::thread::Builder::new()
            .name("freebooter-cloud-local".to_string())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let inner = thread_inner.clone();
                    let _ = std::thread::Builder::new()
                        .name("freebooter-cloud-http".to_string())
                        .spawn(move || {
                            let _ = handle_http_connection(stream, &inner);
                        });
                }
            })?;
        Ok(Arc::new(Self { inner, port }))
    }

    pub fn url_host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    pub fn steam_id(&self) -> &str {
        &self.inner.steam_id
    }

    pub fn handle_rpc(&self, method: &str, req: &[u8]) -> Option<Vec<u8>> {
        handle_rpc(&self.inner, self.port, method, req)
    }
}

pub fn local_cloud_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("SF_CLOUD_LOCAL_DIR") {
        return PathBuf::from(path);
    }
    crate::config::config_dir()
        .map(|dir| dir.join("cloudsave"))
        .unwrap_or_else(|_| PathBuf::from(".steam-freebooter-cloudsave"))
}

fn handle_rpc(inner: &CloudInner, port: u16, method: &str, req: &[u8]) -> Option<Vec<u8>> {
    let url_host = format!("127.0.0.1:{port}");
    match method {
        "Cloud.GetAppFileChangelist#1" => {
            let fields = parse_fields(req)?;
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let files = inner.list_files(appid).unwrap_or_default();
            let change_number = inner.current_change_number(appid, &files);
            let mut prefixes: Vec<String> = Vec::new();
            let mut entries: Vec<(String, Option<u32>, &StoredCloudFile)> = Vec::new();
            for file in &files {
                let canonical = normalize_cloud_name(&file.name);
                if let Some((prefix, relative)) = split_path_prefix(&canonical) {
                    let index = prefixes
                        .iter()
                        .position(|existing| existing == prefix)
                        .unwrap_or_else(|| {
                            prefixes.push(prefix.to_string());
                            prefixes.len() - 1
                        });
                    entries.push((relative.to_string(), Some(index as u32), file));
                } else {
                    entries.push((canonical, None, file));
                }
            }
            let default_prefix_index = prefixes.len() as u32;
            let mut out = Vec::new();
            put_varint_field(&mut out, 1, change_number);
            for (name, prefix_index, file) in entries {
                let prefix_index = prefix_index.unwrap_or(default_prefix_index);
                put_message_field(&mut out, 2, &encode_client_file(file, &name, prefix_index));
            }
            put_varint_field(&mut out, 3, 0);
            for prefix in &prefixes {
                put_string_field(&mut out, 4, prefix);
            }
            put_string_field(&mut out, 5, "sf-cloud-server");
            put_varint_field(&mut out, 6, 0);
            Some(out)
        }
        "Cloud.ClientGetAppQuotaUsage#1" => {
            let fields = parse_fields(req)?;
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let files = inner.list_files(appid).unwrap_or_default();
            let existing_files = files.len().min(u32::MAX as usize) as u64;
            let existing_bytes: u64 = files.iter().map(|f| f.size as u64).sum();
            let mut out = Vec::new();
            put_varint_field(&mut out, 1, existing_files);
            put_varint_field(&mut out, 2, existing_bytes);
            put_varint_field(&mut out, 3, 10_000);
            put_varint_field(&mut out, 4, 1_073_741_824);
            Some(out)
        }
        "Cloud.BeginAppUploadBatch#1" => {
            let fields = parse_fields(req).unwrap_or_default();
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let files = inner.list_files(appid).unwrap_or_default();
            let app_change_number = inner.next_change_number(appid, &files);
            let mut out = Vec::new();
            put_varint_field(&mut out, 1, now_secs());
            put_varint_field(&mut out, 4, app_change_number);
            Some(out)
        }
        "Cloud.ClientBeginFileUpload#1" => {
            let fields = parse_fields(req)?;
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let file_size = field_varint(&fields, 2).unwrap_or(0);
            let filename = field_bytes(&fields, 6)
                .map(|b| normalize_cloud_name(&String::from_utf8_lossy(b)))
                .unwrap_or_default();
            if let Some(sha) = field_bytes(&fields, 4) {
                let _ = inner.write_sha(appid, &filename, sha);
            }
            let mut block = Vec::new();
            put_string_field(&mut block, 1, &url_host);
            put_string_field(&mut block, 2, &blob_path(inner, appid, &filename, "PUT"));
            put_varint_field(&mut block, 3, 0);
            put_varint_field(&mut block, 4, 4);
            put_varint_field(&mut block, 6, 0);
            put_varint_field(&mut block, 7, file_size);

            let mut out = Vec::new();
            put_varint_field(&mut out, 1, 0);
            put_message_field(&mut out, 2, &block);
            Some(out)
        }
        "Cloud.ClientCommitFileUpload#1" => {
            let fields = parse_fields(req).unwrap_or_default();
            let succeeded = field_varint(&fields, 1).map(|v| v != 0).unwrap_or(true);
            let mut out = Vec::new();
            put_varint_field(&mut out, 1, u64::from(succeeded));
            Some(out)
        }
        "Cloud.CompleteAppUploadBatchBlocking#1" => Some(Vec::new()),
        "Cloud.ClientDeleteFile#1" => {
            let fields = parse_fields(req)?;
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let filename = field_bytes(&fields, 2)
                .map(|b| normalize_cloud_name(&String::from_utf8_lossy(b)))
                .unwrap_or_default();
            let _ = inner.delete_file(appid, &filename);
            Some(Vec::new())
        }
        "Cloud.ClientFileDownload#1" => {
            let fields = parse_fields(req)?;
            let appid = field_varint(&fields, 1).unwrap_or(0) as u32;
            let requested = field_bytes(&fields, 2)
                .map(|b| normalize_cloud_name(&String::from_utf8_lossy(b)))
                .unwrap_or_default();
            let filename = inner.resolve_file_name(appid, &requested);
            let info = inner.file_info(appid, &filename).ok().flatten();
            let (size, sha, timestamp) = info
                .map(|(size, sha, ts)| (size as u64, sha, ts))
                .unwrap_or((0, Vec::new(), 0));
            let mut out = Vec::new();
            put_varint_field(&mut out, 1, appid as u64);
            put_varint_field(&mut out, 2, size);
            put_varint_field(&mut out, 3, size);
            put_bytes_field(&mut out, 4, &sha);
            put_varint_field(&mut out, 5, timestamp);
            put_varint_field(&mut out, 6, 0);
            put_string_field(&mut out, 7, &url_host);
            put_string_field(&mut out, 8, &blob_path(inner, appid, &filename, "GET"));
            put_varint_field(&mut out, 9, 0);
            put_varint_field(&mut out, 11, 0);
            Some(out)
        }
        _ => None,
    }
}

fn encode_client_file(file: &StoredCloudFile, name: &str, prefix_index: u32) -> Vec<u8> {
    let mut out = Vec::new();
    put_string_field(&mut out, 1, name);
    put_bytes_field(&mut out, 2, &file.sha);
    put_varint_field(&mut out, 3, file.timestamp);
    put_varint_field(&mut out, 4, file.size as u64);
    put_varint_field(&mut out, 5, 0);
    put_varint_field(&mut out, 6, 0xFFFF_FFFF);
    put_varint_field(&mut out, 7, prefix_index as u64);
    put_varint_field(&mut out, 8, 0);
    out
}

fn blob_path(inner: &CloudInner, appid: u32, filename: &str, _method: &str) -> String {
    format!(
        "/cloud/blob/{}/{}/{}",
        inner.steam_id,
        appid,
        percent_encode_path(filename)
    )
}

impl CloudInner {
    fn app_root(&self, appid: u32) -> PathBuf {
        self.root.join(&self.steam_id).join(appid.to_string())
    }

    fn file_path(&self, appid: u32, filename: &str) -> io::Result<PathBuf> {
        let mut path = self.app_root(appid);
        path.push(safe_relative_path(filename)?);
        Ok(path)
    }

    fn list_files(&self, appid: u32) -> io::Result<Vec<StoredCloudFile>> {
        let root = self.app_root(appid);
        let mut files = Vec::new();
        if !root.exists() {
            return Ok(files);
        }
        collect_files(&root, &root, &mut files)?;
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(files)
    }

    fn change_file_path(&self, appid: u32) -> PathBuf {
        self.root
            .join(&self.steam_id)
            .join(".meta")
            .join(format!("{appid}.change"))
    }

    fn read_change_number(&self, appid: u32) -> Option<u64> {
        fs::read_to_string(self.change_file_path(appid))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
    }

    fn write_change_number(&self, appid: u32, value: u64) -> io::Result<()> {
        let path = self.change_file_path(appid);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, value.to_string())
    }

    fn current_change_number(&self, appid: u32, files: &[StoredCloudFile]) -> u64 {
        if let Some(value) = self.read_change_number(appid) {
            return value;
        }
        if files.is_empty() {
            return 0;
        }
        let value = changelist_number(files);
        let _ = self.write_change_number(appid, value);
        value
    }

    fn next_change_number(&self, appid: u32, files: &[StoredCloudFile]) -> u64 {
        let current = self.read_change_number(appid).unwrap_or_else(|| {
            if files.is_empty() {
                0
            } else {
                changelist_number(files)
            }
        });
        let mut next = current.wrapping_add(1);
        if next == 0 {
            next = 1;
        }
        let _ = self.write_change_number(appid, next);
        next
    }

    fn resolve_file_name(&self, appid: u32, requested: &str) -> String {
        let requested = normalize_cloud_name(requested);
        if self
            .file_path(appid, &requested)
            .is_ok_and(|path| path.exists())
        {
            return requested;
        }
        let requested_relative = split_path_prefix(&requested).map(|(_, relative)| relative);
        if let Ok(files) = self.list_files(appid) {
            if let Some(file) = files.iter().find(|file| {
                file.name == requested
                    || split_path_prefix(&file.name).map(|(_, relative)| relative)
                        == requested_relative
            }) {
                return file.name.clone();
            }
        }
        requested
    }

    fn file_info(&self, appid: u32, filename: &str) -> io::Result<Option<(u32, Vec<u8>, u64)>> {
        let path = self.file_path(appid, filename)?;
        if !path.exists() {
            return Ok(None);
        }
        let metadata = fs::metadata(&path)?;
        Ok(Some((
            metadata.len().min(u32::MAX as u64) as u32,
            read_sha_sidecar(&path).unwrap_or_default(),
            modified_secs(&metadata),
        )))
    }

    fn write_sha(&self, appid: u32, filename: &str, sha: &[u8]) -> io::Result<()> {
        let path = self.file_path(appid, filename)?;
        let sha_path = sha_sidecar_path(&path);
        if let Some(parent) = sha_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(sha_path, hex::encode(sha))
    }

    fn write_blob(&self, appid: u32, filename: &str, body: &[u8]) -> io::Result<()> {
        let path = self.file_path(appid, filename)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("sf-cloud-tmp");
        fs::write(&tmp, body)?;
        fs::rename(tmp, path)
    }

    fn read_blob(&self, appid: u32, filename: &str) -> io::Result<Option<Vec<u8>>> {
        let path = self.file_path(appid, filename)?;
        if !path.exists() {
            return Ok(None);
        }
        fs::read(path).map(Some)
    }

    fn delete_file(&self, appid: u32, filename: &str) -> io::Result<()> {
        let path = self.file_path(appid, filename)?;
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        match fs::remove_file(sha_sidecar_path(&path)) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        Ok(())
    }
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<StoredCloudFile>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_files(root, &path, out)?;
        } else if file_type.is_file() && !is_sha_sidecar(&path) && !is_tmp_file(&path) {
            let Some(name) = relative_name(root, &path) else {
                continue;
            };
            let metadata = entry.metadata()?;
            let sha = read_sha_sidecar(&path).unwrap_or_default();
            out.push(StoredCloudFile {
                name,
                sha,
                timestamp: modified_secs(&metadata),
                size: metadata.len().min(u32::MAX as u64) as u32,
            });
        }
    }
    Ok(())
}

fn relative_name(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in rel.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        parts.push(part.to_str()?.to_string());
    }
    Some(parts.join("/"))
}

fn is_sha_sidecar(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".sha1"))
}

fn is_tmp_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("sf-cloud-tmp")
}

fn sha_sidecar_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".sha1");
    path.with_file_name(name)
}

fn read_sha_sidecar(path: &Path) -> io::Result<Vec<u8>> {
    let text = fs::read_to_string(sha_sidecar_path(path))?;
    hex::decode(text.trim()).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn split_path_prefix(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix('%')?;
    let end = rest.find('%')?;
    let prefix_len = end + 2;
    let prefix = &name[..prefix_len];
    let relative = &name[prefix_len..];
    let relative = relative.strip_prefix('/').unwrap_or(relative);
    if relative.is_empty() {
        None
    } else {
        Some((prefix, relative))
    }
}

fn normalize_cloud_name(name: &str) -> String {
    if let Some((prefix, relative)) = split_path_prefix(name) {
        if name.as_bytes().get(prefix.len()) == Some(&b'/') {
            return format!("{prefix}{relative}");
        }
    }
    name.to_string()
}

fn safe_relative_path(path: &str) -> io::Result<PathBuf> {
    if path.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty path"));
    }
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsafe path")),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty path"));
    }
    Ok(out)
}

fn changelist_number(files: &[StoredCloudFile]) -> u64 {
    if files.is_empty() {
        return 0;
    }
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    fn add_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
        for byte in bytes {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash
    }
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut hash = FNV_OFFSET;
    for file in sorted {
        hash = add_bytes(hash, file.name.as_bytes());
        hash = add_bytes(hash, &file.sha);
        hash = add_bytes(hash, &file.timestamp.to_le_bytes());
        hash = add_bytes(hash, &file.size.to_le_bytes());
    }
    let hash = hash & 0x7fff_ffff_ffff_ffff;
    if hash == 0 {
        1
    } else {
        hash
    }
}

fn handle_http_connection(stream: TcpStream, inner: &CloudInner) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut content_length = 0usize;
    let mut chunked = false;
    let mut expect_continue = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match lower.as_str() {
                "content-length" => content_length = value.parse().unwrap_or(0),
                "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => {
                    chunked = true
                }
                "expect" if value.eq_ignore_ascii_case("100-continue") => expect_continue = true,
                _ => {}
            }
        }
    }

    let path_part = target.split('?').next().unwrap_or("");
    let blob = path_part.strip_prefix("/cloud/blob/");
    let parsed_blob = blob.and_then(|rest| {
        let mut it = rest.splitn(3, '/');
        let sid = it.next()?;
        let appid = it.next()?.parse::<u32>().ok()?;
        let encoded = it.next()?;
        let filename = percent_decode(encoded)?;
        if sid != inner.steam_id {
            return None;
        }
        Some((appid, filename))
    });

    if method == "GET" || method == "HEAD" {
        let Some((appid, filename)) = parsed_blob else {
            return write_http_response(&stream, 404, &[]);
        };
        match inner.read_blob(appid, &filename) {
            Ok(Some(bytes)) => {
                if method == "HEAD" {
                    write_http_response(&stream, 200, &[])
                } else {
                    write_http_response(&stream, 200, &bytes)
                }
            }
            Ok(None) => write_http_response(&stream, 404, &[]),
            Err(_) => write_http_response(&stream, 500, &[]),
        }
    } else if method == "PUT" || method == "POST" {
        let Some((appid, filename)) = parsed_blob else {
            return write_http_response(&stream, 404, &[]);
        };
        if expect_continue {
            let mut s = &stream;
            let _ = s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        let body = if chunked {
            read_chunked_body(&mut reader)?
        } else {
            let mut body = vec![0u8; content_length];
            reader.read_exact(&mut body)?;
            body
        };
        match inner.write_blob(appid, &filename, &body) {
            Ok(()) => write_http_response(&stream, 200, &[]),
            Err(_) => write_http_response(&stream, 500, &[]),
        }
    } else {
        write_http_response(&stream, 405, &[])
    }
}

fn read_chunked_body(reader: &mut BufReader<TcpStream>) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let size_text = line.trim().split(';').next().unwrap_or("");
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk"))?;
        if size == 0 {
            break;
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..])?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf)?;
    }
    Ok(out)
}

fn write_http_response(mut stream: &TcpStream, status: u16, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

pub fn percent_encode_path(path: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char)
            }
            _ => {
                out.push('%');
                out.push(HEX[(byte >> 4) as usize] as char);
                out.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    out
}

fn percent_decode(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_value(bytes[i + 1])?;
            let lo = hex_value(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn modified_secs(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1)
}

fn steam_account_id(steam_dir: &Path) -> String {
    let path = steam_dir.join("config").join("loginusers.vdf");
    let Ok(text) = fs::read_to_string(path) else {
        return "0".to_string();
    };
    // loginusers.vdf is a nested VDF block keyed by SteamID64. Newer Steam
    // clients no longer write `MostRecent`, so fall back to the AutoLogin
    // account with the newest timestamp, then simply the newest account.
    struct Entry {
        steamid64: u64,
        most_recent: bool,
        auto_login: bool,
        timestamp: u64,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut current: Option<Entry> = None;
    for line in text.lines() {
        let tokens = quoted_tokens(line);
        let Some(&first) = tokens.first() else {
            continue;
        };
        if first.len() >= 15 && first.bytes().all(|b| b.is_ascii_digit()) {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            if let Ok(steamid64) = first.parse::<u64>() {
                current = Some(Entry {
                    steamid64,
                    most_recent: false,
                    auto_login: false,
                    timestamp: 0,
                });
            }
            continue;
        }
        let Some(entry) = current.as_mut() else {
            continue;
        };
        let Some(&value) = tokens.get(1) else {
            continue;
        };
        match first {
            "MostRecent" => entry.most_recent = value == "1",
            "AutoLogin" => entry.auto_login = value == "1",
            "timestamp" => entry.timestamp = value.parse().unwrap_or(0),
            _ => {}
        }
    }
    if let Some(entry) = current {
        entries.push(entry);
    }
    let chosen = entries
        .iter()
        .find(|entry| entry.most_recent)
        .or_else(|| {
            entries
                .iter()
                .filter(|entry| entry.auto_login)
                .max_by_key(|entry| entry.timestamp)
        })
        .or_else(|| entries.iter().max_by_key(|entry| entry.timestamp));
    let account_id = chosen
        .map(|entry| (entry.steamid64 & 0xffff_ffff) as u32)
        .unwrap_or(0);
    if account_id != 0 {
        account_id.to_string()
    } else {
        "0".to_string()
    }
}

fn quoted_tokens(line: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let Some(end_rel) = line[i + 1..].find('"') else {
                break;
            };
            let end = i + 1 + end_rel;
            tokens.push(&line[i + 1..end]);
            i = end + 1;
        } else {
            i += 1;
        }
    }
    tokens
}

// ---------------------------------------------------------------------------
// Minimal protobuf wire helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
enum WireValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
    Fixed64(u64),
}

fn parse_fields(buf: &[u8]) -> Option<Vec<(u32, WireValue<'_>)>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < buf.len() {
        let tag = read_varint(buf, &mut pos)?;
        let field = (tag >> 3) as u32;
        let wire = (tag & 7) as u8;
        if field == 0 {
            return None;
        }
        let value = match wire {
            0 => WireValue::Varint(read_varint(buf, &mut pos)?),
            1 => {
                if pos + 8 > buf.len() {
                    return None;
                }
                let v = u64::from_le_bytes(buf[pos..pos + 8].try_into().ok()?);
                pos += 8;
                WireValue::Fixed64(v)
            }
            2 => {
                let len = read_varint(buf, &mut pos)? as usize;
                if pos.checked_add(len)? > buf.len() {
                    return None;
                }
                let bytes = &buf[pos..pos + len];
                pos += len;
                WireValue::Bytes(bytes)
            }
            5 => {
                if pos + 4 > buf.len() {
                    return None;
                }
                let v = u32::from_le_bytes(buf[pos..pos + 4].try_into().ok()?);
                pos += 4;
                WireValue::Fixed32(v)
            }
            _ => return None,
        };
        out.push((field, value));
    }
    Some(out)
}

fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let byte = buf[*pos];
        *pos += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

fn field_varint(fields: &[(u32, WireValue<'_>)], field: u32) -> Option<u64> {
    fields.iter().rev().find_map(|(f, v)| match (*f, v) {
        (n, WireValue::Varint(v)) if n == field => Some(*v),
        _ => None,
    })
}

fn field_bytes<'a>(fields: &[(u32, WireValue<'a>)], field: u32) -> Option<&'a [u8]> {
    fields.iter().rev().find_map(|(f, v)| match (*f, v) {
        (n, WireValue::Bytes(b)) if n == field => Some(*b),
        _ => None,
    })
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_tag(out: &mut Vec<u8>, field: u32, wire: u8) {
    put_varint(out, ((field as u64) << 3) | wire as u64);
}

fn put_varint_field(out: &mut Vec<u8>, field: u32, value: u64) {
    put_tag(out, field, 0);
    put_varint(out, value);
}

fn put_bytes_field(out: &mut Vec<u8>, field: u32, bytes: &[u8]) {
    put_tag(out, field, 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn put_string_field(out: &mut Vec<u8>, field: u32, value: &str) {
    put_bytes_field(out, field, value.as_bytes());
}

fn put_message_field(out: &mut Vec<u8>, field: u32, message: &[u8]) {
    put_bytes_field(out, field, message);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_request_begin_upload(appid: u32, name: &str, size: u64, sha: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        put_varint_field(&mut out, 1, appid as u64);
        put_varint_field(&mut out, 2, size);
        put_varint_field(&mut out, 3, size);
        put_bytes_field(&mut out, 4, sha);
        put_varint_field(&mut out, 5, now_secs());
        put_string_field(&mut out, 6, name);
        out
    }

    fn http_request(port: u16, method: &str, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        stream.write_all(body).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        let text = String::from_utf8_lossy(&response);
        let status = text
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let split = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i + 4)
            .unwrap_or(response.len());
        (status, response[split..].to_vec())
    }

    #[test]
    fn local_cloud_upload_changelist_download_delete_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cloudsave");
        let cloud = LocalCloud::start_in(dir.path(), root.clone()).unwrap();
        let sha = vec![0xAB; 20];
        let save_name = "Sandfall/Saved/SaveGames/76561199018782303/SavesContainer.sav";

        let req = test_request_begin_upload(1903340, save_name, 5, &sha);
        let resp = cloud
            .handle_rpc("Cloud.ClientBeginFileUpload#1", &req)
            .expect("begin upload response");
        let fields = parse_fields(&resp).unwrap();
        let block = field_bytes(&fields, 2).unwrap();
        let block_fields = parse_fields(block).unwrap();
        let host = String::from_utf8(field_bytes(&block_fields, 1).unwrap().to_vec()).unwrap();
        let path = String::from_utf8(field_bytes(&block_fields, 2).unwrap().to_vec()).unwrap();
        assert_eq!(host, cloud.url_host());
        assert!(path.contains("SavesContainer.sav"));

        let port = cloud.port;
        let (status, _) = http_request(port, "PUT", &path, b"hello");
        assert_eq!(status, 200);
        let (status, body) = http_request(port, "GET", &path, b"");
        assert_eq!(status, 200);
        assert_eq!(body, b"hello");

        let mut list_req = Vec::new();
        put_varint_field(&mut list_req, 1, 1903340);
        let list_resp = cloud
            .handle_rpc("Cloud.GetAppFileChangelist#1", &list_req)
            .unwrap();
        let fields = parse_fields(&list_resp).unwrap();
        assert!(field_varint(&fields, 1).unwrap() != 0);
        let file_bytes = field_bytes(&fields, 2).unwrap();
        let file_fields = parse_fields(file_bytes).unwrap();
        assert_eq!(field_bytes(&file_fields, 1).unwrap(), save_name.as_bytes());
        assert_eq!(field_varint(&file_fields, 4), Some(5));
        assert_eq!(field_bytes(&file_fields, 2), Some(sha.as_slice()));
        assert!(root.exists());

        let mut del_req = Vec::new();
        put_varint_field(&mut del_req, 1, 1903340);
        put_string_field(&mut del_req, 2, save_name);
        cloud
            .handle_rpc("Cloud.ClientDeleteFile#1", &del_req)
            .unwrap();
        let list_resp = cloud
            .handle_rpc("Cloud.GetAppFileChangelist#1", &list_req)
            .unwrap();
        let fields = parse_fields(&list_resp).unwrap();
        assert!(field_bytes(&fields, 2).is_none());
    }

    #[test]
    fn changelist_splits_windows_prefix_and_download_resolves_full_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cloudsave");
        let cloud = LocalCloud::start_in(dir.path(), root.clone()).unwrap();
        let sha = vec![0xCD; 20];
        let full_name =
            "%WinAppDataLocal%Sandfall/Saved/SaveGames/76561199018782303/SavesContainer.sav";
        let relative_name = "Sandfall/Saved/SaveGames/76561199018782303/SavesContainer.sav";

        let req = test_request_begin_upload(1903340, full_name, 5, &sha);
        let resp = cloud
            .handle_rpc("Cloud.ClientBeginFileUpload#1", &req)
            .unwrap();
        let fields = parse_fields(&resp).unwrap();
        let block = field_bytes(&fields, 2).unwrap();
        let block_fields = parse_fields(block).unwrap();
        let path = String::from_utf8(field_bytes(&block_fields, 2).unwrap().to_vec()).unwrap();
        let (status, _) = http_request(cloud.port, "PUT", &path, b"hello");
        assert_eq!(status, 200);

        let mut list_req = Vec::new();
        put_varint_field(&mut list_req, 1, 1903340);
        let list_resp = cloud
            .handle_rpc("Cloud.GetAppFileChangelist#1", &list_req)
            .unwrap();
        let fields = parse_fields(&list_resp).unwrap();
        assert_eq!(field_bytes(&fields, 4), Some(&b"%WinAppDataLocal%"[..]));
        let file_fields = parse_fields(field_bytes(&fields, 2).unwrap()).unwrap();
        assert_eq!(field_bytes(&file_fields, 1), Some(relative_name.as_bytes()));
        assert_eq!(field_varint(&file_fields, 7), Some(0));

        let mut download_req = Vec::new();
        put_varint_field(&mut download_req, 1, 1903340);
        put_string_field(
            &mut download_req,
            2,
            "%WinAppDataLocal%/Sandfall/Saved/SaveGames/76561199018782303/SavesContainer.sav",
        );
        let download_resp = cloud
            .handle_rpc("Cloud.ClientFileDownload#1", &download_req)
            .unwrap();
        let fields = parse_fields(&download_resp).unwrap();
        assert_eq!(field_varint(&fields, 2), Some(5));
        assert_eq!(field_bytes(&fields, 4), Some(sha.as_slice()));
        let path = String::from_utf8(field_bytes(&fields, 8).unwrap().to_vec()).unwrap();
        let (status, body) = http_request(cloud.port, "GET", &path, b"");
        assert_eq!(status, 200);
        assert_eq!(body, b"hello");
    }

    #[test]
    fn upload_batch_change_number_matches_changelist() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cloudsave");
        let cloud = LocalCloud::start_in(dir.path(), root).unwrap();
        let mut batch_req = Vec::new();
        put_varint_field(&mut batch_req, 1, 1903340);
        let batch = cloud
            .handle_rpc("Cloud.BeginAppUploadBatch#1", &batch_req)
            .unwrap();
        let batch_fields = parse_fields(&batch).unwrap();
        let first = field_varint(&batch_fields, 4).unwrap();
        assert_ne!(first, 0);

        let mut list_req = Vec::new();
        put_varint_field(&mut list_req, 1, 1903340);
        let list = cloud
            .handle_rpc("Cloud.GetAppFileChangelist#1", &list_req)
            .unwrap();
        let list_fields = parse_fields(&list).unwrap();
        assert_eq!(field_varint(&list_fields, 1), Some(first));

        let batch = cloud
            .handle_rpc("Cloud.BeginAppUploadBatch#1", &batch_req)
            .unwrap();
        let second = field_varint(&parse_fields(&batch).unwrap(), 4).unwrap();
        assert_eq!(second, first + 1);
        let list = cloud
            .handle_rpc("Cloud.GetAppFileChangelist#1", &list_req)
            .unwrap();
        assert_eq!(field_varint(&parse_fields(&list).unwrap(), 1), Some(second));
    }

    #[test]
    fn steam_account_id_handles_current_loginusers_format() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        fs::create_dir_all(&config).unwrap();
        let path = config.join("loginusers.vdf");
        fs::write(
            &path,
            r#"
"users"
{
	"76561199018782303"
	{
		"AccountName"		"ximzz"
		"AutoLogin"		"1"
		"timestamp"		"1797798268"
	}
	"76561199619289301"
	{
		"AccountName"		"second"
		"AutoLogin"		"0"
		"timestamp"		"1780024776"
	}
}
"#,
        )
        .unwrap();
        assert_eq!(steam_account_id(dir.path()), "1058516575");

        fs::write(
            &path,
            r#"
"users"
{
	"76561199018782303"
	{
		"MostRecent"		"0"
		"AutoLogin"		"1"
		"timestamp"		"1797798268"
	}
	"76561199619289301"
	{
		"MostRecent"		"1"
		"AutoLogin"		"0"
		"timestamp"		"1780024776"
	}
}
"#,
        )
        .unwrap();
        let expected = ((76561199619289301u64 & 0xffff_ffff) as u32).to_string();
        assert_eq!(steam_account_id(dir.path()), expected);
    }

    #[test]
    fn protobuf_roundtrip_and_percent_paths() {
        let mut msg = Vec::new();
        put_varint_field(&mut msg, 1, 1903340);
        put_string_field(&mut msg, 2, "a b/c.sav");
        let fields = parse_fields(&msg).unwrap();
        assert_eq!(field_varint(&fields, 1), Some(1903340));
        assert_eq!(field_bytes(&fields, 2), Some(&b"a b/c.sav"[..]));
        let encoded = percent_encode_path("a b/dir/save.sav");
        assert_eq!(
            percent_decode(&encoded).as_deref(),
            Some("a b/dir/save.sav")
        );
        assert_eq!(changelist_number(&[]), 0);
    }
}
