//! `#[repr(C, packed)]` PE64 wire-format structs.
//!
//! Layouts pinned by `static_assert`-equivalent compile-time checks at
//! the bottom of the file. We reinterpret-cast directly into the file
//! buffer (via `bytemuck`-style raw pointer reads in `view.rs`) so any
//! drift would silently corrupt unpacks.

/// `'MZ'`.
pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D;
/// `'PE\0\0'`.
pub const IMAGE_NT_SIGNATURE: u32 = 0x00004550;
/// PE32+ optional-header magic. Anything else is rejected (we don't
/// handle plain PE32 — the unpacker is x64-only).
pub const OPT64_MAGIC: u16 = 0x020B;

/// Index of the certificate (Authenticode) data directory entry.
pub const CERT_DATA_DIR: usize = 4;

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct DosHeader {
    pub magic: u16,
    pub skip: [u16; 29],
    pub nt_header_off: i32,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug, Default)]
pub struct DataDirectory {
    pub rva: u32,
    pub size: u32,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct FileHeader {
    pub machine: u16,
    pub num_sections: u16,
    pub time_date_stamp: u32,
    pub pointer_to_symbol_table: u32,
    pub num_symbols: u32,
    pub size_of_optional_header: u16,
    pub characteristics: u16,
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct OptionalHeader64 {
    pub magic: u16,
    pub major_linker: u8,
    pub minor_linker: u8,
    pub size_of_code: u32,
    pub size_of_init_data: u32,
    pub size_of_uninit_data: u32,
    pub entry_point_rva: u32,
    pub base_of_code: u32,
    pub image_base: u64,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub major_os_version: u16,
    pub minor_os_version: u16,
    pub major_image_version: u16,
    pub minor_image_version: u16,
    pub major_subsystem_version: u16,
    pub minor_subsystem_version: u16,
    pub win32_version_value: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub checksum: u32,
    pub subsystem: u16,
    pub dll_characteristics: u16,
    pub size_of_stack_reserve: u64,
    pub size_of_stack_commit: u64,
    pub size_of_heap_reserve: u64,
    pub size_of_heap_commit: u64,
    pub loader_flags: u32,
    pub num_rva_and_sizes: u32,
    pub data_dirs: [DataDirectory; 16],
}

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct NtHeaders64 {
    pub signature: u32,
    pub file: FileHeader,
    pub opt: OptionalHeader64,
}

// Layout pins. If any of these fail to compile the wire format drifted.
const _: () = {
    assert!(core::mem::size_of::<DosHeader>() == 64);
    assert!(core::mem::size_of::<FileHeader>() == 20);
    assert!(core::mem::size_of::<OptionalHeader64>() == 240);
    assert!(core::mem::size_of::<NtHeaders64>() == 264);
};

/// Byte offset of `OptionalHeader64::checksum` within `NtHeaders64`.
/// Used by [`crate::steamstub::pe::compute_checksum`] to skip the field while
/// summing.
pub const NT_OPT_CHECKSUM_OFFSET: usize = {
    // signature(4) + FileHeader(20) + offset_within_opt
    let opt_off = core::mem::size_of::<u32>() + core::mem::size_of::<FileHeader>();
    // Field offset of `checksum` inside OptionalHeader64. We compute
    // explicitly rather than use `offset_of!` to keep `1.74` MSRV.
    let opt_checksum_off = 64; // see OptionalHeader64 layout above
    opt_off + opt_checksum_off
};

// Sanity check on NT_OPT_CHECKSUM_OFFSET. If the OptionalHeader64
// layout changes, update the constant above.
// Both sides are deliberately constant — this is a layout assertion
// pinning a magic number against the field-size sum.
#[allow(clippy::eq_op, clippy::assertions_on_constants)]
const _: () = {
    // magic(2)+majL(1)+minL(1)+sizeCode(4)+sizeInit(4)+sizeUninit(4)
    // +epRva(4)+baseOfCode(4)+imageBase(8)+sectAlign(4)+fileAlign(4)
    // +majOs(2)+minOs(2)+majImg(2)+minImg(2)+majSub(2)+minSub(2)
    // +win32(4)+sizeOfImage(4)+sizeOfHeaders(4) = 64
    assert!(64 == 2 + 1 + 1 + 4 + 4 + 4 + 4 + 4 + 8 + 4 + 4 + 2 + 2 + 2 + 2 + 2 + 2 + 4 + 4 + 4);
};
