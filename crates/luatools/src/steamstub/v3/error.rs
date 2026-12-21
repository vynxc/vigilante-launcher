//! v3-specific errors.

use crate::steamstub::pe::PeError;

#[derive(thiserror::Error, Debug)]
pub enum V3Error {
    #[error("pe: {0}")]
    Pe(#[from] PeError),

    /// `.bind` section is missing — file isn't SteamStub'd or already
    /// unpacked.
    #[error("no .bind section")]
    NoBindSection,

    /// Couldn't recognise the v3 variant from `.bind` patterns.
    #[error("unknown v3 variant")]
    UnknownVariant,

    /// `.text` section missing while encryption flag was set.
    #[error("no .text section")]
    NoTextSection,

    /// File ends mid-section.
    #[error("file truncated")]
    Truncated,

    /// Stub header XOR-decrypted to the wrong magic — wrong offset,
    /// wrong variant, or corrupt input.
    #[error("stub header magic mismatch")]
    BadStubMagic,

    /// AES decryption failed.
    #[error("aes decrypt failed")]
    AesFailed,

    /// Decrypted payload is too small to be a valid `.text`.
    #[error("decrypted payload too small")]
    PayloadTooSmall,

    /// Entry point is too close to the start of the file for the stub
    /// header to fit in front of it.
    #[error("entry point underflow")]
    EpUnderflow,
}
