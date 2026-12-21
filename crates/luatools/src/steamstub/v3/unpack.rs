//! Main unpack pipeline.
//!
//! Identical regardless of variant; only the on-disk header layout
//! differs (handled by [`super::variants::StubFields`]).
//!
//!   1. extract + XOR-decrypt the stub header
//!   2. validate magic
//!   3. if !NoEncryption: ECB-decrypt the IV (single block), CBC-decrypt
//!      .text, strip PKCS#7, splice 16 stolen bytes back over the head
//!   4. point AddressOfEntryPoint at the original EP
//!   5. drop the .bind section
//!   6. zero the cert directory entry
//!   7. recompute optional-header CheckSum

use crate::steamstub::pe::{compute_checksum, View};

use super::decrypt::{
    aes256_cbc_decrypt, aes256_ecb_decrypt_one, pkcs7_trim_len, xor_decrypt_stub,
};
use super::error::V3Error;
use super::variants::{
    StubFields, Variant, FLAG_NO_ENCRYPTION, STUB_MAGIC, STUB_OFFSET_FROM_EP, STUB_V30_SIZE,
    STUB_V31_SIZE,
};

/// Top-level unpack: mutates `file` in place.
pub fn unpack(file: &mut Vec<u8>, variant: Variant) -> Result<(), V3Error> {
    let sf = parse_stub_header(file.as_mut_slice(), variant)?;
    let no_enc = (sf.flags & FLAG_NO_ENCRYPTION) != 0;
    log::info!(
        "steamstub: appId={} flags=0x{:x} noEncryption={}",
        sf.app_id,
        sf.flags,
        no_enc
    );

    if !no_enc {
        let mut iv = sf.aes_iv;
        decrypt_text_section(file, &sf.aes_key, &mut iv, &sf.stolen)?;
    }

    {
        let mut view = View::open(file)?;
        if sf.oep_abs != 0 {
            let oep_rva = oep_to_rva(sf.oep_abs, sf.image_base);
            view.set_entry_point_rva(oep_rva);
            log::info!("steamstub: EP -> 0x{:x}", oep_rva);
        }
        if let Some((idx, _)) = view.find_section_idx(b".bind") {
            view.remove_section(idx);
        }
        view.clear_cert_dir();
    }

    // Checksum recompute must be last; computed over the post-mutation
    // file with the checksum field treated as zero.
    let cks = compute_checksum(file);
    View::open(file)?.set_checksum(cks);
    Ok(())
}

fn oep_to_rva(oep_abs: u64, image_base: u64) -> u32 {
    // v3.1 stores oep as a full VA; v3.0 stores it as a u32 RVA. Tell
    // them apart by comparing to image_base.
    if oep_abs >= image_base {
        (oep_abs - image_base) as u32
    } else {
        oep_abs as u32
    }
}

/// Parse + XOR-decrypt the stub header, returning the unified
/// [`StubFields`] view. Takes `&mut [u8]` purely because [`View`]
/// always wants a mutable handle; nothing is actually written here.
fn parse_stub_header(file: &mut [u8], variant: Variant) -> Result<StubFields, V3Error> {
    let view = View::open(file)?;
    let ep_rva = view.entry_point_rva();
    if ep_rva < STUB_OFFSET_FROM_EP {
        return Err(V3Error::EpUnderflow);
    }
    let stub_off = view
        .rva_to_file_offset(ep_rva - STUB_OFFSET_FROM_EP)
        .ok_or(V3Error::Truncated)?;
    let buf = view.into_inner();

    let hdr_size = match variant {
        Variant::V3_0 => STUB_V30_SIZE,
        Variant::V3_1_0 | Variant::V3_1_2 => STUB_V31_SIZE,
    };
    let stub_end = stub_off.checked_add(hdr_size).ok_or(V3Error::Truncated)?;
    if stub_end > buf.len() {
        return Err(V3Error::Truncated);
    }

    let mut hdr = buf[stub_off..stub_end].to_vec();
    xor_decrypt_stub(&mut hdr);

    let sf = match variant {
        Variant::V3_0 => StubFields::from_v30(&hdr),
        Variant::V3_1_0 | Variant::V3_1_2 => StubFields::from_v31(&hdr),
    };
    if sf.signature != STUB_MAGIC {
        return Err(V3Error::BadStubMagic);
    }
    Ok(sf)
}

/// AES-decrypt `.text` and splice the 16 stolen bytes over the head.
fn decrypt_text_section(
    file: &mut [u8],
    aes_key: &[u8; 32],
    aes_iv: &mut [u8; 16],
    stolen: &[u8; 16],
) -> Result<(), V3Error> {
    let (text_start, text_size) = {
        let view = View::open(file)?;
        let text = view.find_section(b".text").ok_or(V3Error::NoTextSection)?;
        let s = text.raw_pointer as usize;
        let n = text.raw_size as usize;
        let end = s.checked_add(n).ok_or(V3Error::Truncated)?;
        if end > view.as_bytes().len() {
            return Err(V3Error::Truncated);
        }
        (s, n)
    };

    // ECB-decrypt the IV first.
    aes256_ecb_decrypt_one(aes_iv, aes_key)?;

    // Build a buffer that begins with the 16 stolen bytes followed by
    // the .text raw data, then CBC-decrypt the whole thing.
    let mut work = Vec::with_capacity(16 + text_size);
    work.extend_from_slice(stolen);
    work.extend_from_slice(&file[text_start..text_start + text_size]);

    let aligned_len = (work.len() / 16) * 16;
    if aligned_len < 16 {
        return Err(V3Error::PayloadTooSmall);
    }
    work.truncate(aligned_len);

    aes256_cbc_decrypt(&mut work, aes_key, aes_iv)?;
    let trimmed = pkcs7_trim_len(&work);
    if trimmed < 16 {
        return Err(V3Error::PayloadTooSmall);
    }

    // Splice back into the file. The header's 16-byte "stolen" block is
    // actually the first CBC ciphertext block: prepending it to the raw
    // .text ciphertext before decryption yields the original first 16
    // bytes as `work[0..16]`. Copying the raw header bytes back would
    // leave the .text prologue encrypted (and crash the executable).
    file[text_start..text_start + 16].copy_from_slice(&work[0..16]);
    let copy = (text_size - 16).min(trimmed - 16);
    file[text_start + 16..text_start + 16 + copy].copy_from_slice(&work[16..16 + copy]);
    log::info!("steamstub: restored {} bytes into .text", copy + 16);

    Ok(())
}
