//! Minimal owning inline-detour wrapper around retour used by the EOS hooks.

pub struct Detour {
    inner: retour::RawDetour,
    target: usize,
}

impl Detour {
    /// Install an inline detour from `target` to `replacement`.
    ///
    /// # Safety
    ///
    /// `target` must point to executable code whose first instructions are safe
    /// to relocate, and `replacement` must use the same ABI and signature as
    /// the function at `target`.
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
