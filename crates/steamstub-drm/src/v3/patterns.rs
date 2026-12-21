//! `.bind` byte-pattern matcher used to disambiguate v3.0 / v3.1.0 / v3.1.2.
//!
//! Patterns are stored as `(byte, mask)` tuples where mask=`true` means
//! "must match" and mask=`false` means "wildcard". Same byte sequences
//! documented across atom0s/illnyang's research.

use super::variants::Variant;

/// All v3 stubs (x86 + x64) start with the same 14-byte CALL $+5 +
/// register-save preamble. Used to gate the per-variant scans.
const V3_PREAMBLE: &[(u8, bool)] = &[
    (0xE8, true),
    (0x00, true),
    (0x00, true),
    (0x00, true),
    (0x00, true),
    (0x50, true),
    (0x53, true),
    (0x51, true),
    (0x52, true),
    (0x56, true),
    (0x57, true),
    (0x55, true),
    (0x41, true),
    (0x50, true),
];

/// v3.0 x64: `lea rdx, [rcx + disp32]; <REX>` where the trailing REX
/// byte is 0x48 (no extension), distinguishing from v3.1.0 which uses
/// 0x41 there.
const V3_0: &[(u8, bool)] = &[
    (0x48, true),
    (0x8D, true),
    (0x91, true),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x48, true),
];

/// v3.1.0 x64: as above but with REX byte 0x41 (extension into r8-r15).
const V3_1_0: &[(u8, bool)] = &[
    (0x48, true),
    (0x8D, true),
    (0x91, true),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x41, true),
];

/// v3.1.2 x64: different prologue — `mov [rsp+disp32], imm64; <REX>`
/// with two wildcards (the disp and the qword imm).
const V3_1_2: &[(u8, bool)] = &[
    (0x48, true),
    (0xC7, true),
    (0x84, true),
    (0x24, true),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x00, false),
    (0x48, true),
];

fn pattern_hit(hay: &[u8], pat: &[(u8, bool)]) -> bool {
    if pat.is_empty() || hay.len() < pat.len() {
        return false;
    }
    let last = hay.len() - pat.len();
    for i in 0..=last {
        let mut ok = true;
        for (j, &(b, must)) in pat.iter().enumerate() {
            if must && hay[i + j] != b {
                ok = false;
                break;
            }
        }
        if ok {
            return true;
        }
    }
    false
}

/// Detect the v3 variant for a `.bind` payload. Returns `None` if the
/// preamble doesn't look like a v3 stub at all.
pub fn detect(bind: &[u8]) -> Option<Variant> {
    if !pattern_hit(bind, V3_PREAMBLE) {
        return None;
    }
    if pattern_hit(bind, V3_0) {
        return Some(Variant::V3_0);
    }
    if pattern_hit(bind, V3_1_0) {
        return Some(Variant::V3_1_0);
    }
    if pattern_hit(bind, V3_1_2) {
        return Some(Variant::V3_1_2);
    }
    None
}
