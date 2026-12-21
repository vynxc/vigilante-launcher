//! Minimal PE64 reader / writer for the SteamStub v3 unpacker.
//!
//! We only need:
//!   * find sections by name (`.bind`, `.text`)
//!   * translate RVA -> file offset
//!   * read entry-point RVA + image base
//!   * remove a section (drop `.bind`)
//!   * recompute optional-header CheckSum
//!
//! Everything else (imports, relocs, TLS, resources, ...) is irrelevant
//! to stripping the stub.

mod checksum;
mod error;
mod headers;
mod sections;
mod view;

pub use checksum::compute_checksum;
pub use error::PeError;
pub use headers::{
    DataDirectory, DosHeader, FileHeader, NtHeaders64, OptionalHeader64, CERT_DATA_DIR,
    IMAGE_DOS_SIGNATURE, IMAGE_NT_SIGNATURE, OPT64_MAGIC,
};
pub use sections::SectionHeader;
pub use view::View;
