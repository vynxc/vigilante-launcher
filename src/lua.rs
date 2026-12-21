use std::path::Path;

use crate::manifest::depotcache_manifest_size_at_path;
use crate::runtime::{ManifestPin, RuntimeUpdate};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LuaError {
    #[error("invalid numeric value for {name}")]
    InvalidNumber { name: &'static str },
    #[error("invalid depot key for depot {depot_id}")]
    InvalidDepotKey { depot_id: u32 },
}

pub fn parse_lua_update(script: &str, steam_dir: Option<&Path>) -> Result<RuntimeUpdate, LuaError> {
    let mut update = RuntimeUpdate::default();
    for call in extract_calls(script) {
        match call.name.as_str() {
            "addappid" if !call.args.is_empty() => {
                let depot_id = arg_u32(&call.args[0], "addappid app/depot id")?;
                update.app_unlocks.push(depot_id);
                if let Some(key) = call.args.get(2).and_then(|arg| arg.as_string()) {
                    if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
                        let bytes =
                            hex::decode(key).map_err(|_| LuaError::InvalidDepotKey { depot_id })?;
                        update.depot_keys.push((depot_id, bytes));
                    }
                }
            }
            "addtoken" if call.args.len() >= 2 => {
                let app_id = arg_u32(&call.args[0], "addtoken app id")?;
                let token = arg_u64(&call.args[1], "addtoken token")?;
                update.pics_tokens.push((app_id, token));
            }
            "setmanifestid" if call.args.len() >= 2 => {
                let depot_id = arg_u32(&call.args[0], "setManifestid depot id")?;
                let gid = arg_u64(&call.args[1], "setManifestid gid")?;
                let declared_size = match call.args.get(2) {
                    Some(arg) => Some(arg_u64(arg, "setManifestid size")?),
                    None => None,
                };
                let size = declared_size.filter(|size| *size > 0).or_else(|| {
                    steam_dir.and_then(|dir| depotcache_manifest_size_at_path(dir, depot_id, gid))
                });
                update.manifest_pins.push(ManifestPin {
                    depot_id,
                    gid,
                    size,
                });
                update.app_unlocks.push(depot_id);
            }
            _ => {}
        }
    }
    dedup_update(&mut update);
    Ok(update)
}

fn dedup_update(update: &mut RuntimeUpdate) {
    update.app_unlocks.sort_unstable();
    update.app_unlocks.dedup();
    update.depot_keys.sort_by_key(|(id, _)| *id);
    update.depot_keys.dedup_by_key(|(id, _)| *id);
    update.manifest_pins.sort_by_key(|pin| pin.depot_id);
    update.manifest_pins.dedup_by_key(|pin| pin.depot_id);
    update.pics_tokens.sort_by_key(|(id, _)| *id);
    update.pics_tokens.dedup_by_key(|(id, _)| *id);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    name: String,
    args: Vec<Arg>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Arg {
    Number(String),
    String(String),
    Other,
}

impl Arg {
    fn as_string(&self) -> Option<&str> {
        match self {
            Arg::String(value) => Some(value),
            _ => None,
        }
    }
}

fn arg_u32(arg: &Arg, name: &'static str) -> Result<u32, LuaError> {
    let value = arg_u64(arg, name)?;
    u32::try_from(value).map_err(|_| LuaError::InvalidNumber { name })
}

fn arg_u64(arg: &Arg, name: &'static str) -> Result<u64, LuaError> {
    match arg {
        Arg::Number(value) | Arg::String(value) => value
            .trim()
            .parse()
            .map_err(|_| LuaError::InvalidNumber { name }),
        Arg::Other => Err(LuaError::InvalidNumber { name }),
    }
}

fn extract_calls(script: &str) -> Vec<Call> {
    let mut calls = Vec::new();
    let bytes = script.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if !is_ident_start(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && is_ident_continue(bytes[i]) {
            i += 1;
        }
        let name = &script[start..i];
        let mut j = skip_ws(bytes, i);
        if bytes.get(j) != Some(&b'(') {
            continue;
        }
        j += 1;
        if let Some((args, end)) = parse_args(script, j) {
            calls.push(Call {
                name: name.to_ascii_lowercase(),
                args,
            });
            i = end;
        }
    }
    calls
}

fn parse_args(script: &str, mut i: usize) -> Option<(Vec<Arg>, usize)> {
    let bytes = script.as_bytes();
    let mut args = Vec::new();
    loop {
        i = skip_ws(bytes, i);
        match bytes.get(i).copied()? {
            b')' => return Some((args, i + 1)),
            b'"' | b'\'' => {
                let quote = bytes[i];
                let start = i + 1;
                i = start;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let value = script.get(start..i)?.to_string();
                args.push(Arg::String(value));
                i += 1;
            }
            b'0'..=b'9' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                args.push(Arg::Number(script.get(start..i)?.to_string()));
            }
            _ => {
                while i < bytes.len() && !matches!(bytes[i], b',' | b')') {
                    i += 1;
                }
                args.push(Arg::Other);
            }
        }
        i = skip_ws(bytes, i);
        match bytes.get(i).copied()? {
            b',' => i += 1,
            b')' => return Some((args, i + 1)),
            _ => return None,
        }
    }
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::synthetic_manifest_with_mapping_sizes;

    #[test]
    fn setmanifestid_without_size_preserves_none() {
        let update = parse_lua_update("setManifestid(100, \"12345\")", None).unwrap();

        assert_eq!(update.manifest_pins[0].size, None);
    }

    #[test]
    fn setmanifestid_numeric_size_is_used() {
        let update = parse_lua_update("setManifestid(100, \"12345\", 678)", None).unwrap();

        assert_eq!(update.manifest_pins[0].size, Some(678));
    }

    #[test]
    fn setmanifestid_string_size_is_used() {
        let update = parse_lua_update("setManifestid(100, \"12345\", \"678\")", None).unwrap();

        assert_eq!(update.manifest_pins[0].size, Some(678));
    }

    #[test]
    fn invalid_non_numeric_size_errors() {
        let err = parse_lua_update("setManifestid(100, \"12345\", \"big\")", None).unwrap_err();

        assert_eq!(
            err,
            LuaError::InvalidNumber {
                name: "setManifestid size"
            }
        );
    }

    #[test]
    fn zero_size_uses_local_depotcache_manifest_total() {
        let dir = tempfile::tempdir().unwrap();
        let depotcache = dir.path().join("depotcache");
        std::fs::create_dir_all(&depotcache).unwrap();
        std::fs::write(
            depotcache.join("100_12345.manifest"),
            synthetic_manifest_with_mapping_sizes(&[40, 2]),
        )
        .unwrap();

        let update =
            parse_lua_update("setManifestid(100, \"12345\", 0)", Some(dir.path())).unwrap();

        assert_eq!(update.manifest_pins[0].size, Some(42));
    }

    #[test]
    fn golden_lua_fixture_extracts_core_metadata() {
        let script = r#"
            addappid(480, 1, "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff")
            addtoken(480, "777")
            setManifestid(481, "9001", "123")
        "#;

        let update = parse_lua_update(script, None).unwrap();

        assert_eq!(update.app_unlocks, vec![480, 481]);
        assert_eq!(update.depot_keys[0].0, 480);
        assert_eq!(update.depot_keys[0].1.len(), 32);
        assert_eq!(update.pics_tokens, vec![(480, 777)]);
        assert_eq!(
            update.manifest_pins,
            vec![ManifestPin {
                depot_id: 481,
                gid: 9001,
                size: Some(123)
            }]
        );
    }
}
