//! Section header struct.
//!
//! All RVA / file-offset translation lives on [`crate::steamstub::pe::View`]
//! because it needs the section count from the NT file header.

#[repr(C, packed)]
#[derive(Copy, Clone, Debug)]
pub struct SectionHeader {
    /// Up to 8 bytes; not necessarily NUL-terminated when length == 8.
    pub name: [u8; 8],
    pub virtual_size: u32,
    pub virtual_address: u32,
    pub raw_size: u32,
    pub raw_pointer: u32,
    pub pointer_to_relocs: u32,
    pub pointer_to_linenums: u32,
    pub num_relocs: u16,
    pub num_linenums: u16,
    pub characteristics: u32,
}

const _: () = {
    assert!(core::mem::size_of::<SectionHeader>() == 40);
};

impl SectionHeader {
    /// Return the section name as a byte slice without trailing NULs.
    pub fn name_bytes(&self) -> &[u8] {
        let mut n = 0;
        while n < 8 && self.name[n] != 0 {
            n += 1;
        }
        &self.name[..n]
    }
}
