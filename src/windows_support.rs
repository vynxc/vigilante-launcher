//! Small Windows-only helpers shared by the client core and persistence code.
//!
//! All functions are fail-open: missing registry keys simply return `None` and
//! never panic inside a Steam hook.

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_DWORD,
        REG_SZ,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn query_value(subkey: &str, value_name: &str) -> Option<(u32, Vec<u8>)> {
        let subkey = wide(subkey);
        let value_name = wide(value_name);
        let mut key: HKEY = std::ptr::null_mut();
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key);
        if status != 0 || key.is_null() {
            return None;
        }
        let mut value_type = 0u32;
        let mut size = 0u32;
        let status = RegQueryValueExW(
            key,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        );
        if status != 0 {
            RegCloseKey(key);
            return None;
        }
        let mut data = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            key,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            data.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(key);
        if status != 0 {
            return None;
        }
        data.truncate(size as usize);
        Some((value_type, data))
    }

    pub fn read_string(subkey: &str, value_name: &str) -> Option<String> {
        let (value_type, data) = unsafe { query_value(subkey, value_name) }?;
        if value_type != REG_SZ && value_type != 2 {
            return None;
        }
        let mut units = Vec::with_capacity(data.len() / 2);
        for chunk in data.chunks_exact(2) {
            units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
        }
        while units.last() == Some(&0) {
            units.pop();
        }
        let os = OsString::from_wide(&units);
        let text = os.to_string_lossy().trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub fn read_u32(subkey: &str, value_name: &str) -> Option<u32> {
        let (value_type, data) = unsafe { query_value(subkey, value_name) }?;
        if value_type != REG_DWORD || data.len() < 4 {
            return None;
        }
        Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    }

    pub fn read_binary(subkey: &str, value_name: &str) -> Option<Vec<u8>> {
        let (value_type, data) = unsafe { query_value(subkey, value_name) }?;
        (value_type == REG_BINARY).then_some(data)
    }

    unsafe fn open_or_create(subkey: &str, access: u32) -> io::Result<HKEY> {
        let subkey_w = wide(subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let status = if access == KEY_SET_VALUE && false {
            0
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, access, &mut key)
        };
        if status == 0 && !key.is_null() {
            return Ok(key);
        }
        let status = RegCreateKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr(), &mut key);
        if status == 0 && !key.is_null() {
            Ok(key)
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }

    pub fn write_string(subkey: &str, value_name: &str, value: &str) -> io::Result<()> {
        let value_name_w = wide(value_name);
        let data = wide(value);
        let bytes: Vec<u8> = data.iter().flat_map(|u| u.to_le_bytes()).collect();
        unsafe {
            let key = open_or_create(subkey, KEY_SET_VALUE)?;
            let status = RegSetValueExW(
                key,
                value_name_w.as_ptr(),
                0,
                REG_SZ,
                bytes.as_ptr(),
                bytes.len() as u32,
            );
            RegCloseKey(key);
            if status == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(status as i32))
            }
        }
    }

    pub fn write_u32(subkey: &str, value_name: &str, value: u32) -> io::Result<()> {
        let value_name_w = wide(value_name);
        let bytes = value.to_le_bytes();
        unsafe {
            let key = open_or_create(subkey, KEY_SET_VALUE)?;
            let status = RegSetValueExW(
                key,
                value_name_w.as_ptr(),
                0,
                REG_DWORD,
                bytes.as_ptr(),
                bytes.len() as u32,
            );
            RegCloseKey(key);
            if status == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(status as i32))
            }
        }
    }

    pub fn write_binary(subkey: &str, value_name: &str, data: &[u8]) -> io::Result<()> {
        let value_name_w = wide(value_name);
        unsafe {
            let key = open_or_create(subkey, KEY_SET_VALUE)?;
            let status = RegSetValueExW(
                key,
                value_name_w.as_ptr(),
                0,
                REG_BINARY,
                data.as_ptr(),
                data.len() as u32,
            );
            RegCloseKey(key);
            if status == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(status as i32))
            }
        }
    }

    pub fn delete_value(subkey: &str, value_name: &str) -> io::Result<()> {
        let subkey_w = wide(subkey);
        let value_name_w = wide(value_name);
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            let status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            );
            if status != 0 || key.is_null() {
                return Ok(());
            }
            let _ = RegDeleteValueW(key, value_name_w.as_ptr());
            RegCloseKey(key);
        }
        Ok(())
    }

    pub fn steam_path_from_registry() -> Option<PathBuf> {
        let raw = read_string("Software\\Valve\\Steam", "SteamPath")
            .or_else(|| read_string("Software\\Valve\\Steam", "InstallPath"))?;
        Some(PathBuf::from(raw.replace('/', "\\")))
    }

    pub fn active_user() -> u32 {
        read_u32("Software\\Valve\\Steam\\ActiveProcess", "ActiveUser").unwrap_or(0)
    }

    pub fn depot_key_subkey(depot_id: u32) -> String {
        format!("Software\\Valve\\Steam\\Depots\\{depot_id}")
    }

    pub fn write_depot_key(depot_id: u32, key: &[u8]) -> io::Result<()> {
        if key.len() != 32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "depot key must be 32 bytes",
            ));
        }
        write_binary(&depot_key_subkey(depot_id), "DecryptionKey", key)
    }

    pub fn read_depot_key(depot_id: u32) -> Option<Vec<u8>> {
        read_binary(&depot_key_subkey(depot_id), "DecryptionKey").filter(|key| key.len() == 32)
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
pub fn steam_path_from_registry() -> Option<std::path::PathBuf> {
    None
}

#[cfg(not(windows))]
pub fn active_user() -> u32 {
    0
}

#[cfg(not(windows))]
pub fn depot_key_subkey(_depot_id: u32) -> String {
    String::new()
}

#[cfg(not(windows))]
pub fn write_depot_key(_depot_id: u32, _key: &[u8]) -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
pub fn read_depot_key(_depot_id: u32) -> Option<Vec<u8>> {
    None
}
