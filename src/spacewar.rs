//! Spacewar (480) IPC packet rewrite for the Windows Steam client.
//!
//! The native Linux core rewrites `CMsgClientGamesPlayed` through protobuf
//! C++ FFI. Windows uses the same packet hook (`BBuildAndAsyncSendFrame`) with
//! a small, allocation-bounded protobuf rewriter so Spacewar launches report
//! app id 480 and the real game name to Steam without pulling in a C++ build
//! dependency.

pub const EMSG_GAMES_PLAYED_NO_DATA_BLOB: u32 = 715;
pub const EMSG_GAMES_PLAYED: u32 = 742;
pub const EMSG_GAMES_PLAYED_WITH_DATA_BLOB: u32 = 5410;

pub fn is_games_played_emsg(emsg: u32) -> bool {
    matches!(
        emsg,
        EMSG_GAMES_PLAYED_NO_DATA_BLOB | EMSG_GAMES_PLAYED | EMSG_GAMES_PLAYED_WITH_DATA_BLOB
    )
}

const FIELD_GAMES_PLAYED: u64 = 1;
const FIELD_GAME_ID: u64 = 2;
const FIELD_GAME_EXTRA_INFO: u64 = 7;

#[derive(Debug, Clone, Copy)]
struct Field {
    number: u64,
    wire: u8,
    start: usize,
    end: usize,
    value_offset: usize,
    varint: Option<u64>,
    fixed64: Option<u64>,
}

fn read_varint(bytes: &[u8], pos: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn encode_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

fn encode_key(out: &mut Vec<u8>, field: u64, wire: u8) {
    encode_varint(out, (field << 3) | u64::from(wire));
}

fn encode_varint_field(out: &mut Vec<u8>, field: u64, value: u64) {
    encode_key(out, field, 0);
    encode_varint(out, value);
}

fn encode_fixed64_field(out: &mut Vec<u8>, field: u64, value: u64) {
    encode_key(out, field, 1);
    out.extend_from_slice(&value.to_le_bytes());
}

fn encode_bytes_field(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    encode_key(out, field, 2);
    encode_varint(out, value.len() as u64);
    out.extend_from_slice(value);
}

fn parse_fields(bytes: &[u8]) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let start = pos;
        let Some(key) = read_varint(bytes, &mut pos) else {
            break;
        };
        let number = key >> 3;
        let wire = (key & 7) as u8;
        if number == 0 {
            break;
        }
        let value_offset = pos;
        let mut varint = None;
        let mut fixed64 = None;
        match wire {
            0 => {
                let Some(value) = read_varint(bytes, &mut pos) else {
                    break;
                };
                varint = Some(value);
            }
            1 => {
                if pos + 8 > bytes.len() {
                    break;
                }
                fixed64 = Some(u64::from_le_bytes(
                    bytes[pos..pos + 8].try_into().unwrap_or_default(),
                ));
                pos += 8;
            }
            2 => {
                let Some(len) = read_varint(bytes, &mut pos) else {
                    break;
                };
                let Ok(len) = usize::try_from(len) else {
                    break;
                };
                let Some(end) = pos.checked_add(len) else {
                    break;
                };
                if end > bytes.len() {
                    break;
                }
                pos = end;
            }
            5 => {
                if pos + 4 > bytes.len() {
                    break;
                }
                pos += 4;
            }
            _ => break,
        }
        fields.push(Field {
            number,
            wire,
            start,
            end: pos,
            value_offset,
            varint,
            fixed64,
        });
    }
    fields
}

fn field_payload<'a>(bytes: &'a [u8], field: &Field) -> Option<&'a [u8]> {
    if field.wire != 2 {
        return None;
    }
    let mut pos = field.value_offset;
    let len = read_varint(bytes, &mut pos)? as usize;
    let end = pos.checked_add(len)?;
    bytes.get(pos..end)
}

fn rewrite_game_id(raw: u64, real_app_id: u32) -> Option<u64> {
    let app_id = (raw as u32) & 0x00FF_FFFF;
    if app_id != real_app_id && app_id != 480 {
        return None;
    }
    Some((raw & !0x00FF_FFFF) | 480)
}

/// Rewrite one `CMsgClientGamesPlayed.GamePlayed` message. Returns `None` when
/// the entry does not belong to the active Spacewar launch or is unchanged.
pub fn rewrite_game_played(
    inner: &[u8],
    real_app_id: u32,
    game_name: Option<&str>,
) -> Option<Vec<u8>> {
    if real_app_id == 0 {
        return None;
    }
    let fields = parse_fields(inner);
    let game_id_field = fields
        .iter()
        .find(|field| field.number == FIELD_GAME_ID && (field.wire == 1 || field.wire == 0))?;
    let raw = if game_id_field.wire == 1 {
        game_id_field.fixed64?
    } else {
        game_id_field.varint?
    };
    let new_raw = rewrite_game_id(raw, real_app_id)?;

    let wanted_name = game_name.map(str::trim).filter(|name| !name.is_empty());
    let existing_name = fields
        .iter()
        .find(|field| field.number == FIELD_GAME_EXTRA_INFO && field.wire == 2)
        .and_then(|field| field_payload(inner, field))
        .and_then(|payload| std::str::from_utf8(payload).ok());
    let name_changed = match wanted_name {
        Some(name) => existing_name != Some(name),
        None => false,
    };
    if new_raw == raw && !name_changed {
        return None;
    }

    let mut out = Vec::with_capacity(inner.len() + 32);
    for field in fields {
        if field.number == FIELD_GAME_ID && (field.wire == 1 || field.wire == 0) {
            if field.wire == 1 {
                encode_fixed64_field(&mut out, FIELD_GAME_ID, new_raw);
            } else {
                encode_varint_field(&mut out, FIELD_GAME_ID, new_raw);
            }
            continue;
        }
        if field.number == FIELD_GAME_EXTRA_INFO && field.wire == 2 && wanted_name.is_some() {
            // Replace any duplicate/old game_extra_info entries with the
            // canonical single value appended below.
            continue;
        }
        out.extend_from_slice(&inner[field.start..field.end]);
    }
    if let Some(name) = wanted_name {
        encode_bytes_field(&mut out, FIELD_GAME_EXTRA_INFO, name.as_bytes());
    }
    (out != inner).then_some(out)
}

/// Rewrite every matching `games_played` entry of a
/// `CMsgClientGamesPlayed` body. Unknown fields are preserved verbatim.
pub fn rewrite_games_played_body(
    body: &[u8],
    real_app_id: u32,
    game_name: Option<&str>,
) -> Option<Vec<u8>> {
    if real_app_id == 0 {
        return None;
    }
    let fields = parse_fields(body);
    let mut out = Vec::with_capacity(body.len() + 32);
    let mut changed = false;
    for field in fields {
        if field.number == FIELD_GAMES_PLAYED && field.wire == 2 {
            if let Some(payload) = field_payload(body, &field) {
                if let Some(rewritten) = rewrite_game_played(payload, real_app_id, game_name) {
                    encode_bytes_field(&mut out, FIELD_GAMES_PLAYED, &rewritten);
                    changed = true;
                    continue;
                }
            }
        }
        out.extend_from_slice(&body[field.start..field.end]);
    }
    if changed && out != body {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint_field(field: u64, value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        encode_varint_field(&mut out, field, value);
        out
    }

    fn fixed64_field(field: u64, value: u64) -> Vec<u8> {
        let mut out = Vec::new();
        encode_fixed64_field(&mut out, field, value);
        out
    }

    fn bytes_field(field: u64, value: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        encode_bytes_field(&mut out, field, value);
        out
    }

    fn game_entry(game_id: u64, extra_info: Option<&str>, process_id: u32) -> Vec<u8> {
        let mut inner = Vec::new();
        inner.extend_from_slice(&fixed64_field(2, game_id));
        if let Some(name) = extra_info {
            inner.extend_from_slice(&bytes_field(7, name.as_bytes()));
        }
        inner.extend_from_slice(&varint_field(9, u64::from(process_id)));
        // Unknown/untouched field 11 (game_flags).
        inner.extend_from_slice(&varint_field(11, 7));
        inner
    }

    fn games_played_body(entries: &[Vec<u8>], extra_top_level: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        for entry in entries {
            body.extend_from_slice(&bytes_field(1, entry));
        }
        body.extend_from_slice(extra_top_level);
        body
    }

    #[test]
    fn emsg_detection_covers_all_games_played_variants() {
        assert!(is_games_played_emsg(715));
        assert!(is_games_played_emsg(742));
        assert!(is_games_played_emsg(5410));
        assert!(!is_games_played_emsg(741));
        assert!(!is_games_played_emsg(151));
    }

    #[test]
    fn rewrites_matching_real_app_to_480_and_sets_game_name() {
        let raw_game_id = (0x05u64 << 24) | 4704690;
        let entry = game_entry(raw_game_id, Some("Wrong Name"), 4242);
        let body = games_played_body(&[entry], &varint_field(2, 1));

        let rewritten = rewrite_games_played_body(&body, 4704690, Some("MECCHA CHAMELEON"))
            .expect("body should be rewritten");
        let top = parse_fields(&rewritten);
        assert_eq!(top.len(), 2);
        let games: Vec<_> = top
            .iter()
            .filter(|field| field.number == 1 && field.wire == 2)
            .collect();
        assert_eq!(games.len(), 1);
        let inner = field_payload(&rewritten, games[0]).unwrap();
        let fields = parse_fields(inner);
        let game_id = fields
            .iter()
            .find(|field| field.number == 2 && field.wire == 1)
            .and_then(|field| field.fixed64)
            .unwrap();
        assert_eq!((game_id as u32) & 0x00ff_ffff, 480);
        assert_eq!(game_id >> 24, raw_game_id >> 24);
        let name_fields: Vec<_> = fields
            .iter()
            .filter(|field| field.number == 7 && field.wire == 2)
            .map(|field| std::str::from_utf8(field_payload(inner, field).unwrap()).unwrap())
            .collect();
        assert_eq!(name_fields, vec!["MECCHA CHAMELEON"]);
        // Unrelated fields are preserved.
        assert!(fields
            .iter()
            .any(|field| field.number == 9 && field.varint == Some(4242)));
        assert!(fields
            .iter()
            .any(|field| field.number == 11 && field.varint == Some(7)));
        assert!(rewritten.ends_with(&varint_field(2, 1)));
    }

    #[test]
    fn rewrites_existing_480_entry_name_without_changing_game_id() {
        let entry = game_entry(480, None, 1);
        let body = games_played_body(&[entry], &[]);
        let rewritten = rewrite_games_played_body(&body, 4704690, Some("Some Game")).unwrap();
        let top = parse_fields(&rewritten);
        let inner = field_payload(&rewritten, &top[0]).unwrap();
        let fields = parse_fields(inner);
        assert_eq!(
            fields
                .iter()
                .find(|field| field.number == 2 && field.wire == 1)
                .unwrap()
                .fixed64
                .unwrap(),
            480
        );
        assert_eq!(
            fields
                .iter()
                .find(|field| field.number == 7 && field.wire == 2)
                .and_then(|field| field_payload(inner, field))
                .unwrap(),
            b"Some Game"
        );
    }

    #[test]
    fn leaves_other_games_and_unknown_fields_untouched() {
        let entry = game_entry((0x05u64 << 24) | 999, Some("Other Game"), 10);
        let unknown_top = varint_field(99, 123456);
        let body = games_played_body(std::slice::from_ref(&entry), &unknown_top);
        assert_eq!(
            rewrite_games_played_body(&body, 4704690, Some("Name")),
            None
        );
        // Rewriting a multi-game stack only changes the matching game.
        let matching = game_entry(4704690, None, 20);
        let stack_body = games_played_body(&[entry, matching], &unknown_top);
        let rewritten = rewrite_games_played_body(&stack_body, 4704690, Some("Name")).unwrap();
        let top = parse_fields(&rewritten);
        let entries: Vec<_> = top
            .iter()
            .filter(|field| field.number == 1 && field.wire == 2)
            .map(|field| field_payload(&rewritten, field).unwrap())
            .collect();
        assert_eq!(
            entries[0],
            game_entry((0x05u64 << 24) | 999, Some("Other Game"), 10)
        );
        let second = parse_fields(entries[1]);
        assert_eq!(
            (second
                .iter()
                .find(|field| field.number == 2 && field.wire == 1)
                .unwrap()
                .fixed64
                .unwrap() as u32)
                & 0x00ff_ffff,
            480
        );
        assert!(rewritten.ends_with(&unknown_top));
    }

    #[test]
    fn unchanged_body_returns_none() {
        let entry = game_entry(480, Some("Known"), 1);
        let body = games_played_body(&[entry], &[]);
        assert_eq!(
            rewrite_games_played_body(&body, 4704690, Some("Known")),
            None
        );
        assert_eq!(rewrite_games_played_body(&body, 0, Some("Known")), None);
    }

    #[test]
    fn removes_duplicate_old_extra_info_entries() {
        let mut inner = Vec::new();
        inner.extend_from_slice(&fixed64_field(2, 4704690));
        inner.extend_from_slice(&bytes_field(7, b"Old A"));
        inner.extend_from_slice(&bytes_field(7, b"Old B"));
        let body = games_played_body(&[inner], &[]);
        let rewritten = rewrite_games_played_body(&body, 4704690, Some("New")).unwrap();
        let top = parse_fields(&rewritten);
        let inner = field_payload(&rewritten, &top[0]).unwrap();
        let names: Vec<_> = parse_fields(inner)
            .into_iter()
            .filter(|field| field.number == 7 && field.wire == 2)
            .map(|field| field_payload(inner, &field).unwrap().to_vec())
            .collect();
        assert_eq!(names, vec![b"New".to_vec()]);
    }
}
