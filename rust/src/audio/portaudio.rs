use super::native::{symbol, ComScope, Library};
use super::SAMPLE_RATE;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};

const WASAPI: i32 = 13;
const DIRECT_SOUND: i32 = 1;
const MME: i32 = 2;
const WDM_KS: i32 = 11;
const INCOMPATIBLE_HOST_INFO: i32 = -9984;
const INPUT_OVERFLOW: i32 = -9981;
const OUTPUT_UNDERFLOW: i32 = -9980;
static PA: OnceLock<Result<PortAudio, String>> = OnceLock::new();
static STREAM_CHANGES: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug)]
pub struct Device {
    pub index: i32,
    pub name: String,
    pub host_api: String,
    pub endpoint_id: Option<String>,
    pub input_channels: i32,
    pub output_channels: i32,
    pub sample_rate: f64,
    host_type: i32,
    input_latency: f64,
    output_latency: f64,
}

#[repr(C)]
struct DeviceInfo {
    version: i32,
    name: *const c_char,
    host_api: i32,
    input_channels: i32,
    output_channels: i32,
    low_input_latency: f64,
    low_output_latency: f64,
    high_input_latency: f64,
    high_output_latency: f64,
    sample_rate: f64,
}

#[repr(C)]
struct HostApiInfo {
    version: i32,
    host_type: i32,
    name: *const c_char,
    count: i32,
    default_input: i32,
    default_output: i32,
}

#[repr(C)]
struct Parameters {
    device: i32,
    channels: i32,
    format: u32,
    latency: f64,
    host_specific: *const c_void,
}

// PortAudio 19.7 expects 56 bytes on Windows x64. Newer builds include
// passthrough fields and expect 72. C unsigned long remains 32-bit on Windows.
#[repr(C)]
struct WasapiInfo {
    size: u32,
    host_type: i32,
    version: u32,
    flags: u32,
    channel_mask: u32,
    host_processor_out: *const c_void,
    host_processor_in: *const c_void,
    priority: i32,
    category: i32,
    option: i32,
    passthrough_format: i32,
    encoded_rate: u32,
    encoded_channels: u32,
    encoded_bytes_per_second: u32,
}

pub(super) type Callback =
    unsafe extern "C" fn(*const c_void, *mut c_void, u32, *const c_void, u32, *mut c_void) -> i32;
type OpenStream = unsafe extern "C" fn(
    *mut *mut c_void,
    *const Parameters,
    *const Parameters,
    f64,
    u32,
    u32,
    Option<Callback>,
    *mut c_void,
) -> i32;
type StreamCommand = unsafe extern "C" fn(*mut c_void) -> i32;

struct PortAudio {
    _library: Library,
    device_count: unsafe extern "C" fn() -> i32,
    device_info: unsafe extern "C" fn(i32) -> *const DeviceInfo,
    host_api_count: unsafe extern "C" fn() -> i32,
    host_api_info: unsafe extern "C" fn(i32) -> *const HostApiInfo,
    default_input: unsafe extern "C" fn() -> i32,
    default_output: unsafe extern "C" fn() -> i32,
    imm_device: unsafe extern "C" fn(i32, *mut *mut c_void) -> i32,
    is_loopback: Option<unsafe extern "C" fn(i32) -> i32>,
    error_text: unsafe extern "C" fn(i32) -> *const c_char,
    stream_open: OpenStream,
    stream_start: StreamCommand,
    stream_stop: StreamCommand,
    stream_close: StreamCommand,
    stream_read: unsafe extern "C" fn(*mut c_void, *mut f32, u32) -> i32,
    stream_write: unsafe extern "C" fn(*mut c_void, *const f32, u32) -> i32,
}

impl PortAudio {
    fn load() -> Result<Self, String> {
        let lib = Library::load("libportaudio64bit.dll")?;
        let init = symbol!(lib, "Pa_Initialize", unsafe extern "C" fn() -> i32);
        let is_loopback = lib
            .address(b"PaWasapi_IsLoopback\0")
            .ok()
            .map(|address| unsafe {
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn(i32) -> i32>(address)
            });
        let result = Self {
            device_count: symbol!(lib, "Pa_GetDeviceCount", unsafe extern "C" fn() -> i32),
            device_info: symbol!(
                lib,
                "Pa_GetDeviceInfo",
                unsafe extern "C" fn(i32) -> *const DeviceInfo
            ),
            host_api_count: symbol!(lib, "Pa_GetHostApiCount", unsafe extern "C" fn() -> i32),
            host_api_info: symbol!(
                lib,
                "Pa_GetHostApiInfo",
                unsafe extern "C" fn(i32) -> *const HostApiInfo
            ),
            default_input: symbol!(
                lib,
                "Pa_GetDefaultInputDevice",
                unsafe extern "C" fn() -> i32
            ),
            default_output: symbol!(
                lib,
                "Pa_GetDefaultOutputDevice",
                unsafe extern "C" fn() -> i32
            ),
            imm_device: symbol!(
                lib,
                "PaWasapi_GetIMMDevice",
                unsafe extern "C" fn(i32, *mut *mut c_void) -> i32
            ),
            is_loopback,
            error_text: symbol!(
                lib,
                "Pa_GetErrorText",
                unsafe extern "C" fn(i32) -> *const c_char
            ),
            stream_open: symbol!(lib, "Pa_OpenStream", OpenStream),
            stream_start: symbol!(lib, "Pa_StartStream", StreamCommand),
            stream_stop: symbol!(lib, "Pa_StopStream", StreamCommand),
            stream_close: symbol!(lib, "Pa_CloseStream", StreamCommand),
            stream_read: symbol!(
                lib,
                "Pa_ReadStream",
                unsafe extern "C" fn(*mut c_void, *mut f32, u32) -> i32
            ),
            stream_write: symbol!(
                lib,
                "Pa_WriteStream",
                unsafe extern "C" fn(*mut c_void, *const f32, u32) -> i32
            ),
            _library: lib,
        };
        result.check(unsafe { init() }, "Initialize PortAudio")?;
        Ok(result)
    }

    fn check(&self, code: i32, operation: &str) -> Result<i32, String> {
        if code >= 0 {
            return Ok(code);
        }
        let detail = decode(unsafe { (self.error_text)(code) });
        Err(format!("{operation}: {detail} ({code})"))
    }
}

fn pa() -> Result<&'static PortAudio, String> {
    // A single topology snapshot keeps device indices stable for the engine,
    // tray and volume worker. The process owns PortAudio until it exits.
    PA.get_or_init(PortAudio::load)
        .as_ref()
        .map_err(Clone::clone)
}

fn decode(text: *const c_char) -> String {
    if text.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned()
    }
}

pub fn list_devices() -> Result<Vec<Device>, String> {
    let _com = ComScope::enter()?;
    let pa = pa()?;
    let _lock = STREAM_CHANGES.lock().unwrap_or_else(|err| err.into_inner());
    let count = pa.check(unsafe { (pa.device_count)() }, "List audio devices")?;
    let mut devices = Vec::with_capacity(count as usize);
    for index in 0..count {
        let Some(device) = (unsafe { (pa.device_info)(index).as_ref() }) else {
            continue;
        };
        let Some(host) = (unsafe { (pa.host_api_info)(device.host_api).as_ref() }) else {
            continue;
        };
        let endpoint_id = if host.host_type == WASAPI {
            if pa
                .is_loopback
                .map_or(false, |read| unsafe { read(index) == 1 })
            {
                continue;
            }
            let mut endpoint = null_mut();
            if unsafe { (pa.imm_device)(index, &mut endpoint) } == 0 && !endpoint.is_null() {
                unsafe { crate::system::borrowed_endpoint_id(endpoint) }.ok()
            } else {
                None
            }
        } else {
            None
        };
        devices.push(Device {
            index,
            name: decode(device.name),
            host_api: decode(host.name),
            endpoint_id,
            input_channels: device.input_channels,
            output_channels: device.output_channels,
            sample_rate: device.sample_rate,
            host_type: host.host_type,
            input_latency: device.high_input_latency,
            output_latency: device.high_output_latency,
        });
    }
    Ok(devices)
}

pub fn default_device(input: bool) -> Result<i32, String> {
    let _com = ComScope::enter()?;
    let pa = pa()?;
    let count = pa.check(unsafe { (pa.host_api_count)() }, "List audio APIs")?;
    for preferred in [WASAPI, MME, DIRECT_SOUND, WDM_KS] {
        for index in 0..count {
            if let Some(api) = unsafe { (pa.host_api_info)(index).as_ref() } {
                if api.host_type != preferred {
                    continue;
                }
                let device = if input {
                    api.default_input
                } else {
                    api.default_output
                };
                if device >= 0 {
                    return Ok(device);
                }
            }
        }
    }
    Ok(unsafe {
        if input {
            (pa.default_input)()
        } else {
            (pa.default_output)()
        }
    })
}

#[derive(Debug)]
pub(super) struct Attempt<'a> {
    pub(super) device: &'a Device,
    pub(super) rate: u32,
    auto_convert: bool,
}

impl Attempt<'_> {
    pub(super) fn description(&self) -> String {
        format!(
            "{} [{}] {} Hz{}",
            self.device.name,
            self.device.host_api,
            self.rate,
            if self.auto_convert {
                " (auto-convert)"
            } else {
                ""
            }
        )
    }
}

pub(super) fn attempts(
    devices: &[Device],
    index: i32,
    input: bool,
) -> Result<Vec<Attempt<'_>>, String> {
    let supports = |device: &Device| {
        if input {
            device.input_channels > 0
        } else {
            device.output_channels > 0
        }
    };
    let selected = devices
        .iter()
        .find(|device| device.index == index && supports(device))
        .ok_or_else(|| {
            if input {
                "Select a microphone."
            } else {
                "Select an output device."
            }
            .to_owned()
        })?;
    let mut result = Vec::new();
    let default_rate = rate(selected.sample_rate);
    if selected.host_type == WASAPI {
        result.push(Attempt {
            device: selected,
            rate: SAMPLE_RATE,
            auto_convert: true,
        });
        if default_rate != 0 && default_rate != SAMPLE_RATE {
            result.push(Attempt {
                device: selected,
                rate: default_rate,
                auto_convert: true,
            });
        }
    }
    for candidate in [SAMPLE_RATE, default_rate, 44100, 32000, 16000] {
        if candidate != 0
            && !result
                .iter()
                .any(|attempt| !attempt.auto_convert && attempt.rate == candidate)
        {
            result.push(Attempt {
                device: selected,
                rate: candidate,
                auto_convert: false,
            });
        }
    }
    for host in [DIRECT_SOUND, MME, WASAPI, WDM_KS] {
        if host == selected.host_type {
            continue;
        }
        let matches = |exact: bool| {
            devices
                .iter()
                .filter(|device| {
                    device.host_type == host
                        && supports(device)
                        && if exact {
                            normalized(&device.name) == normalized(&selected.name)
                        } else {
                            prefix_match(&device.name, &selected.name)
                        }
                })
                .collect::<Vec<_>>()
        };
        let exact = matches(true);
        let candidates = if exact.is_empty() {
            matches(false)
        } else {
            exact
        };
        let [alternative] = candidates.as_slice() else {
            continue;
        };
        let alternate_rate = rate(alternative.sample_rate);
        if host == WASAPI {
            result.push(Attempt {
                device: alternative,
                rate: SAMPLE_RATE,
                auto_convert: true,
            });
        }
        result.push(Attempt {
            device: alternative,
            rate: SAMPLE_RATE,
            auto_convert: false,
        });
        if alternate_rate != 0 && alternate_rate != SAMPLE_RATE {
            result.push(Attempt {
                device: alternative,
                rate: alternate_rate,
                auto_convert: false,
            });
        }
    }
    Ok(result)
}

fn rate(value: f64) -> u32 {
    if (8000.0..=384000.0).contains(&value) {
        value.round() as u32
    } else {
        0
    }
}

fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

fn prefix_match(first: &str, second: &str) -> bool {
    let first = normalized(first);
    let second = normalized(second);
    first.chars().count().min(second.chars().count()) >= 28
        && (first.starts_with(&second) || second.starts_with(&first))
}

pub(super) fn next_device(attempts: &[Attempt<'_>], selected: usize) -> Option<usize> {
    let current = attempts[selected].device.index;
    attempts
        .iter()
        .enumerate()
        .skip(selected + 1)
        .find(|(_, entry)| entry.device.index != current)
        .map(|(index, _)| index)
}

pub(super) struct Stream {
    pa: &'static PortAudio,
    handle: *mut c_void,
    pub(super) channels: usize,
    pub(super) rate: u32,
}

impl Stream {
    pub(super) fn open(
        attempt: &Attempt<'_>,
        input: bool,
        channels: i32,
        buffer_frames: u32,
        callback: Option<(Callback, *mut c_void)>,
    ) -> Result<Self, String> {
        let pa = pa()?;
        let mut info = WasapiInfo {
            size: 56,
            host_type: WASAPI,
            version: 1,
            flags: 1 << 6,
            channel_mask: 0,
            host_processor_out: null(),
            host_processor_in: null(),
            priority: 0,
            category: 0,
            option: 0,
            passthrough_format: 0,
            encoded_rate: 0,
            encoded_channels: 0,
            encoded_bytes_per_second: 0,
        };
        let mut parameters = Parameters {
            device: attempt.device.index,
            channels,
            format: 1, // paFloat32
            latency: if input {
                attempt.device.input_latency
            } else {
                attempt.device.output_latency
            },
            host_specific: null(),
        };
        let (callback, user_data) =
            callback.map_or((None, null_mut()), |(fun, data)| (Some(fun), data));
        let _lock = STREAM_CHANGES.lock().unwrap_or_else(|err| err.into_inner());
        let mut handle = null_mut();
        let mut try_open = |parameters: &Parameters| unsafe {
            (pa.stream_open)(
                &mut handle,
                if input { parameters } else { null() },
                if input { null() } else { parameters },
                f64::from(attempt.rate),
                buffer_frames,
                0,
                callback,
                user_data,
            )
        };
        if attempt.auto_convert {
            parameters.host_specific = (&info as *const WasapiInfo).cast();
        }
        let mut result = try_open(&parameters);
        if result == INCOMPATIBLE_HOST_INFO && attempt.auto_convert {
            info.size = std::mem::size_of::<WasapiInfo>() as u32;
            parameters.host_specific = (&info as *const WasapiInfo).cast();
            result = try_open(&parameters);
        }
        if result < 0 {
            return Err(pa
                .check(result, &format!("Open {}", attempt.description()))
                .unwrap_err());
        }
        result = unsafe { (pa.stream_start)(handle) };
        if result < 0 {
            unsafe {
                (pa.stream_close)(handle);
            }
            return Err(pa
                .check(result, &format!("Start {}", attempt.description()))
                .unwrap_err());
        }
        Ok(Self {
            pa,
            handle,
            channels: channels as usize,
            rate: attempt.rate,
        })
    }

    pub(super) fn read(&self, data: &mut [f32], frames: usize) -> Result<(), String> {
        assert!(data.len() >= frames * self.channels);
        let result =
            unsafe { (self.pa.stream_read)(self.handle, data.as_mut_ptr(), frames as u32) };
        if result != INPUT_OVERFLOW {
            self.pa.check(result, "Read microphone")?;
        }
        Ok(())
    }

    pub(super) fn write(&self, data: &[f32], frames: usize) -> Result<(), String> {
        assert!(data.len() >= frames * self.channels);
        let result = unsafe { (self.pa.stream_write)(self.handle, data.as_ptr(), frames as u32) };
        if result != OUTPUT_UNDERFLOW {
            self.pa.check(result, "Write audio")?;
        }
        Ok(())
    }

    pub(super) fn drain(&self) -> Result<(), String> {
        self.pa
            .check(
                unsafe { (self.pa.stream_stop)(self.handle) },
                "Drain playback",
            )
            .map(|_| ())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _lock = STREAM_CHANGES.lock().unwrap_or_else(|err| err.into_inner());
        unsafe {
            (self.pa.stream_close)(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(index: i32, name: &str, host_type: i32) -> Device {
        Device {
            index,
            name: name.to_owned(),
            host_api: String::new(),
            endpoint_id: None,
            input_channels: 1,
            output_channels: 0,
            sample_rate: 44100.0,
            host_type,
            input_latency: 0.1,
            output_latency: 0.1,
        }
    }

    #[test]
    fn legacy_fallback_preserves_selected_device() {
        let name = "Microphone (High Definition Audio Device)";
        let devices = vec![
            fake(3, name, WASAPI),
            fake(1, &name[..31], MME),
            fake(2, name, DIRECT_SOUND),
            fake(7, "USB headset", MME),
        ];
        let plan = attempts(&devices, 3, true).unwrap();
        assert!(plan[0].auto_convert && plan[0].rate == 48000);
        let ds = next_device(&plan, 0).unwrap();
        assert_eq!(plan[ds].device.index, 2);
        let mme = next_device(&plan, ds).unwrap();
        assert_eq!(plan[mme].device.index, 1);
        assert!(next_device(&plan, mme).is_none());
        let mut ambiguous = devices.clone();
        ambiguous.push(fake(8, &name[..31], MME));
        assert!(!attempts(&ambiguous, 3, true)
            .unwrap()
            .iter()
            .any(|attempt| attempt.device.host_type == MME));
    }

    #[test]
    fn x64_stream_parameter_layout() {
        assert_eq!(std::mem::size_of::<WasapiInfo>(), 72);
        assert_eq!(std::mem::size_of::<Parameters>(), 32);
        assert_eq!(std::mem::size_of::<DeviceInfo>(), 72);
    }
}
