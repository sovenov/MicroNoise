use super::{Mode, PostProcessor, Processor, VoiceEffect, FRAME_SIZE, SAMPLE_RATE};
use std::ffi::c_void;
use std::fmt::Write as _;

const TEST_SECONDS: u64 = 30;
const TEST_BLOCKS: usize = (TEST_SECONDS * SAMPLE_RATE as u64) as usize / FRAME_SIZE;
const TRIALS: usize = 5;
const EFFECTS: [VoiceEffect; 4] = [
    VoiceEffect::None,
    VoiceEffect::Announcer,
    VoiceEffect::Headset2005,
    VoiceEffect::SmallHall,
];
const MODES: [Mode; 2] = [Mode::Light, Mode::Strong];

pub(super) fn run() -> Result<String, String> {
    let input = synthetic_input();
    let gain = 10.0_f64.powf(5.5 / 20.0);
    let mut output = [0.0; FRAME_SIZE];
    let mut measurements = [[[0f64; TRIALS]; EFFECTS.len()]; MODES.len()];
    for trial in 0..TRIALS {
        for mode in 0..MODES.len() {
            let mode = (mode + trial) % MODES.len();
            for effect in 0..EFFECTS.len() {
                let effect = (effect + trial) % EFFECTS.len();
                let mut processor = Processor::create(MODES[mode])?;
                let mut post = PostProcessor::new(EFFECTS[effect]);
                for frame in &input {
                    processor.process(frame, &mut output)?;
                    post.process(&mut output, gain, EFFECTS[effect]);
                }
                let start = process_cpu_ticks()?;
                for index in 0..TEST_BLOCKS {
                    processor.process(&input[index % input.len()], &mut output)?;
                    post.process(&mut output, gain, EFFECTS[effect]);
                    std::hint::black_box(&output);
                }
                let ticks = process_cpu_ticks()?.saturating_sub(start);
                measurements[mode][effect][trial] = ticks as f64 / 10_000.0;
            }
        }
    }
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Rust audio DSP benchmark. 48 kHz mono, 10 ms frames, +5.5 dB gain."
    );
    let _ = writeln!(text, "Speex and RNNoise v1.22 native bridge; post-processing included; no devices, UI or meters.");
    let _ = writeln!(
        text,
        "{TRIALS} trials of {TEST_SECONDS} simulated audio seconds; Windows process CPU time."
    );
    let _ = writeln!(
        text,
        "Mode\tPreset\ttrial CPU ms\tmedian CPU ms\tCPU ms/s\t% of one logical CPU"
    );
    for mode in 0..MODES.len() {
        for effect in 0..EFFECTS.len() {
            let values = measurements[mode][effect];
            let mut sorted = values;
            sorted.sort_by(f64::total_cmp);
            let median = sorted[TRIALS / 2];
            let per_second = median / TEST_SECONDS as f64;
            let _ = writeln!(
                text,
                "{:?}\t{:?}\t{:?}\t{median:.2}\t{per_second:.3}\t{:.3}",
                MODES[mode],
                EFFECTS[effect],
                values,
                per_second / 10.0
            );
        }
    }
    Ok(text)
}

fn synthetic_input() -> Vec<[f32; FRAME_SIZE]> {
    let mut seed = 122u32;
    (0..200)
        .map(|block| {
            let mut frame = [0.0; FRAME_SIZE];
            for (index, sample) in frame.iter_mut().enumerate() {
                let seconds = (block * FRAME_SIZE + index) as f64 / f64::from(SAMPLE_RATE);
                let phase = seconds * std::f64::consts::TAU;
                let phrase = (phase * 2.5).sin().max(0.0);
                let tone = (phase * 145.0).sin() * 0.18 + (phase * 720.0).sin() * 0.07;
                let brightness = (phase * 3300.0).sin() * 0.025 + (phase * 6700.0).sin() * 0.015;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (f64::from(seed) / 4_294_967_296.0 - 0.5) * 0.005;
                *sample = (phrase * (tone + brightness) + noise) as f32;
            }
            frame
        })
        .collect()
}

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn ticks(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn GetProcessTimes(
        process: *mut c_void,
        create: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> i32;
}

fn process_cpu_ticks() -> Result<u64, String> {
    let mut create = FileTime::default();
    let mut exit = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut create,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(kernel.ticks() + user.ticks())
}
