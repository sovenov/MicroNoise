#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(non_snake_case)] // Keep the executable name MicroNoise.exe.

mod audio;
mod runtime;
mod system;
mod ui;

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    let arg = arg.as_deref().and_then(OsStr::to_str);
    if let Some(
        command @ ("--self-test" | "--smoke-ui" | "--probe-devices" | "--benchmark-audio"),
    ) = arg
    {
        let Some(path) = args.next() else {
            return ExitCode::FAILURE;
        };
        let path = Path::new(&path);
        let result = match command {
            "--smoke-ui" => match args.next().as_deref().and_then(OsStr::to_str) {
                Some(panel) => ui::preview_panel(path, panel),
                None => ui::preview(path),
            },
            "--probe-devices" => probe_devices(path),
            "--benchmark-audio" => benchmark_audio(path),
            _ => run_self_test(path),
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                let _ = std::fs::write(path.with_extension("error.txt"), error);
                ExitCode::FAILURE
            }
        };
    }

    match launch(arg == Some(system::STARTUP_ARGUMENT)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let caption: Vec<u16> = "MicroNoise".encode_utf16().chain([0]).collect();
            let message: Vec<u16> = error.encode_utf16().chain([0]).collect();
            unsafe { MessageBoxW(0, message.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR) };
            ExitCode::FAILURE
        }
    }
}

fn launch(autostart: bool) -> Result<(), String> {
    let Some(instance) =
        system::SingleInstance::acquire(!autostart).map_err(|err| err.to_string())?
    else {
        return Ok(());
    };
    runtime::prepare().map_err(|err| err.to_string())?;
    ui::run(instance, autostart)
}

fn run_self_test(path: &Path) -> Result<(), String> {
    runtime::prepare().map_err(|err| err.to_string())?;
    audio::self_test()?;
    std::fs::write(path, "MicroNoise Rust 1.3.0\nAudio self-test passed\n")
        .map_err(|err| err.to_string())
}

fn benchmark_audio(path: &Path) -> Result<(), String> {
    runtime::prepare().map_err(|err| err.to_string())?;
    std::fs::write(path, audio::benchmark()?).map_err(|err| err.to_string())
}

fn probe_devices(path: &Path) -> Result<(), String> {
    runtime::prepare().map_err(|err| err.to_string())?;
    let mut report = String::from("PortAudio devices\n");
    for device in audio::list_devices()? {
        let _ = writeln!(
            report,
            "{}\t{}\t{}\t{} in / {} out\t{} Hz",
            device.index,
            device.host_api,
            device.name,
            device.input_channels,
            device.output_channels,
            device.sample_rate
        );
    }
    report.push_str("\nActive virtual recording endpoints\n");
    for endpoint in system::list_virtual_capture_endpoints().map_err(|err| err.to_string())? {
        let _ = writeln!(report, "{}", endpoint.name);
    }
    std::fs::write(path, report).map_err(|err| err.to_string())
}
