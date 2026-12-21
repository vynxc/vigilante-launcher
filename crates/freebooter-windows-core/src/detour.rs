//! Inline-detour wrapper around `retour` for Windows x86-64.
//!
//! Retour disassembles the target prologue with iced-x86, relocates
//! RIP-relative addresses and relative branches, and allocates a trampoline
//! within +/-2 GiB of the target. This covers every hook surface used by the
//! Windows core, including the RIP-relative protobuf and packet prologues.

pub struct Detour {
    inner: retour::RawDetour,
    target: usize,
}

impl Detour {
    pub unsafe fn install(target: usize, replacement: usize) -> Result<Self, String> {
        if target == 0 || replacement == 0 {
            return Err("invalid detour target/replacement".to_string());
        }
        let inner = retour::RawDetour::new(target as *const (), replacement as *const ())
            .map_err(|e| format!("{e:?}"))?;
        inner.enable().map_err(|e| format!("{e:?}"))?;
        Ok(Self { inner, target })
    }

    pub fn trampoline_addr(&self) -> usize {
        self.inner.trampoline() as *const () as usize
    }
}

impl Drop for Detour {
    fn drop(&mut self) {
        unsafe {
            let _ = self.inner.disable();
        }
        let _ = self.target;
    }
}

unsafe impl Send for Detour {}
