mod benchmark;
mod buffers;
mod effects;
mod native;
mod portaudio;
mod recording;
mod signal;

pub use effects::VoiceEffect;
pub use portaudio::{default_device, list_devices, Device};

use buffers::{block_size, CaptureBuffer, MonitorOutput, RenderBuffer};
use effects::PostProcessor;
use native::{ComScope, MultimediaThread};
use portaudio::{attempts, next_device, Attempt, Stream};
use signal::{Processor, SilenceProbe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const SAMPLE_RATE: u32 = 48_000;
pub const FRAME_SIZE: usize = 480;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Light,
    Strong,
}

impl Mode {
    fn from_u8(value: u8) -> Self {
        if value == 1 {
            Self::Strong
        } else {
            Self::Light
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceSelection {
    pub input: i32,
    pub output: i32,
    pub monitor: i32,
    pub monitor_enabled: bool,
}

impl Default for DeviceSelection {
    fn default() -> Self {
        Self {
            input: -1,
            output: -1,
            monitor: -1,
            monitor_enabled: false,
        }
    }
}

#[derive(Debug)]
pub enum AudioEvent {
    Running(bool),
    Error(String),
    RecordingCompleted,
    PlaybackCompleted,
    Status(String),
}

pub struct Engine {
    shared: Arc<Shared>,
    selection: Mutex<DeviceSelection>,
    worker: Mutex<Option<Worker>>,
    playback: Mutex<Option<Worker>>,
}

struct Shared {
    events: Sender<AudioEvent>,
    running: AtomicBool,
    playing: AtomicBool,
    gain: AtomicU64,
    mode: AtomicU8,
    effect: AtomicU8,
    meter_requested: AtomicBool,
    meters: Mutex<Meters>,
    recording_active: AtomicBool,
    recording: Mutex<recording::Recording>,
}

struct Meters {
    enabled: bool,
    valid: bool,
    input: [f32; FRAME_SIZE],
    output: [f32; FRAME_SIZE],
    speech: f64,
}

struct Worker {
    stop: Arc<AtomicBool>,
    join: JoinHandle<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl Engine {
    pub fn new(events: Sender<AudioEvent>) -> Self {
        Self {
            shared: Arc::new(Shared {
                events,
                running: AtomicBool::new(false),
                playing: AtomicBool::new(false),
                gain: AtomicU64::new(1.0f64.to_bits()),
                mode: AtomicU8::new(Mode::Light as u8),
                effect: AtomicU8::new(VoiceEffect::None as u8),
                meter_requested: AtomicBool::new(false),
                meters: Mutex::new(Meters {
                    enabled: false,
                    valid: false,
                    input: [0.0; FRAME_SIZE],
                    output: [0.0; FRAME_SIZE],
                    speech: 0.0,
                }),
                recording_active: AtomicBool::new(false),
                recording: Mutex::new(recording::Recording::default()),
            }),
            selection: Mutex::new(DeviceSelection::default()),
            worker: Mutex::new(None),
            playback: Mutex::new(None),
        }
    }

    pub fn configure(&self, selection: DeviceSelection) {
        {
            let mut current = lock(&self.selection);
            if *current == selection {
                return;
            }
            *current = selection;
        }
        if self.is_running() {
            if stop_worker(&self.worker) {
                if let Err(error) = self.start() {
                    self.shared.send(AudioEvent::Error(error));
                }
            } else {
                self.shared.send(AudioEvent::Error(
                    "The audio driver is still finishing a stream operation.".into(),
                ));
            }
        }
    }

    pub fn is_running(&self) -> bool {
        self.shared.running.load(Ordering::Acquire)
    }
    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Acquire)
    }

    pub fn start(&self) -> Result<(), String> {
        let selection = *lock(&self.selection);
        if selection.input < 0 || selection.output < 0 {
            return Err("Select a microphone and an output device.".into());
        }
        let mut worker = lock(&self.worker);
        if worker
            .as_ref()
            .map_or(false, |worker| !worker.join.is_finished())
        {
            return Ok(());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let task_stop = Arc::clone(&stop);
        let shared = Arc::clone(&self.shared);
        self.shared.running.store(true, Ordering::Release);
        let result = thread::Builder::new()
            .name("MicroNoise audio".into())
            .spawn(move || {
                let result = run_audio(&shared, &task_stop, selection);
                if let Err(error) = result {
                    if !task_stop.load(Ordering::Acquire) {
                        shared.send(AudioEvent::Error(error));
                    }
                }
                shared.running.store(false, Ordering::Release);
                shared.finish_recording();
                lock(&shared.meters).valid = false;
                shared.send(AudioEvent::Running(false));
            });
        match result {
            Ok(join) => {
                *worker = Some(Worker { stop, join });
                Ok(())
            }
            Err(error) => {
                self.shared.running.store(false, Ordering::Release);
                Err(error.to_string())
            }
        }
    }

    pub fn stop(&self) {
        if !stop_worker(&self.worker) {
            self.shared.send(AudioEvent::Error(
                "The audio driver is still finishing a stream operation.".into(),
            ));
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.shared.mode.store(mode as u8, Ordering::Relaxed);
    }

    pub fn set_gain(&self, gain_db: f64) {
        let db = if gain_db.is_nan() {
            0.0
        } else {
            gain_db.clamp(0.0, 30.0)
        };
        self.shared
            .gain
            .store(10.0_f64.powf(db / 20.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_voice_effect(&self, effect: VoiceEffect) {
        self.shared.effect.store(effect as u8, Ordering::Relaxed);
    }

    pub fn set_metering(&self, enabled: bool) {
        let mut meters = lock(&self.shared.meters);
        if meters.enabled == enabled {
            return;
        }
        meters.enabled = enabled;
        meters.valid = false;
        self.shared
            .meter_requested
            .store(enabled, Ordering::Relaxed);
    }

    pub fn levels(&self) -> (f64, f64, f64) {
        let meters = lock(&self.shared.meters);
        if meters.enabled {
            self.shared.meter_requested.store(true, Ordering::Relaxed);
        }
        if !meters.valid {
            return (0.0, 0.0, 0.0);
        }
        (
            signal::level(&meters.input),
            signal::level(&meters.output),
            meters.speech,
        )
    }

    pub fn start_recording(&self, seconds: u32) -> bool {
        let mut recording = lock(&self.shared.recording);
        if !self.is_running() || !recording.start(seconds) {
            return false;
        }
        self.shared.recording_active.store(true, Ordering::Relaxed);
        true
    }

    pub fn stop_recording(&self) {
        self.shared.finish_recording();
    }

    pub fn is_recording(&self) -> bool {
        self.shared.recording_active.load(Ordering::Relaxed)
    }
    pub fn recording_progress(&self) -> f64 {
        lock(&self.shared.recording).progress()
    }
    pub fn has_recording(&self) -> bool {
        lock(&self.shared.recording).saved().is_some()
    }

    pub fn save_recording(&self, path: &Path) -> Result<(), String> {
        let samples = lock(&self.shared.recording)
            .saved()
            .ok_or("No recording to save.")?;
        recording::save(path, &samples)
    }

    pub fn play_recording(&self, device: i32) -> Result<(), String> {
        let samples = lock(&self.shared.recording)
            .saved()
            .ok_or("No recording to play.")?;
        if !stop_worker(&self.playback) {
            return Err("Playback is still finishing.".into());
        }
        let mut player = lock(&self.playback);
        if player.is_some() {
            return Err("Playback is already running.".into());
        }
        let shared = Arc::clone(&self.shared);
        let stop = Arc::new(AtomicBool::new(false));
        let task_stop = Arc::clone(&stop);
        self.shared.playing.store(true, Ordering::Release);
        let result = thread::Builder::new()
            .name("MicroNoise playback".into())
            .spawn(move || {
                if let Err(error) = recording::play(&samples, device, &task_stop) {
                    if !task_stop.load(Ordering::Acquire) {
                        shared.send(AudioEvent::Error(error));
                    }
                }
                shared.playing.store(false, Ordering::Release);
                shared.send(AudioEvent::PlaybackCompleted);
            });
        match result {
            Ok(join) => {
                *player = Some(Worker { stop, join });
                Ok(())
            }
            Err(error) => {
                self.shared.playing.store(false, Ordering::Release);
                Err(error.to_string())
            }
        }
    }

    pub fn stop_playback(&self) {
        stop_worker(&self.playback);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_playback();
        self.stop();
    }
}

fn stop_worker(slot: &Mutex<Option<Worker>>) -> bool {
    let mut worker = lock(slot);
    let Some(running) = worker.as_ref() else {
        return true;
    };
    running.stop.store(true, Ordering::Release);
    let started = Instant::now();
    while !running.join.is_finished() {
        if started.elapsed() >= Duration::from_millis(1500) {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    worker
        .take()
        .map_or(true, |finished| finished.join.join().is_ok())
}

impl Shared {
    fn send(&self, event: AudioEvent) {
        let _ = self.events.send(event);
    }

    fn mode(&self) -> Mode {
        Mode::from_u8(self.mode.load(Ordering::Relaxed))
    }
    fn effect(&self) -> VoiceEffect {
        VoiceEffect::from_u8(self.effect.load(Ordering::Relaxed))
    }

    fn publish_meters(&self, input: &[f32; FRAME_SIZE], output: &[f32; FRAME_SIZE], speech: f64) {
        if !self.meter_requested.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut meters) = self.meters.try_lock() {
            if !meters.enabled {
                return;
            }
            meters.input.copy_from_slice(input);
            meters.output.copy_from_slice(output);
            meters.speech = speech;
            meters.valid = true;
            self.meter_requested.store(false, Ordering::Relaxed);
        }
    }

    fn finish_recording(&self) {
        let mut recording = lock(&self.recording);
        if !recording.stop() {
            return;
        }
        self.recording_active.store(false, Ordering::Relaxed);
        self.send(AudioEvent::RecordingCompleted);
    }

    fn record(&self, frame: &[f32]) {
        if !self.recording_active.load(Ordering::Relaxed) {
            return;
        }
        let mut recording = lock(&self.recording);
        if recording.push(frame) {
            self.recording_active.store(false, Ordering::Relaxed);
            self.send(AudioEvent::RecordingCompleted);
        }
    }
}

fn run_audio(shared: &Shared, stop: &AtomicBool, selection: DeviceSelection) -> Result<(), String> {
    let _com = ComScope::enter()?;
    let _priority = MultimediaThread::enter();
    let devices = list_devices()?;
    let plan = attempts(&devices, selection.input, true)?;
    let (mut input, mut current) = open_input(&plan, 0, false)?;
    let output_plan = attempts(&devices, selection.output, false)?;
    let output = open_output(&output_plan)?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    shared.send(AudioEvent::Running(true));
    shared.send(AudioEvent::Status(format!(
        "{} → {} ({})",
        plan[current].description(),
        devices
            .iter()
            .find(|device| device.index == selection.output)
            .map_or("", |device| device.name.as_str()),
        output.rate
    )));
    let mut monitor = if selection.monitor_enabled && selection.monitor != selection.output {
        let opened = default_monitor_index(selection.monitor)
            .and_then(|index| {
                if index == selection.output {
                    return Err("Select a playback device other than the virtual cable.".into());
                }
                attempts(&devices, index, false)
            })
            .and_then(|plan| MonitorOutput::open(&plan));
        match opened {
            Ok(stream) => Some(stream),
            Err(error) => {
                shared.send(AudioEvent::Error(format!("Monitoring output: {error}")));
                None
            }
        }
    } else {
        None
    };
    let mut capture = CaptureBuffer::new(&input);
    let mut render = RenderBuffer::new(&output);
    let mut probe = next_device(&plan, current).map(|_| SilenceProbe::new(input.rate));
    let mut source = [0.0; FRAME_SIZE];
    let mut processed = [0.0; FRAME_SIZE];
    let mut collected = 0usize;
    let mut mode = shared.mode();
    let mut processor = create_processor(mode, shared);
    let mut post = PostProcessor::new(shared.effect());
    while !stop.load(Ordering::Acquire) {
        let raw = capture.read(&input)?;
        if stop.load(Ordering::Acquire) {
            break;
        }
        if probe
            .as_mut()
            .map_or(false, |probe| probe.should_switch(raw))
        {
            if let Some(next) = next_device(&plan, current) {
                drop(input);
                match open_input(&plan, next, false) {
                    Ok((new_input, index)) => {
                        input = new_input;
                        current = index;
                        probe = next_device(&plan, current).map(|_| SilenceProbe::new(input.rate));
                        shared.send(AudioEvent::Status(format!(
                            "Capture switched to {}",
                            plan[current].description()
                        )));
                    }
                    Err(error) => {
                        shared.send(AudioEvent::Status(format!(
                            "Alternate capture unavailable: {error}"
                        )));
                        input = open_input(&plan, current, true)?.0;
                        probe = None;
                    }
                }
                capture = CaptureBuffer::new(&input);
                collected = 0;
                continue;
            }
        }
        let mut available = capture.convert();
        while !available.is_empty() {
            let count = available.len().min(FRAME_SIZE - collected);
            source[collected..collected + count].copy_from_slice(&available[..count]);
            available = &available[count..];
            collected += count;
            if collected < FRAME_SIZE {
                continue;
            }
            collected = 0;
            let requested_mode = shared.mode();
            if requested_mode != mode {
                processor = create_processor(requested_mode, shared);
                mode = requested_mode;
            }
            let speech = processor.process(&source, &mut processed)?;
            post.process(
                &mut processed,
                f64::from_bits(shared.gain.load(Ordering::Relaxed)),
                shared.effect(),
            );
            shared.publish_meters(&source, &processed, speech);
            shared.record(&processed);
            if let Some(monitor) = &mut monitor {
                monitor.push(&processed);
            }
            render.write(&output, &processed)?;
        }
    }
    Ok(())
}

fn default_monitor_index(index: i32) -> Result<i32, String> {
    if index >= 0 {
        Ok(index)
    } else {
        default_device(false)
    }
}

fn create_processor(mode: Mode, shared: &Shared) -> Processor {
    match Processor::create(mode) {
        Ok(processor) => processor,
        Err(error) => {
            shared.send(AudioEvent::Error(format!(
                "Noise suppression unavailable: {error}"
            )));
            Processor::Passthrough
        }
    }
}

fn open_input(plan: &[Attempt<'_>], start: usize, exact: bool) -> Result<(Stream, usize), String> {
    let mut error = "No compatible capture stream.".to_owned();
    for (index, attempt) in plan.iter().enumerate().skip(start) {
        if exact && index != start {
            break;
        }
        let frames = block_size(attempt.rate) as u32;
        for channels in [1, attempt.device.input_channels] {
            match Stream::open(attempt, true, channels, frames, None) {
                Ok(stream) => return Ok((stream, index)),
                Err(failure) => error = failure,
            }
            if attempt.device.input_channels == 1 {
                break;
            }
        }
    }
    Err(error)
}

fn open_output(plan: &[Attempt<'_>]) -> Result<Stream, String> {
    let mut error = "No compatible output stream.".to_owned();
    for attempt in plan {
        match Stream::open(
            attempt,
            false,
            attempt.device.output_channels.min(2),
            0,
            None,
        ) {
            Ok(stream) => return Ok(stream),
            Err(failure) => error = failure,
        }
    }
    Err(error)
}

pub fn self_test() -> Result<(), String> {
    signal::test_dsp()?;
    effects::test_effects()?;
    recording::test_recording()
}

pub fn benchmark() -> Result<String, String> {
    benchmark::run()
}
