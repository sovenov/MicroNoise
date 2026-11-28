use std::ffi::{c_char, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

pub(super) struct Library(usize);

impl Library {
    pub(super) fn load(name: &str) -> Result<Self, String> {
        let path = crate::runtime::library_path(name);
        if !path.is_absolute() {
            return Err(format!(
                "The native library path must be absolute: {}",
                path.display()
            ));
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // LOAD_WITH_ALTERED_SEARCH_PATH works on Windows 7 without the
        // supplemental DLL search-path update and loads from the private directory.
        let handle = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 8) };
        if handle.is_null() {
            Err(format!(
                "{}: {}",
                path.display(),
                io::Error::last_os_error()
            ))
        } else {
            Ok(Self(handle as usize))
        }
    }

    pub(super) fn address(&self, name: &[u8]) -> Result<*mut c_void, String> {
        let address = unsafe { GetProcAddress(self.0 as *mut c_void, name.as_ptr().cast()) };
        if address.is_null() {
            Err(format!(
                "Missing native entry point {}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            ))
        } else {
            Ok(address)
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0 as *mut c_void);
        }
    }
}

// Every declaration spells out the callback ABI and exact parameter types from
// the originating C header. Keep the Library alive for as long as its pointers.
macro_rules! symbol {
    ($library:expr, $name:literal, $ty:ty) => {{
        let address = $library.address(concat!($name, "\0").as_bytes())?;
        // SAFETY: GetProcAddress returned this named C entry point from the
        // packaged library. The caller supplies its exact ABI signature.
        unsafe { std::mem::transmute::<*mut std::ffi::c_void, $ty>(address) }
    }};
}
pub(super) use symbol;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    fn CoUninitialize();
}

pub(super) struct ComScope(bool);

impl ComScope {
    pub(super) fn enter() -> Result<Self, String> {
        let result = unsafe { CoInitializeEx(std::ptr::null_mut(), 0) };
        if result >= 0 || result == 0x80010106u32 as i32 {
            Ok(Self(result >= 0))
        } else {
            Err(format!("COM initialization failed ({:#010x})", result))
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[link(name = "avrt")]
extern "system" {
    fn AvSetMmThreadCharacteristicsW(task_name: *const u16, task_index: *mut u32) -> *mut c_void;
    fn AvRevertMmThreadCharacteristics(task: *mut c_void) -> i32;
}

pub(super) struct MultimediaThread(*mut c_void);

impl MultimediaThread {
    pub(super) fn enter() -> Self {
        const AUDIO: [u16; 6] = [65, 117, 100, 105, 111, 0];
        let mut index = 0;
        Self(unsafe { AvSetMmThreadCharacteristicsW(AUDIO.as_ptr(), &mut index) })
    }
}

impl Drop for MultimediaThread {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                AvRevertMmThreadCharacteristics(self.0);
            }
        }
    }
}
