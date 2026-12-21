//! PE optional-header CheckSum (matches Windows
//! `ImageHlp::CheckSumMappedFile`). Walks the file as 32-bit words,
//! end-around-carrying into 64 bits, then folds to 16 bits and adds the
//! file size. The CheckSum field itself is excluded from the sum.

use core::mem::size_of;

use super::headers::{DosHeader, NtHeaders64, NT_OPT_CHECKSUM_OFFSET};

/// Compute the optional-header CheckSum for a PE buffer. Returns 0 if
/// the buffer isn't large enough to be a PE.
pub fn compute_checksum(file: &[u8]) -> u32 {
    if file.len() < size_of::<DosHeader>() {
        return 0;
    }
    let mut dos_buf = [0u8; size_of::<DosHeader>()];
    dos_buf.copy_from_slice(&file[..size_of::<DosHeader>()]);
    let nt_header_off = i32::from_le_bytes([dos_buf[60], dos_buf[61], dos_buf[62], dos_buf[63]]);
    if nt_header_off < 0 {
        return 0;
    }
    let nt_off = nt_header_off as usize;
    if nt_off
        .checked_add(size_of::<NtHeaders64>())
        .map_or(true, |e| e > file.len())
    {
        return 0;
    }

    let cks_off = nt_off + NT_OPT_CHECKSUM_OFFSET;

    let mut sum: u64 = 0;
    let whole = file.len() & !3;
    let mut i = 0usize;
    while i < whole {
        if i == cks_off {
            i += 4;
            continue;
        }
        let w = u32::from_le_bytes([file[i], file[i + 1], file[i + 2], file[i + 3]]) as u64;
        sum += w;
        if sum > 0xFFFF_FFFF {
            sum = (sum & 0xFFFF_FFFF) + (sum >> 32);
        }
        i += 4;
    }

    let tail = file.len() - whole;
    if tail != 0 && whole != cks_off {
        let mut buf = [0u8; 4];
        buf[..tail].copy_from_slice(&file[whole..]);
        let w = u32::from_le_bytes(buf) as u64;
        sum += w;
        if sum > 0xFFFF_FFFF {
            sum = (sum & 0xFFFF_FFFF) + (sum >> 32);
        }
    }

    sum = (sum & 0xFFFF) + (sum >> 16);
    sum = (sum & 0xFFFF) + (sum >> 16);
    ((sum & 0xFFFF) + file.len() as u64) as u32
}
