//! SteamStub v3 unpacker (PE64, x64 only).
//!
//! See `pe` for the minimal PE64 reader/writer and `v3` for the v3.0 /
//! v3.1.0 / v3.1.2 unpack pipeline.
//!
//! Top-level entry: [`unpack_file`] reads a SteamStub'd PE off disk,
//! detects the variant, runs the unpacker, and writes the result back
//! atomically next to the original (with a `.steamstub-backup` copy).

use std::fs;
use std::path::{Path, PathBuf};

pub mod error;
pub mod pe;
pub mod v3;

pub use error::SteamStubError;

/// Outcome of [`unpack_file`].
#[derive(Debug, Clone)]
pub struct UnpackedReport {
    /// Path of the file we unpacked (same as the input path).
    pub path: PathBuf,
    /// Detected variant.
    pub variant: v3::Variant,
    /// Size of the original `.bind` section before stripping.
    pub bind_bytes: usize,
    /// Final size of the unpacked file on disk.
    pub final_size: usize,
}

/// Read a SteamStub'd PE off disk, run the v3 unpacker, write back the
/// result atomically. A `.steamstub-backup` copy of the original is
/// taken on first unpack so a regression doesn't cost a redownload.
///
/// Returns `Err(SteamStubError::NotSteamStubbed)` if the file isn't
/// actually a v3-stubbed PE — caller can treat that as a no-op.
pub fn unpack_file(path: &Path) -> Result<UnpackedReport, SteamStubError> {
    let mut buf = fs::read(path)?;
    if buf.len() < 0x100 {
        return Err(SteamStubError::NotSteamStubbed);
    }

    let (bind_start, bind_end) = {
        let view = pe::View::open(&mut buf)?;
        let bind = view
            .find_section(b".bind")
            .ok_or(SteamStubError::NotSteamStubbed)?;
        let s = bind.raw_pointer as usize;
        let e = s
            .checked_add(bind.raw_size as usize)
            .ok_or(SteamStubError::Truncated)?;
        if e > view.as_bytes().len() {
            return Err(SteamStubError::Truncated);
        }
        (s, e)
    };
    let bind_bytes = bind_end - bind_start;
    let bind_buf = buf[bind_start..bind_end].to_vec();

    let variant = v3::detect_variant(&bind_buf).ok_or(SteamStubError::UnknownVariant)?;

    v3::unpack_with_variant(&mut buf, variant)?;

    let backup = with_extra_extension(path, ".steamstub-backup");
    if !backup.exists() {
        let _ = fs::copy(path, &backup);
    }

    write_atomic(path, &buf)?;

    Ok(UnpackedReport {
        path: path.to_path_buf(),
        variant,
        bind_bytes,
        final_size: buf.len(),
    })
}

fn with_extra_extension(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = with_extra_extension(path, ".sf-tmp");
    fs::write(&tmp, data)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Result of [`scan_directory`] — counts what was looked at and what
/// was actually unpacked. Useful for log breadcrumbs.
#[derive(Debug, Default, Clone, Copy)]
pub struct ScanReport {
    pub seen: u32,
    pub unpacked: u32,
}

/// Walk every `*.exe` (case-insensitive) under `dir` and try
/// [`unpack_file`] on each. Files that aren't PE / aren't SteamStub'd
/// are silently skipped (the cheap `.bind` pre-check inside
/// `unpack_file` short-circuits). Errors on individual files are
/// logged and don't stop the walk — one bad exe shouldn't block the
/// rest.
///
/// Designed to be cheap on already-unpacked installs: a previously
/// stripped binary has no `.bind` section, so `unpack_file` returns
/// `NotSteamStubbed` immediately after the PE-header read.
pub fn scan_directory(dir: &Path) -> ScanReport {
    let mut report = ScanReport::default();
    if !dir.is_dir() {
        return report;
    }
    walk_exe(dir, &mut report);
    report
}

fn walk_exe(dir: &Path, report: &mut ScanReport) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            walk_exe(&path, report);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        // case-insensitive .exe filter
        let is_exe = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false);
        if !is_exe {
            continue;
        }
        report.seen += 1;
        match unpack_file(&path) {
            Ok(rep) => {
                report.unpacked += 1;
                log::info!(
                    "steamstub: unpacked {} ({:?}, {} -> {} bytes)",
                    rep.path.display(),
                    rep.variant,
                    rep.bind_bytes,
                    rep.final_size
                );
            }
            Err(SteamStubError::NotSteamStubbed) | Err(SteamStubError::UnknownVariant) => {
                // Silent: most .exe files in a Steam install dir are
                // not SteamStub'd (uninstaller, redists, tools).
            }
            Err(e) => {
                log::warn!("steamstub: {} unpack failed: {e}", path.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_directory_ignores_missing_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing");

        let report = scan_directory(&missing);

        assert_eq!(report.seen, 0);
        assert_eq!(report.unpacked, 0);
    }

    #[test]
    fn scan_directory_counts_exe_case_insensitively_and_skips_non_pe_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("game.EXE"), b"not a pe").expect("write exe");
        fs::write(dir.path().join("readme.txt"), b"ignored").expect("write txt");

        let report = scan_directory(dir.path());

        assert_eq!(report.seen, 1);
        assert_eq!(report.unpacked, 0);
        assert!(!dir.path().join("game.EXE.steamstub-backup").exists());
        assert!(!dir.path().join("game.EXE.sf-tmp").exists());
    }

    #[test]
    fn unpack_file_reports_short_input_as_not_steamstubbed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe = dir.path().join("tiny.exe");
        fs::write(&exe, b"MZ").expect("write exe");

        let err = unpack_file(&exe).expect_err("short input is not unpacked");

        assert!(matches!(err, SteamStubError::NotSteamStubbed));
        assert!(!dir.path().join("tiny.exe.steamstub-backup").exists());
        assert!(!dir.path().join("tiny.exe.sf-tmp").exists());
    }
}
