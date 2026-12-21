//! v3 variant enum + on-disk stub-header layouts.
//!
//! Two on-disk layouts; they differ only in address-field widths (u32
//! in v3.0, u64 in v3.1) and where the import thunks land. After
//! parsing we lift both into a unified [`StubFields`] view that the
//! rest of the pipeline operates on.
//!
//! Field offsets (counted from the start of the XOR-decrypted header)
//! are pinned in the layout test below.

/// SteamStub v3 variant.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Variant {
    /// SteamStub v3.0 x64.
    V3_0,
    /// SteamStub v3.1.0 x64.
    V3_1_0,
    /// SteamStub v3.1.2 x64.
    V3_1_2,
}

/// Magic in the `signature` field after XOR-decrypting the header.
/// Wrong value => XOR seed was wrong (= header mis-located).
pub const STUB_MAGIC: u32 = 0xC0DEC0DF;

/// `.text` was not AES-encrypted (only EP + 16 stolen bytes need
/// restoring).
pub const FLAG_NO_ENCRYPTION: u32 = 0x04;

/// The stub jumps `EP - 0xF0` into itself at startup. Identical for
/// both v3 variants because the loader code in `.bind` is unchanged
/// at that point.
pub const STUB_OFFSET_FROM_EP: u32 = 0xF0;

/// On-disk size of the v3.0 header.
pub const STUB_V30_SIZE: usize = 0xD0;

/// On-disk size of the v3.1.x header.
pub const STUB_V31_SIZE: usize = 0xF0;

// ── v3.0 field offsets ───────────────────────────────────────────────
const V30_SIGNATURE: usize = 0x04;
const V30_IMAGE_BASE: usize = 0x08;
const V30_OEP_RVA: usize = 0x1C;
const V30_APP_ID: usize = 0x30;
const V30_FLAGS: usize = 0x34;
const V30_AES_KEY: usize = 0x48;
const V30_AES_IV: usize = 0x68;
const V30_STOLEN: usize = 0x78;

// ── v3.1.x field offsets ─────────────────────────────────────────────
const V31_SIGNATURE: usize = 0x04;
const V31_IMAGE_BASE: usize = 0x08;
const V31_OEP_RVA: usize = 0x20;
const V31_APP_ID: usize = 0x38;
const V31_FLAGS: usize = 0x3C;
const V31_AES_KEY: usize = 0x58;
const V31_AES_IV: usize = 0x78;
const V31_STOLEN: usize = 0x88;

/// Unified, version-independent view of the fields the unpacker
/// actually consumes.
#[derive(Copy, Clone, Debug)]
pub struct StubFields {
    pub signature: u32,
    pub flags: u32,
    pub app_id: u32,
    pub image_base: u64,
    /// VA or RVA — call site disambiguates against `image_base`.
    pub oep_abs: u64,
    pub aes_key: [u8; 32],
    pub aes_iv: [u8; 16],
    pub stolen: [u8; 16],
}

impl StubFields {
    /// Parse a XOR-decrypted v3.0 header buffer.
    pub fn from_v30(hdr: &[u8]) -> Self {
        debug_assert!(hdr.len() >= STUB_V30_SIZE);
        Self {
            signature: read_u32(hdr, V30_SIGNATURE),
            flags: read_u32(hdr, V30_FLAGS),
            app_id: read_u32(hdr, V30_APP_ID),
            image_base: read_u64(hdr, V30_IMAGE_BASE),
            // v3.0 stores oep as u32.
            oep_abs: read_u32(hdr, V30_OEP_RVA) as u64,
            aes_key: copy_arr::<32>(hdr, V30_AES_KEY),
            aes_iv: copy_arr::<16>(hdr, V30_AES_IV),
            stolen: copy_arr::<16>(hdr, V30_STOLEN),
        }
    }

    /// Parse a XOR-decrypted v3.1.x header buffer.
    pub fn from_v31(hdr: &[u8]) -> Self {
        debug_assert!(hdr.len() >= STUB_V31_SIZE);
        Self {
            signature: read_u32(hdr, V31_SIGNATURE),
            flags: read_u32(hdr, V31_FLAGS),
            app_id: read_u32(hdr, V31_APP_ID),
            image_base: read_u64(hdr, V31_IMAGE_BASE),
            // v3.1 widened oep to u64.
            oep_abs: read_u64(hdr, V31_OEP_RVA),
            aes_key: copy_arr::<32>(hdr, V31_AES_KEY),
            aes_iv: copy_arr::<16>(hdr, V31_AES_IV),
            stolen: copy_arr::<16>(hdr, V31_STOLEN),
        }
    }
}

fn read_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

fn read_u64(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

fn copy_arr<const N: usize>(buf: &[u8], off: usize) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&buf[off..off + N]);
    out
}

// Sanity: the field offsets above land within the declared header
// sizes.
const _: () = {
    assert!(V30_STOLEN + 16 <= STUB_V30_SIZE);
    assert!(V31_STOLEN + 16 <= STUB_V31_SIZE);
};
