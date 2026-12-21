//! AES + XOR helpers for the v3 unpacker.
//!
//! Pure-Rust crypto via the `aes` / `cbc` crates — no OpenSSL.

use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyInit, KeyIvInit};
use aes::Aes256;

use super::error::V3Error;

type Aes256CbcDec = cbc::Decryptor<Aes256>;
/// XOR-stream decrypt: `dec[0] = enc[0]` (acts as IV); for `i >= 1`,
/// `dec[i] = enc[i] ^ enc[i-1]`. Operates in 32-bit lanes.
pub fn xor_decrypt_stub(buf: &mut [u8]) {
    if buf.len() < 4 {
        return;
    }
    let mut prev = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let mut i = 4;
    while i + 4 <= buf.len() {
        let enc = u32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
        let dec = enc ^ prev;
        buf[i..i + 4].copy_from_slice(&dec.to_le_bytes());
        prev = enc;
        i += 4;
    }
}

/// Inverse of [`xor_decrypt_stub`]; used by the synthetic-fixture
/// round-trip test to construct an "encrypted" header.
/// AES-256 ECB single-block decrypt (in place).
pub fn aes256_ecb_decrypt_one(block: &mut [u8; 16], key: &[u8; 32]) -> Result<(), V3Error> {
    use aes::cipher::generic_array::GenericArray;
    use aes::cipher::BlockDecrypt;

    let cipher = Aes256::new(GenericArray::from_slice(key));
    cipher.decrypt_block(GenericArray::from_mut_slice(block));
    Ok(())
}

/// AES-256 ECB single-block encrypt (in place). Used by the synthetic
/// round-trip test: the unpacker first ECB-decrypts the IV, so the
/// "packer" must ECB-encrypt it.
/// AES-256 CBC decrypt in place; padding disabled (caller strips
/// PKCS#7 itself if needed).
pub fn aes256_cbc_decrypt(buf: &mut [u8], key: &[u8; 32], iv: &[u8; 16]) -> Result<(), V3Error> {
    if buf.is_empty() || buf.len() % 16 != 0 {
        return Err(V3Error::AesFailed);
    }
    let dec = Aes256CbcDec::new_from_slices(key, iv).map_err(|_| V3Error::AesFailed)?;
    dec.decrypt_padded_mut::<NoPadding>(buf)
        .map_err(|_| V3Error::AesFailed)?;
    Ok(())
}

/// AES-256 CBC encrypt in place; padding disabled. Used by the
/// synthetic round-trip test.
/// Strip PKCS#7 padding. Returns the new length, or the original
/// length if the trailing bytes don't form a valid pad (caller
/// proceeds with the full buffer).
pub fn pkcs7_trim_len(buf: &[u8]) -> usize {
    if buf.is_empty() {
        return 0;
    }
    let pad = *buf.last().unwrap();
    if pad == 0 || pad > 16 || (pad as usize) > buf.len() {
        return buf.len();
    }
    let pad = pad as usize;
    for i in 1..=pad {
        if buf[buf.len() - i] != pad as u8 {
            return buf.len();
        }
    }
    buf.len() - pad
}
