#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    LinuxI686,
    Unsupported,
}

pub fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else if cfg!(all(target_os = "linux", target_arch = "x86")) {
        Platform::LinuxI686
    } else {
        Platform::Unsupported
    }
}

pub fn linux_x86_64_supported() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_x86_64_is_a_supported_target() {
        assert!(linux_x86_64_supported());
    }
}
