//! Top-level error type for the SteamStub unpacker.

use crate::steamstub::pe::PeError;
use crate::steamstub::v3::V3Error;

#[derive(thiserror::Error, Debug)]
pub enum SteamStubError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("pe: {0}")]
    Pe(#[from] PeError),

    #[error("v3: {0}")]
    V3(#[from] V3Error),

    /// The file isn't a SteamStub'd PE (no `.bind` section, or no MZ).
    /// Callers should treat this as a no-op.
    #[error("not a SteamStub'd PE")]
    NotSteamStubbed,

    /// `.bind` exists but doesn't match any v3 sig we know about.
    #[error("unknown SteamStub variant")]
    UnknownVariant,

    /// File was truncated mid-section.
    #[error("file truncated")]
    Truncated,
}
