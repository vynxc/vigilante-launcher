//! Packet-level `ContentServerDirectory.GetManifestRequestCode#1` patch.
//!
//! Windows Steam does not have a stable direct signature for
//! `GetManifestRequestCode`, so (matching OpenSteamTool's approach) the core
//! observes service-method packets at `BBuildAndAsyncSendFrame` / `RecvPkt`
//! and answers request-code lookups from the same public providers used by the
//! Linux core.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use parking_lot::Mutex as PLMutex;

const MAX_PACKET: usize = 70_000;
const MAX_SLOTS: usize = 8;
const EMSG_SERVICE_METHOD_RESPONSE: u32 = 147;
const EMSG_SERVICE_METHOD_CALL_FROM_CLIENT: u32 = 151;
const PROTO_FLAG: u32 = 0x8000_0000;
const MANIFEST_JOB_NAME: &str = "ContentServerDirectory.GetManifestRequestCode#1";

/// Older Steam builds put `m_pubData` at +0x08. Newer builds (seen in
/// Steam build `1797911173`) insert 8 extra bytes before the same fields, so
/// the field view sits 8 bytes into the raw packet object.
#[repr(C)]
pub struct CNetPacket {
    pub connection: u32,
    pub _pad: u32,
    pub data: *mut u8,
    pub data_len: u32,
    pub ref_count: i32,
    pub network_buffer: *mut u8,
    pub next: *mut CNetPacket,
}

const NEW_PACKET_FIELD_BIAS: usize = 8;
const MAX_INCOMING_PACKET: u32 = 64 * 1024 * 1024;

unsafe fn is_readable(address: *const u8, size: usize) -> bool {
    if address.is_null() || size == 0 {
        return false;
    }
    let begin = address as usize;
    let Some(end) = begin.checked_add(size) else {
        return false;
    };
    let mut cursor = begin;
    while cursor < end {
        use windows_sys::Win32::System::Memory::{
            VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_NOACCESS,
        };
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let written = unsafe {
            VirtualQuery(
                cursor as *const std::ffi::c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if written == 0
            || info.State != MEM_COMMIT
            || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0
            || info.RegionSize == 0
        {
            return false;
        }
        let region_end = (info.BaseAddress as usize).saturating_add(info.RegionSize);
        if region_end <= cursor {
            return false;
        }
        cursor = region_end;
    }
    true
}

/// Returns the field view for a raw `CNetPacket*`. The qword at +0x08 is the
/// readable data pointer in the old layout and a small sentinel (observed
/// `0xffffffff`) in the new layout, so readability distinguishes them safely.
unsafe fn packet_fields(raw: *mut CNetPacket) -> *mut CNetPacket {
    let second_qword = unsafe { *((raw as *const usize).add(1)) };
    if unsafe { is_readable(second_qword as *const u8, 1) } {
        raw
    } else {
        unsafe { (raw as *mut u8).add(NEW_PACKET_FIELD_BIAS) as *mut CNetPacket }
    }
}

#[derive(Default)]
struct PacketPool {
    slots: Vec<Box<[u8]>>,
    next: usize,
}

impl PacketPool {
    unsafe fn store(&mut self, data: &[u8]) -> *mut u8 {
        if data.len() > MAX_PACKET {
            return std::ptr::null_mut();
        }
        if self.slots.len() < MAX_SLOTS {
            self.slots.push(vec![0u8; MAX_PACKET].into_boxed_slice());
        }
        if self.slots.is_empty() {
            return std::ptr::null_mut();
        }
        let idx = self.next % self.slots.len();
        self.next = self.next.wrapping_add(1);
        let slot = &mut self.slots[idx];
        std::ptr::copy_nonoverlapping(data.as_ptr(), slot.as_mut_ptr(), data.len());
        slot.as_mut_ptr()
    }
}

fn pool() -> &'static PLMutex<PacketPool> {
    static POOL: OnceLock<PLMutex<PacketPool>> = OnceLock::new();
    POOL.get_or_init(|| PLMutex::new(PacketPool::default()))
}

fn send_pool() -> &'static PLMutex<PacketPool> {
    static SEND_POOL: OnceLock<PLMutex<PacketPool>> = OnceLock::new();
    SEND_POOL.get_or_init(|| PLMutex::new(PacketPool::default()))
}

static GAMES_PLAYED_REWRITE_COUNT: AtomicU32 = AtomicU32::new(0);

type PendingMap = HashMap<u64, mpsc::Receiver<Option<u64>>>;

fn pending() -> &'static Mutex<PendingMap> {
    static PENDING: OnceLock<Mutex<PendingMap>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

struct Packet<'a> {
    emsg: u32,
    header: &'a [u8],
    body: &'a [u8],
}

impl<'a> Packet<'a> {
    unsafe fn parse(data: *const u8, len: u32) -> Option<Self> {
        if data.is_null() || len < 8 {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, len as usize);
        let word = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        if word & PROTO_FLAG == 0 {
            return None;
        }
        let emsg = word & !PROTO_FLAG;
        let header_len = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
        let body_start = 8usize.checked_add(header_len)?;
        if body_start > bytes.len() {
            return None;
        }
        Some(Self {
            emsg,
            header: &bytes[8..body_start],
            body: &bytes[body_start..],
        })
    }
}

unsafe fn read_varint(bytes: &[u8], pos: &mut usize) -> Option<u64> {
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

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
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

struct Field {
    number: u64,
    wire: u8,
    start: usize,
    end: usize,
    value_offset: usize,
    varint: Option<u64>,
}

fn parse_fields(bytes: &[u8]) -> Vec<Field> {
    let mut fields = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let start = pos;
        let Some(key) = (unsafe { read_varint(bytes, &mut pos) }) else {
            break;
        };
        let number = key >> 3;
        let wire = (key & 7) as u8;
        let value_offset = pos;
        let varint = if wire == 0 {
            unsafe { read_varint(bytes, &mut pos) }
        } else {
            match wire {
                1 => {
                    if pos + 8 <= bytes.len() {
                        pos += 8;
                    } else {
                        break;
                    }
                    None
                }
                2 => {
                    let Some(len) = (unsafe { read_varint(bytes, &mut pos) }) else {
                        break;
                    };
                    let Some(end) = pos.checked_add(len as usize) else {
                        break;
                    };
                    if end > bytes.len() {
                        break;
                    }
                    pos = end;
                    None
                }
                5 => {
                    if pos + 4 <= bytes.len() {
                        pos += 4;
                    } else {
                        break;
                    }
                    None
                }
                _ => break,
            }
        };
        fields.push(Field {
            number,
            wire,
            start,
            end: pos,
            value_offset,
            varint,
        });
    }
    fields
}

fn field_varint(bytes: &[u8], field: u64) -> Option<u64> {
    parse_fields(bytes)
        .into_iter()
        .find(|f| f.number == field && f.wire == 0)
        .and_then(|f| f.varint)
}

fn field_fixed64(bytes: &[u8], field: u64) -> Option<u64> {
    let fields = parse_fields(bytes);
    let f = fields
        .into_iter()
        .find(|f| f.number == field && f.wire == 1)?;
    if f.value_offset + 8 > bytes.len() {
        return None;
    }
    Some(u64::from_le_bytes(
        bytes[f.value_offset..f.value_offset + 8].try_into().ok()?,
    ))
}

fn field_bytes(bytes: &[u8], field: u64) -> Option<&[u8]> {
    let fields = parse_fields(bytes);
    let f = fields
        .into_iter()
        .find(|f| f.number == field && f.wire == 2)?;
    let mut pos = f.value_offset;
    let len = unsafe { read_varint(bytes, &mut pos) }? as usize;
    let end = pos.checked_add(len)?;
    bytes.get(pos..end)
}

fn field_string(bytes: &[u8], field: u64) -> Option<String> {
    let raw = field_bytes(bytes, field)?;
    std::str::from_utf8(raw).ok().map(str::to_owned)
}

fn replace_varint_field(bytes: &[u8], field: u64, value: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for f in parse_fields(bytes) {
        if f.number == field && f.wire == 0 {
            continue;
        }
        out.extend_from_slice(&bytes[f.start..f.end]);
    }
    let mut key = Vec::new();
    write_varint(&mut key, field << 3);
    out.extend_from_slice(&key);
    write_varint(&mut out, value);
    out
}

fn encode_varint_field(field: u64, value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    write_varint(&mut out, field << 3);
    write_varint(&mut out, value);
    out
}

fn managed_depot(depot_id: u32) -> bool {
    crate::INDEX.get().is_some_and(|index| {
        index.is_app_unlocked(depot_id)
            || index.depot_key(depot_id).is_some()
            || index.manifest_pin(depot_id).is_some()
    })
}

fn handle_send(packet: &Packet<'_>) {
    if packet.emsg != EMSG_SERVICE_METHOD_CALL_FROM_CLIENT {
        return;
    }
    let Some(job_name) = field_string(packet.header, 12) else {
        return;
    };
    if job_name != MANIFEST_JOB_NAME {
        return;
    }
    let Some(job_id) = field_fixed64(packet.header, 10) else {
        return;
    };
    let Some(depot_id) = field_varint(packet.body, 2).map(|v| v as u32) else {
        return;
    };
    let Some(manifest_id) = field_varint(packet.body, 3) else {
        return;
    };
    if manifest_id == 0 || !managed_depot(depot_id) {
        return;
    }
    let app_id = field_varint(packet.body, 1).unwrap_or(0) as u32;
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .name("vigilante-requestcode".to_string())
        .spawn(move || {
            let code = freebooter_core::requestcode::fetch_request_code(manifest_id);
            let _ = tx.send(code);
        })
        .is_err()
    {
        return;
    }
    if let Ok(mut map) = pending().lock() {
        map.insert(job_id, rx);
    }
    crate::write_event(&serde_json::json!({
        "event": "freebooter_manifest_request_sent",
        "job_id": job_id,
        "app_id": app_id,
        "depot_id": depot_id,
        "manifest_gid": manifest_id,
    }));
}

unsafe fn handle_recv(packet: *mut CNetPacket) {
    let Some(view) = Packet::parse((*packet).data, (*packet).data_len) else {
        return;
    };
    if view.emsg != EMSG_SERVICE_METHOD_RESPONSE {
        return;
    }
    let Some(job_id) = field_fixed64(view.header, 11) else {
        return;
    };
    let rx = match pending().lock() {
        Ok(mut map) => map.remove(&job_id),
        Err(_) => None,
    };
    let Some(rx) = rx else {
        return;
    };
    let code = match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(Some(code)) if code != 0 => code,
        _ => {
            crate::write_event(&serde_json::json!({
                "event": "freebooter_manifest_request_code_error",
                "job_id": job_id,
            }));
            return;
        }
    };
    let header = replace_varint_field(view.header, 13, 1);
    let body = encode_varint_field(1, code);
    let mut bytes = Vec::with_capacity(8 + header.len() + body.len());
    let word = (EMSG_SERVICE_METHOD_RESPONSE | PROTO_FLAG).to_le_bytes();
    bytes.extend_from_slice(&word);
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&body);
    let pointer = pool().lock().store(&bytes);
    if pointer.is_null() {
        return;
    }
    (*packet).data = pointer;
    (*packet).data_len = bytes.len() as u32;
    crate::write_event(&serde_json::json!({
        "event": "freebooter_manifest_request_code",
        "job_id": job_id,
        "code": code,
        "source": "provider",
    }));
}

pub unsafe extern "system" fn hk_build_and_async_send_frame(
    p_object: *mut std::ffi::c_void,
    opcode: i32,
    data: *mut u8,
    data_len: u32,
) -> u8 {
    if let Some(original) = crate::hooks::original_fn::<
        unsafe extern "system" fn(*mut std::ffi::c_void, i32, *mut u8, u32) -> u8,
    >(&crate::hooks::BBUILD_AND_ASYNC_SEND_FRAME_TRAMP)
    {
        if let Some(packet) = Packet::parse(data, data_len) {
            handle_send(&packet);
            if freebooter_core::spacewar::is_games_played_emsg(packet.emsg) {
                if let Some((real_app_id, game_name)) = crate::hooks::active_spacewar_launch() {
                    if let Some(new_body) = freebooter_core::spacewar::rewrite_games_played_body(
                        packet.body,
                        real_app_id,
                        game_name.as_deref(),
                    ) {
                        let new_body_len = new_body.len();
                        let mut bytes = Vec::with_capacity(8 + packet.header.len() + new_body_len);
                        let word = (packet.emsg | PROTO_FLAG).to_le_bytes();
                        bytes.extend_from_slice(&word);
                        bytes.extend_from_slice(&(packet.header.len() as u32).to_le_bytes());
                        bytes.extend_from_slice(packet.header);
                        bytes.extend_from_slice(&new_body);
                        let pointer = send_pool().lock().store(&bytes);
                        if !pointer.is_null() {
                            let count = GAMES_PLAYED_REWRITE_COUNT.fetch_add(1, Ordering::Relaxed);
                            if count < 8 || count % 64 == 0 {
                                crate::write_event(&serde_json::json!({
                                    "event": "freebooter_games_played_rewrite",
                                    "emsg": packet.emsg,
                                    "real_app_id": real_app_id,
                                    "game_name": game_name,
                                    "old_body_len": packet.body.len(),
                                    "new_body_len": new_body_len,
                                    "count": count + 1,
                                }));
                            }
                            return original(p_object, opcode, pointer, bytes.len() as u32);
                        }
                    }
                }
            }
        }
        return original(p_object, opcode, data, data_len);
    }
    0
}

pub unsafe extern "system" fn hk_recv_pkt(
    this: *mut std::ffi::c_void,
    raw_packet: *mut CNetPacket,
) -> *mut std::ffi::c_void {
    let call_original = |raw: *mut CNetPacket| -> *mut std::ffi::c_void {
        match crate::hooks::original_fn::<
            unsafe extern "system" fn(
                *mut std::ffi::c_void,
                *mut CNetPacket,
            ) -> *mut std::ffi::c_void,
        >(&crate::hooks::RECV_PKT_TRAMP)
        {
            Some(original) => unsafe { original(this, raw) },
            None => std::ptr::null_mut(),
        }
    };
    if raw_packet.is_null() {
        return call_original(raw_packet);
    }
    if unsafe { is_readable(raw_packet as *const u8, std::mem::size_of::<CNetPacket>()) } {
        let fields = unsafe { packet_fields(raw_packet) };
        if unsafe { is_readable(fields as *const u8, std::mem::size_of::<CNetPacket>()) } {
            let (data, len) = unsafe { ((*fields).data, (*fields).data_len) };
            if !data.is_null()
                && (8..=MAX_INCOMING_PACKET).contains(&len)
                && unsafe { is_readable(data, len as usize) }
            {
                unsafe { handle_recv(fields) };
            }
        }
    }
    call_original(raw_packet)
}
