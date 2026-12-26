//! Steam depot manifest metadata reader and decryption-key sanity check.
//!
//! Port of `LuaToolsGui.Services.ManifestFile`: reads protobuf fields from
//! the payload metadata sections (possibly wrapped in a zip) without loading
//! the whole depot manifest into a Steam client.

use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockDecryptMut, KeyInit, KeyIvInit};
use aes::{Aes128, Aes256};
use base64::Engine;

const PAYLOAD_MAGIC: u32 = 1_911_953_360; // 0x71F6A7E0
const METADATA_MAGIC: u32 = 524_817_086; // 0x1F4E0E2A
const EOF_MAGIC: u32 = 851_711_403; // 0x32C4F0AB

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ManifestInfo {
    pub depot_id: i64,
    pub filenames_encrypted: bool,
    pub size_on_disk: i64,
    pub gid_manifest: u64,
}

pub fn try_read(path: &Path) -> Option<ManifestInfo> {
    if !path.exists() {
        return None;
    }
    let data = fs::read(path).ok()?;
    let unwrapped = unwrap_if_zip(&data)?;
    let meta = find_section(&unwrapped, METADATA_MAGIC)?;
    parse_metadata(meta)
}

pub fn matches(path: &Path, depot_id: i64, manifest_id: &str) -> bool {
    let Some(info) = try_read(path) else {
        return false;
    };
    info.depot_id == depot_id
        && manifest_id
            .parse::<u64>()
            .map(|gid| gid == info.gid_manifest)
            .unwrap_or(false)
}

/// Returns true when the key decrypts the first filename in the manifest,
/// or when validation is not possible (matching the Windows behaviour).
pub fn key_looks_valid(path: &Path, key: &[u8]) -> bool {
    if key.len() != 32 || !path.exists() {
        return true;
    }
    let Some(info) = try_read(path) else {
        return true;
    };
    if !info.filenames_encrypted {
        return true;
    }
    let Ok(data) = fs::read(path) else {
        return true;
    };
    let Some(unwrapped) = unwrap_if_zip(&data) else {
        return true;
    };
    let Some(payload) = find_section(&unwrapped, PAYLOAD_MAGIC) else {
        return true;
    };
    let Some(first) = first_filename(payload) else {
        return true;
    };
    let Ok(cipher) = base64::engine::general_purpose::STANDARD.decode(first) else {
        return true;
    };
    if cipher.len() <= 16 || cipher.len() % 16 != 0 {
        return true;
    }
    try_decrypt_name(&cipher, key)
}

fn try_decrypt_name(cipher: &[u8], key: &[u8]) -> bool {
    let iv = match key.len() {
        16 => {
            let dec = Aes128::new_from_slice(key).expect("key length checked");
            let mut block = GenericArray::clone_from_slice(&cipher[..16]);
            dec.decrypt_block(&mut block);
            block
        }
        32 => {
            let dec = Aes256::new_from_slice(key).expect("key length checked");
            let mut block = GenericArray::clone_from_slice(&cipher[..16]);
            dec.decrypt_block(&mut block);
            block
        }
        _ => return false,
    };
    let body = &cipher[16..];
    let mut buf = body.to_vec();
    let plain_len = match key.len() {
        16 => {
            type Dec = cbc::Decryptor<Aes128>;
            let Ok(dec) = Dec::new_from_slices(key, &iv) else {
                return false;
            };
            match dec.decrypt_padded_mut::<Pkcs7>(&mut buf) {
                Ok(out) => out.len(),
                Err(_) => return false,
            }
        }
        32 => {
            type Dec = cbc::Decryptor<Aes256>;
            let Ok(dec) = Dec::new_from_slices(key, &iv) else {
                return false;
            };
            match dec.decrypt_padded_mut::<Pkcs7>(&mut buf) {
                Ok(out) => out.len(),
                Err(_) => return false,
            }
        }
        _ => return false,
    };
    buf.truncate(plain_len);
    buf.iter().all(|&b| b >= 32 || b == 0)
}

fn unwrap_if_zip(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 2 || data[0] != b'P' || data[1] != b'K' {
        return Some(data.to_vec());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    let mut entry = archive.by_index(0).ok()?;
    let mut out = Vec::new();
    entry.read_to_end(&mut out).ok()?;
    Some(out)
}

fn find_section(data: &[u8], magic: u32) -> Option<&[u8]> {
    let mut o = 0usize;
    while o + 8 <= data.len() {
        let m = u32::from_le_bytes(data[o..o + 4].try_into().ok()?);
        let len = u32::from_le_bytes(data[o + 4..o + 8].try_into().ok()?) as usize;
        o += 8;
        if m == EOF_MAGIC || o.checked_add(len)? > data.len() {
            break;
        }
        if m == magic {
            return Some(&data[o..o + len]);
        }
        o += len;
    }
    None
}

fn parse_metadata(meta: &[u8]) -> Option<ManifestInfo> {
    let mut info = ManifestInfo::default();
    let mut o = 0usize;
    while o < meta.len() {
        let (field, wire) = read_tag(meta, &mut o)?;
        if wire == 0 {
            let value = read_varint(meta, &mut o)?;
            match field {
                1 => info.depot_id = value as i64,
                2 => info.gid_manifest = value,
                4 => info.filenames_encrypted = value != 0,
                5 => info.size_on_disk = value as i64,
                _ => {}
            }
        } else if !skip_field(meta, &mut o, wire) {
            return None;
        }
    }
    Some(info)
}

fn first_filename(payload: &[u8]) -> Option<String> {
    let mut o = 0usize;
    while o < payload.len() {
        let (field, wire) = read_tag(payload, &mut o)?;
        if field == 1 && wire == 2 {
            let len = read_varint(payload, &mut o)? as usize;
            let end = o.checked_add(len)?;
            if end > payload.len() {
                return None;
            }
            let mut o2 = o;
            while o2 < end {
                let (f2, w2) = read_tag(payload, &mut o2)?;
                if f2 == 1 && w2 == 2 {
                    let l2 = read_varint(payload, &mut o2)? as usize;
                    if o2 + l2 > payload.len() {
                        return None;
                    }
                    return String::from_utf8(payload[o2..o2 + l2].to_vec()).ok();
                }
                if !skip_field(payload, &mut o2, w2) {
                    return None;
                }
            }
            o = end;
        } else if !skip_field(payload, &mut o, wire) {
            return None;
        }
    }
    None
}

fn read_tag(d: &[u8], o: &mut usize) -> Option<(u32, u32)> {
    let v = read_varint(d, o)?;
    Some(((v >> 3) as u32, (v & 7) as u32))
}

fn read_varint(d: &[u8], o: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0u32;
    while *o < d.len() {
        let b = d[*o];
        *o += 1;
        value |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
    None
}

fn skip_field(d: &[u8], o: &mut usize, wire: u32) -> bool {
    match wire {
        1 => {
            *o += 8;
            *o <= d.len()
        }
        5 => {
            *o += 4;
            *o <= d.len()
        }
        2 => match read_varint(d, o) {
            Some(len) => {
                *o += len as usize;
                *o <= d.len()
            }
            None => false,
        },
        0 => read_varint(d, o).is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }

    fn section(magic: u32, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&magic.to_le_bytes());
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn parses_manifest_metadata_section() {
        let mut meta = Vec::new();
        for (field, value) in [(1u32, 1234u64), (2, 5678), (4, 0), (5, 4096)] {
            encode_varint(((field << 3) | 0) as u64, &mut meta);
            encode_varint(value, &mut meta);
        }
        let mut data = section(0x1111_2222, b"skip");
        data.extend(section(METADATA_MAGIC, &meta));
        data.extend_from_slice(&EOF_MAGIC.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        let dir =
            std::env::temp_dir().join(format!("vigilante-manifest-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.manifest");
        std::fs::write(&path, &data).unwrap();
        let info = try_read(&path).unwrap();
        assert_eq!(info.depot_id, 1234);
        assert_eq!(info.gid_manifest, 5678);
        assert_eq!(info.size_on_disk, 4096);
        assert!(!info.filenames_encrypted);
        assert!(matches(&path, 1234, "5678"));
        assert!(!matches(&path, 1234, "9999"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
