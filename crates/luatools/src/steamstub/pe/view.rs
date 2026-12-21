//! Mutable handle into a PE buffer that we have already validated:
//! NT signature, optional-header magic (PE32+), section table fits.
//!
//! The view holds offsets, not pointers, so the underlying `Vec<u8>`
//! can be mutated and re-borrowed without triggering UB.

use core::mem::size_of;

use super::error::PeError;
use super::headers::{
    DosHeader, NtHeaders64, OptionalHeader64, IMAGE_DOS_SIGNATURE, IMAGE_NT_SIGNATURE, OPT64_MAGIC,
};
use super::sections::SectionHeader;

/// Validated view onto a PE64 file buffer.
pub struct View<'a> {
    buf: &'a mut [u8],
    nt_off: usize,
    sec_off: usize,
    num_sections: u16,
}

impl<'a> View<'a> {
    /// Validate the buffer as a PE64 and return a mutable view.
    pub fn open(buf: &'a mut [u8]) -> Result<Self, PeError> {
        // We re-read structurally from the buffer rather than holding
        // typed pointers; that lets the caller keep ownership of the
        // backing vec without borrow-checker pain.
        let header = read_headers_immutable(buf)?;
        Ok(Self {
            buf,
            nt_off: header.nt_off,
            sec_off: header.sec_off,
            num_sections: header.num_sections,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.buf
    }

    pub fn into_inner(self) -> &'a mut [u8] {
        self.buf
    }

    pub fn num_sections(&self) -> u16 {
        self.num_sections
    }

    /// Read the NT headers as a copy (caller mutates and writes back
    /// via [`write_nt`]).
    pub fn nt(&self) -> NtHeaders64 {
        let mut h = core::mem::MaybeUninit::<NtHeaders64>::uninit();
        // SAFETY: nt_off + sizeof(NtHeaders64) <= buf.len() per validate().
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.buf.as_ptr().add(self.nt_off),
                h.as_mut_ptr() as *mut u8,
                size_of::<NtHeaders64>(),
            );
            h.assume_init()
        }
    }

    pub fn write_nt(&mut self, nt: &NtHeaders64) {
        // SAFETY: nt_off + sizeof(NtHeaders64) <= buf.len().
        unsafe {
            core::ptr::copy_nonoverlapping(
                nt as *const NtHeaders64 as *const u8,
                self.buf.as_mut_ptr().add(self.nt_off),
                size_of::<NtHeaders64>(),
            );
        }
    }

    pub fn opt(&self) -> OptionalHeader64 {
        self.nt().opt
    }

    pub fn entry_point_rva(&self) -> u32 {
        self.opt().entry_point_rva
    }

    pub fn image_base(&self) -> u64 {
        self.opt().image_base
    }

    /// Read section header at index `i`.
    pub fn section(&self, i: u16) -> Option<SectionHeader> {
        if i >= self.num_sections {
            return None;
        }
        let off = self.sec_off + (i as usize) * size_of::<SectionHeader>();
        let mut s = core::mem::MaybeUninit::<SectionHeader>::uninit();
        unsafe {
            core::ptr::copy_nonoverlapping(
                self.buf.as_ptr().add(off),
                s.as_mut_ptr() as *mut u8,
                size_of::<SectionHeader>(),
            );
            Some(s.assume_init())
        }
    }

    fn write_section(&mut self, i: u16, s: &SectionHeader) {
        let off = self.sec_off + (i as usize) * size_of::<SectionHeader>();
        unsafe {
            core::ptr::copy_nonoverlapping(
                s as *const SectionHeader as *const u8,
                self.buf.as_mut_ptr().add(off),
                size_of::<SectionHeader>(),
            );
        }
    }

    /// Find a section by name. PE truncates names to 8 bytes; if the
    /// section name is exactly 8 chars there's no trailing NUL.
    pub fn find_section(&self, name: &[u8]) -> Option<SectionHeader> {
        if name.len() > 8 {
            return None;
        }
        for i in 0..self.num_sections {
            let s = self.section(i)?;
            if s.name_bytes() == name {
                return Some(s);
            }
        }
        None
    }

    /// Find a section *and* its index.
    pub fn find_section_idx(&self, name: &[u8]) -> Option<(u16, SectionHeader)> {
        if name.len() > 8 {
            return None;
        }
        for i in 0..self.num_sections {
            let s = self.section(i)?;
            if s.name_bytes() == name {
                return Some((i, s));
            }
        }
        None
    }

    /// Translate an RVA to a file offset by walking sections. Falls
    /// back to identity mapping for header-area RVAs.
    pub fn rva_to_file_offset(&self, rva: u32) -> Option<usize> {
        for i in 0..self.num_sections {
            let s = self.section(i)?;
            let span = s.virtual_size.max(s.raw_size);
            if rva >= s.virtual_address && rva < s.virtual_address.checked_add(span)? {
                let off =
                    (s.raw_pointer as usize).checked_add((rva - s.virtual_address) as usize)?;
                if off >= self.buf.len() {
                    return None;
                }
                return Some(off);
            }
        }
        if (rva as usize) < self.buf.len() {
            Some(rva as usize)
        } else {
            None
        }
    }

    /// Drop a section by index, shifting later headers down to overwrite
    /// it. Recomputes `SizeOfImage` from the remaining sections.
    pub fn remove_section(&mut self, idx: u16) {
        if idx >= self.num_sections {
            return;
        }

        // Shift sec[idx+1..] down by one slot.
        let mut i = idx;
        while i + 1 < self.num_sections {
            if let Some(next) = self.section(i + 1) {
                self.write_section(i, &next);
            }
            i += 1;
        }
        self.num_sections -= 1;

        // Update NT file header + size_of_image.
        let mut nt = self.nt();
        nt.file.num_sections = self.num_sections;

        let mut end: u32 = 0;
        for j in 0..self.num_sections {
            if let Some(s) = self.section(j) {
                let e = s.virtual_address.saturating_add(s.virtual_size);
                if e > end {
                    end = e;
                }
            }
        }
        let a = nt.opt.section_alignment;
        if a > 0 {
            nt.opt.size_of_image = (end + a - 1) & !(a - 1);
        }
        self.write_nt(&nt);
    }

    /// Clear the certificate data directory entry. The Authenticode
    /// signature is invalid after we rewrote `.text`; a stale entry just
    /// confuses tools.
    pub fn clear_cert_dir(&mut self) {
        let mut nt = self.nt();
        if (nt.opt.num_rva_and_sizes as usize) > super::headers::CERT_DATA_DIR {
            nt.opt.data_dirs[super::headers::CERT_DATA_DIR].rva = 0;
            nt.opt.data_dirs[super::headers::CERT_DATA_DIR].size = 0;
        }
        self.write_nt(&nt);
    }

    /// Set the entry-point RVA.
    pub fn set_entry_point_rva(&mut self, rva: u32) {
        let mut nt = self.nt();
        nt.opt.entry_point_rva = rva;
        self.write_nt(&nt);
    }

    /// Set the optional-header CheckSum field (does not recompute it;
    /// that's [`crate::steamstub::pe::compute_checksum`]'s job).
    pub fn set_checksum(&mut self, checksum: u32) {
        let mut nt = self.nt();
        nt.opt.checksum = checksum;
        self.write_nt(&nt);
    }
}

struct ParsedHeader {
    nt_off: usize,
    sec_off: usize,
    num_sections: u16,
}

fn read_headers_immutable(buf: &[u8]) -> Result<ParsedHeader, PeError> {
    if buf.len() < size_of::<DosHeader>() {
        return Err(PeError::TooSmall);
    }
    let mut dos = core::mem::MaybeUninit::<DosHeader>::uninit();
    let dos = unsafe {
        core::ptr::copy_nonoverlapping(
            buf.as_ptr(),
            dos.as_mut_ptr() as *mut u8,
            size_of::<DosHeader>(),
        );
        dos.assume_init()
    };
    if dos.magic != IMAGE_DOS_SIGNATURE {
        return Err(PeError::BadDosSignature);
    }
    let nt_off = dos.nt_header_off as usize;
    if dos.nt_header_off < 0 || nt_off.checked_add(size_of::<NtHeaders64>()).is_none() {
        return Err(PeError::BadNtOffset);
    }
    if nt_off + size_of::<NtHeaders64>() > buf.len() {
        return Err(PeError::BadNtOffset);
    }

    let mut nt = core::mem::MaybeUninit::<NtHeaders64>::uninit();
    let nt = unsafe {
        core::ptr::copy_nonoverlapping(
            buf.as_ptr().add(nt_off),
            nt.as_mut_ptr() as *mut u8,
            size_of::<NtHeaders64>(),
        );
        nt.assume_init()
    };
    if nt.signature != IMAGE_NT_SIGNATURE {
        return Err(PeError::BadNtSignature);
    }
    if nt.opt.magic != OPT64_MAGIC {
        return Err(PeError::NotPe64);
    }

    // Section table follows the (sized) optional header. We honour
    // `size_of_optional_header` rather than `sizeof(OptionalHeader64)`
    // to handle binaries with extra data dirs we don't read.
    let opt_size = nt.file.size_of_optional_header as usize;
    let sec_off = nt_off + 4 /* signature */ + 20 /* FileHeader */ + opt_size;
    let n = nt.file.num_sections as usize;
    let need = n
        .checked_mul(size_of::<SectionHeader>())
        .ok_or(PeError::BadSectionTable)?;
    if sec_off.checked_add(need).map_or(true, |e| e > buf.len()) {
        return Err(PeError::BadSectionTable);
    }

    Ok(ParsedHeader {
        nt_off,
        sec_off,
        num_sections: nt.file.num_sections,
    })
}
