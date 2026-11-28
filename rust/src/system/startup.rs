use std::env;
use std::ffi::{c_void, OsStr};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr;

pub const STARTUP_ARGUMENT: &str = "--autostart";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "MicroNoise.Rust";
const HKEY_CURRENT_USER: isize = 0x80000001_u32 as i32 as isize;
const KEY_QUERY_VALUE: u32 = 1;
const KEY_SET_VALUE: u32 = 2;
const REG_SZ: u32 = 1;
const FILE_NOT_FOUND: i32 = 2;
const MORE_DATA: i32 = 234;
const MAX_COMMAND: usize = 260;

pub fn startup_enabled() -> io::Result<bool> {
    let command = startup_command(&env::current_exe()?.into_os_string());
    let Some(key) = RegistryKey::open(RUN_KEY, KEY_QUERY_VALUE)? else {
        return Ok(false);
    };
    key.matches(&command)
}

pub fn set_startup_enabled(enabled: bool) -> io::Result<()> {
    change_registration(RUN_KEY, &env::current_exe()?.into_os_string(), enabled)
}

fn change_registration(subkey: &str, executable: &OsStr, enabled: bool) -> io::Result<()> {
    let command = startup_command(executable);
    let name = terminated(VALUE_NAME);
    if enabled {
        if command.len() - 1 > MAX_COMMAND {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The program path is too long for Windows startup",
            ));
        }
        let key = RegistryKey::create(subkey)?;
        return check(unsafe {
            RegSetValueExW(
                key.0,
                name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr().cast(),
                (command.len() * 2) as u32,
            )
        });
    }

    if let Some(key) = RegistryKey::open(subkey, KEY_QUERY_VALUE | KEY_SET_VALUE)? {
        if key.matches(&command)? {
            let result = unsafe { RegDeleteValueW(key.0, name.as_ptr()) };
            if result != FILE_NOT_FOUND {
                check(result)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn terminated(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

fn startup_command(executable: &OsStr) -> Vec<u16> {
    let mut command = Vec::new();
    command.push(b'"' as u16);
    command.extend(executable.encode_wide());
    command.extend("\" ".encode_utf16());
    command.extend(STARTUP_ARGUMENT.encode_utf16());
    command.push(0);
    command
}

struct RegistryKey(isize);

impl RegistryKey {
    fn open(subkey: &str, access: u32) -> io::Result<Option<Self>> {
        let subkey = terminated(subkey);
        let mut key = 0;
        let code =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut key) };
        if code == FILE_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        Ok(Some(Self(key)))
    }

    fn create(subkey: &str) -> io::Result<Self> {
        let subkey = terminated(subkey);
        let mut key = 0;
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                ptr::null_mut(),
                0,
                KEY_SET_VALUE,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
            )
        })?;
        Ok(Self(key))
    }

    fn matches(&self, command: &[u16]) -> io::Result<bool> {
        let name = terminated(VALUE_NAME);
        let mut current = [0_u16; MAX_COMMAND + 1];
        let mut bytes = (current.len() * 2) as u32;
        let mut value_type = 0;
        let result = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                ptr::null_mut(),
                &mut value_type,
                current.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if result == FILE_NOT_FOUND || result == MORE_DATA {
            return Ok(false);
        }
        check(result)?;
        if value_type != REG_SZ || bytes % 2 != 0 {
            return Ok(false);
        }
        let current = &current[..bytes as usize / 2];
        let current = current.strip_suffix(&[0]).unwrap_or(current);
        let command = &command[..command.len() - 1];
        if current.len() != command.len() {
            return Ok(false);
        }
        let equality = unsafe {
            CompareStringOrdinal(
                current.as_ptr(),
                current.len() as i32,
                command.as_ptr(),
                command.len() as i32,
                1,
            )
        };
        if equality == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(equality == 2)
    }
}

impl Drop for RegistryKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn check(code: i32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code))
    }
}

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        key: isize,
        subkey: *const u16,
        options: u32,
        access: u32,
        result: *mut isize,
    ) -> i32;
    fn RegCreateKeyExW(
        key: isize,
        subkey: *const u16,
        reserved: u32,
        class: *mut u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut isize,
        disposition: *mut u32,
    ) -> i32;
    fn RegQueryValueExW(
        key: isize,
        value: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        bytes: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        key: isize,
        value: *const u16,
        reserved: u32,
        value_type: u32,
        data: *const u8,
        bytes: u32,
    ) -> i32;
    fn RegDeleteValueW(key: isize, value: *const u16) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CompareStringOrdinal(
        left: *const u16,
        left_count: i32,
        right: *const u16,
        right_count: i32,
        ignore_case: i32,
    ) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[link(name = "advapi32")]
    extern "system" {
        fn RegDeleteKeyW(key: isize, subkey: *const u16) -> i32;
    }

    #[test]
    fn quotes_path_with_unicode_and_spaces() {
        let command = startup_command(OsStr::new(r"C:\Мои программы\MicroNoise.exe"));
        assert_eq!(command.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&command[..command.len() - 1]).unwrap(),
            "\"C:\\Мои программы\\MicroNoise.exe\" --autostart"
        );
    }

    #[test]
    fn preserves_other_executable_registrations_in_test_key() {
        struct TemporaryKey(String);
        impl Drop for TemporaryKey {
            fn drop(&mut self) {
                let name = terminated(&self.0);
                unsafe {
                    RegDeleteKeyW(HKEY_CURRENT_USER, name.as_ptr());
                }
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = TemporaryKey(format!(
            r"Software\MicroNoise.Rust.Test.{}.{stamp}",
            std::process::id()
        ));
        let current = OsStr::new(r"C:\Мои программы\MicroNoise.exe");
        let other = OsStr::new(r"C:\Другая копия\MicroNoise.exe");
        change_registration(&key.0, current, true).unwrap();
        let inspect = || RegistryKey::open(&key.0, KEY_QUERY_VALUE).unwrap().unwrap();
        assert!(inspect().matches(&startup_command(current)).unwrap());
        assert!(!inspect().matches(&startup_command(other)).unwrap());
        change_registration(&key.0, other, false).unwrap();
        assert!(inspect().matches(&startup_command(current)).unwrap());
        change_registration(&key.0, current, false).unwrap();
        assert!(!inspect().matches(&startup_command(current)).unwrap());
    }
}
