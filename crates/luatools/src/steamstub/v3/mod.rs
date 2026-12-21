//! SteamStub v3 unpacker (x64 only).
//!
//! Format research goes back to atom0s, illnyang and Cyanic; this is an
//! independent implementation against the public format.
//!
//! High level: a SteamStub'd Windows x64 PE has an extra `.bind`
//! section that runs first. The original entry point sits inside `.text`
//! but Steam rewrote it to point into the stub. The stub header lives
//! `0xF0` bytes before the entry point and is encrypted with a one-pass
//! rolling XOR (each 32-bit word XOR'd with the previous ciphertext
//! word). The decrypted header carries:
//!
//!   * a magic (`0xC0DEC0DF`) to validate the XOR worked,
//!   * the original entry point,
//!   * an AES-256 key + IV that decrypts `.text`,
//!   * 16 bytes of "stolen" code from the start of `.text`,
//!   * a `flags` word — most importantly the `NoEncryption` bit.

mod decrypt;
mod error;
mod patterns;
mod unpack;
mod variants;

pub use error::V3Error;
pub use variants::Variant;

/// Match a `.bind` payload against the known v3 sigs. Returns `None`
/// if the buffer doesn't look like any variant we handle.
pub fn detect_variant(bind: &[u8]) -> Option<Variant> {
    patterns::detect(bind)
}

/// Detect + unpack in one step. Returns the unpacked file bytes.
pub fn unpack(buf: &[u8]) -> Result<Vec<u8>, V3Error> {
    let mut owned = buf.to_vec();
    // Locate `.bind`, slice it out, detect.
    let view = crate::steamstub::pe::View::open(&mut owned).map_err(V3Error::Pe)?;
    let bind = view.find_section(b".bind").ok_or(V3Error::NoBindSection)?;
    let bs = bind.raw_pointer as usize;
    let be = bs
        .checked_add(bind.raw_size as usize)
        .ok_or(V3Error::Truncated)?;
    let buf_len = view.as_bytes().len();
    if be > buf_len {
        return Err(V3Error::Truncated);
    }
    let bind_buf = owned[bs..be].to_vec();
    let variant = detect_variant(&bind_buf).ok_or(V3Error::UnknownVariant)?;
    unpack_with_variant(&mut owned, variant)?;
    Ok(owned)
}

/// Unpack `peFile` in place using the previously-detected variant.
pub fn unpack_with_variant(file: &mut Vec<u8>, variant: Variant) -> Result<(), V3Error> {
    unpack::unpack(file, variant)
}
