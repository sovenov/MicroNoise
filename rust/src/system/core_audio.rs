//! The Core Audio interfaces are projected with their Vista-compatible COM ABI.

use crate::audio::Device;
use std::ffi::{c_void, OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::ptr::{self, NonNull};
use std::slice;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowsEndpoint {
    pub id: String,
    pub name: String,
}

pub fn resolve_endpoint_id(
    device: &Device,
    devices: &[Device],
    is_input: bool,
) -> io::Result<String> {
    let has_direction = |d: &Device| {
        if is_input {
            d.input_channels > 0
        } else {
            d.output_channels > 0
        }
    };
    let wasapi = |d: &Device| d.host_api.eq_ignore_ascii_case("Windows WASAPI");
    if !has_direction(device) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Wrong audio device direction",
        ));
    }
    let target = if wasapi(device) {
        device
    } else {
        let mut matching = devices.iter().filter(|candidate| {
            wasapi(candidate) && has_direction(candidate) && candidate.name == device.name
        });
        match (matching.next(), matching.next()) {
            (Some(device), None) => device,
            _ => {
                return Err(io::Error::other(
                    "Cannot uniquely match the selected device to a WASAPI endpoint",
                ))
            }
        }
    };
    target
        .endpoint_id
        .clone()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| io::Error::other("Windows did not provide a device ID"))
}

pub fn list_virtual_capture_endpoints() -> io::Result<Vec<WindowsEndpoint>> {
    let session = WindowsVolumeSession::new()?;
    let mut raw = ptr::null_mut();
    unsafe {
        check((session
            .enumerator
            .table::<EnumeratorTable>()
            .enum_audio_endpoints)(
            session.enumerator.raw(),
            1,
            1,
            &mut raw,
        ))?;
        let collection = ComPtr::new(raw)?;
        let methods = collection.table::<CollectionTable>();
        let mut count = 0;
        check((methods.get_count)(collection.raw(), &mut count))?;
        let mut endpoints: Vec<WindowsEndpoint> = Vec::new();
        for index in 0..count {
            if let Ok(Some(endpoint)) = read_virtual_device(&collection, index) {
                if !endpoints
                    .iter()
                    .any(|previous| previous.id.eq_ignore_ascii_case(&endpoint.id))
                {
                    endpoints.push(endpoint);
                }
            }
        }
        endpoints.sort_by_cached_key(|endpoint| endpoint.name.to_lowercase());
        Ok(endpoints)
    }
}

unsafe fn read_virtual_device(
    collection: &ComPtr,
    index: u32,
) -> io::Result<Option<WindowsEndpoint>> {
    let mut raw = ptr::null_mut();
    check((collection.table::<CollectionTable>().item)(
        collection.raw(),
        index,
        &mut raw,
    ))?;
    let device = ComPtr::new(raw)?;
    let name = read_friendly_name(&device)?;
    if !is_virtual_capture_name(&name) {
        return Ok(None);
    }
    Ok(Some(WindowsEndpoint {
        id: device_id(device.raw())?,
        name,
    }))
}

fn is_virtual_capture_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "vb-audio",
        "virtual audio cable",
        "voicemeeter",
        "cable output",
    ]
    .iter()
    .any(|part| name.contains(part))
}

unsafe fn read_friendly_name(device: &ComPtr) -> io::Result<String> {
    let mut raw = ptr::null_mut();
    check((device.table::<DeviceTable>().open_property_store)(
        device.raw(),
        0,
        &mut raw,
    ))?;
    let store = ComPtr::new(raw)?;
    let mut variant = PropVariant {
        value_type: 0,
        reserved: [0; 3],
        words: [0; 2],
    };
    check((store.table::<PropertyStoreTable>().get_value)(
        store.raw(),
        &FRIENDLY_NAME,
        &mut variant,
    ))?;
    let output = if variant.value_type == 31 {
        wide_string(variant.words[0] as *const u16)
    } else {
        Err(io::Error::other("No Windows device name"))
    };
    PropVariantClear(&mut variant);
    output
}

/// Reads the ID from a live IMMDevice borrowed from PortAudio. The caller must
/// keep PortAudio initialized, and the IMMDevice remains owned by PortAudio.
pub unsafe fn borrowed_endpoint_id(device: *mut c_void) -> io::Result<String> {
    let _apartment = ComApartment::new()?;
    device_id(device)
}

unsafe fn device_id(device: *mut c_void) -> io::Result<String> {
    if device.is_null() {
        return Err(io::Error::other("No Windows audio endpoint"));
    }
    let methods = &**device.cast::<*const DeviceTable>();
    let mut id = ptr::null_mut();
    check((methods.get_id)(device, &mut id))?;
    let result = wide_string(id);
    CoTaskMemFree(id.cast());
    result
}

unsafe fn wide_string(value: *const u16) -> io::Result<String> {
    if value.is_null() {
        return Err(io::Error::other("Missing Windows audio string"));
    }
    let mut length = 0;
    while *value.add(length) != 0 {
        length += 1;
    }
    Ok(OsString::from_wide(slice::from_raw_parts(value, length))
        .to_string_lossy()
        .into_owned())
}

pub(crate) struct WindowsVolumeSession {
    enumerator: ComPtr,
    _apartment: ComApartment,
}

impl WindowsVolumeSession {
    pub(crate) fn new() -> io::Result<Self> {
        let apartment = ComApartment::new()?;
        let mut raw = ptr::null_mut();
        unsafe {
            check(CoCreateInstance(
                &ENUMERATOR_CLASS,
                ptr::null_mut(),
                1,
                &ENUMERATOR_IID,
                &mut raw,
            ))?;
        }
        Ok(Self {
            enumerator: ComPtr::new(raw)?,
            _apartment: apartment,
        })
    }

    pub(crate) fn open(&self, endpoint_id: &str) -> io::Result<DeviceVolume<'_>> {
        if endpoint_id.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid endpoint ID",
            ));
        }
        let id: Vec<u16> = OsStr::new(endpoint_id)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut raw = ptr::null_mut();
        unsafe {
            check((self.enumerator.table::<EnumeratorTable>().get_device)(
                self.enumerator.raw(),
                id.as_ptr(),
                &mut raw,
            ))?;
            let device = ComPtr::new(raw)?;
            raw = ptr::null_mut();
            check((device.table::<DeviceTable>().activate)(
                device.raw(),
                &ENDPOINT_VOLUME_IID,
                1,
                ptr::null_mut(),
                &mut raw,
            ))?;
            Ok(DeviceVolume {
                volume: ComPtr::new(raw)?,
                _session: self,
            })
        }
    }
}

pub(crate) struct DeviceVolume<'a> {
    volume: ComPtr,
    _session: &'a WindowsVolumeSession,
}

impl DeviceVolume<'_> {
    pub(crate) fn read(&self) -> io::Result<f32> {
        let mut level = 0.0;
        unsafe {
            check((self.volume.table::<VolumeTable>().get_scalar)(
                self.volume.raw(),
                &mut level,
            ))?;
        }
        Ok(level)
    }

    pub(crate) fn write(&self, level: f32) -> io::Result<()> {
        unsafe {
            check((self.volume.table::<VolumeTable>().set_scalar)(
                self.volume.raw(),
                level,
                &EVENT_CONTEXT,
            ))
        }
    }
}

struct ComApartment(bool);

impl ComApartment {
    fn new() -> io::Result<Self> {
        const RPC_E_CHANGED_MODE: u32 = 0x80010106;
        let code = unsafe { CoInitializeEx(ptr::null_mut(), 0) };
        if code as u32 == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        check(code)?;
        Ok(Self(true))
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct ComPtr(NonNull<c_void>);

impl ComPtr {
    fn new(pointer: *mut c_void) -> io::Result<Self> {
        NonNull::new(pointer)
            .map(Self)
            .ok_or_else(|| io::Error::other("Windows returned a null audio interface"))
    }

    fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    unsafe fn table<T>(&self) -> &T {
        &**self.raw().cast::<*const T>()
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        unsafe {
            (self.table::<UnknownTable>().release)(self.raw());
        }
    }
}

type Hr = i32;

fn check(code: Hr) -> io::Result<()> {
    if code < 0 {
        return Err(io::Error::other(format!(
            "Windows audio error 0x{:08X}",
            code as u32
        )));
    }
    Ok(())
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const ENUMERATOR_CLASS: Guid = Guid(
    0xbcde0395,
    0xe52f,
    0x467c,
    [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e],
);
const ENUMERATOR_IID: Guid = Guid(
    0xa95664d2,
    0x9614,
    0x4f35,
    [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6],
);
const ENDPOINT_VOLUME_IID: Guid = Guid(
    0x5cdf2c82,
    0x841e,
    0x4546,
    [0x97, 0x22, 0x0c, 0xf7, 0x40, 0x78, 0x22, 0x9a],
);
const EVENT_CONTEXT: Guid = Guid(
    0xa77b58ef,
    0x2b43,
    0x443d,
    [0x9c, 0x25, 0x21, 0x16, 0x5c, 0x30, 0x80, 0x51],
);

#[repr(C)]
struct PropertyKey(Guid, u32);

const FRIENDLY_NAME: PropertyKey = PropertyKey(
    Guid(
        0xa45c254e,
        0xdf1c,
        0x4efd,
        [0x80, 0x20, 0x67, 0xd1, 0x46, 0xa8, 0x50, 0xe0],
    ),
    14,
);

#[repr(C)]
struct PropVariant {
    value_type: u16,
    reserved: [u16; 3],
    words: [usize; 2],
}

#[repr(C)]
struct UnknownTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct EnumeratorTable {
    base: UnknownTable,
    enum_audio_endpoints: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> Hr,
    get_default_audio_endpoint: usize,
    get_device: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> Hr,
}

#[repr(C)]
struct CollectionTable {
    base: UnknownTable,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hr,
    item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hr,
}

#[repr(C)]
struct DeviceTable {
    base: UnknownTable,
    activate: unsafe extern "system" fn(
        *mut c_void,
        *const Guid,
        u32,
        *mut PropVariant,
        *mut *mut c_void,
    ) -> Hr,
    open_property_store: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hr,
    get_id: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> Hr,
}

#[repr(C)]
struct PropertyStoreTable {
    base: UnknownTable,
    get_count: usize,
    get_at: usize,
    get_value: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> Hr,
}

#[repr(C)]
struct VolumeTable {
    base: UnknownTable,
    register_control_change_notify: usize,
    unregister_control_change_notify: usize,
    get_channel_count: usize,
    set_master_volume_level: usize,
    set_scalar: unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> Hr,
    get_master_volume_level: usize,
    get_scalar: unsafe extern "system" fn(*mut c_void, *mut f32) -> Hr,
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> Hr;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut c_void,
        context: u32,
        iid: *const Guid,
        value: *mut *mut c_void,
    ) -> Hr;
    fn CoTaskMemFree(value: *mut c_void);
    fn PropVariantClear(value: *mut PropVariant) -> Hr;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_capture_names_and_com_layout() {
        assert!(is_virtual_capture_name(
            "CABLE Output (VB-Audio Virtual Cable)"
        ));
        assert!(is_virtual_capture_name("Line 2 (Virtual Audio Cable)"));
        assert!(!is_virtual_capture_name("EarPods"));
        assert_eq!(std::mem::size_of::<PropVariant>(), 24);
        assert_eq!(std::mem::size_of::<PropertyKey>(), 20);
    }
}
