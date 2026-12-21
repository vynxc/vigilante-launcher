//! PE-parsing errors.

#[derive(thiserror::Error, Debug)]
pub enum PeError {
    /// Buffer is shorter than the smallest valid header.
    #[error("file too small to be a PE")]
    TooSmall,

    /// DOS header magic isn't `MZ`.
    #[error("missing MZ DOS signature")]
    BadDosSignature,

    /// `e_lfanew` points past EOF or wraps.
    #[error("nt header offset out of bounds")]
    BadNtOffset,

    /// NT signature isn't `PE\0\0`.
    #[error("missing PE NT signature")]
    BadNtSignature,

    /// Optional-header magic isn't 0x20B (PE32+/x64).
    #[error("only PE32+ (x64) is supported")]
    NotPe64,

    /// Section table extends past EOF.
    #[error("section table out of bounds")]
    BadSectionTable,
}
