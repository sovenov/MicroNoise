use super::native::{symbol, Library};
use super::{Mode, FRAME_SIZE, SAMPLE_RATE};
use std::ffi::c_void;
use std::sync::OnceLock;

pub(super) fn clip(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

pub(super) fn pcm16(sample: f32, scale: f64) -> i16 {
    (f64::from(sample) * scale) as i16
}

pub(super) fn gain(frame: &mut [f32], multiplier: f64) {
    for sample in frame {
        *sample = clip((f64::from(*sample) * multiplier) as f32);
    }
}

pub(super) fn level(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let squares = samples
        .iter()
        .filter(|value| value.is_finite())
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>();
    let rms = (squares / samples.len() as f64).sqrt();
    if rms <= 1e-7 {
        0.0
    } else {
        ((20.0 * rms.log10() + 60.0) * (100.0 / 60.0)).clamp(0.0, 100.0)
    }
}

pub(super) struct Resampler {
    step: f64,
    position: f64,
    previous: Option<f32>,
}

impl Resampler {
    pub(super) fn new(source: u32, destination: u32) -> Self {
        debug_assert!(source > 0 && destination > 0);
        Self {
            step: f64::from(source) / f64::from(destination),
            position: 0.0,
            previous: None,
        }
    }

    pub(super) fn capacity(&self, count: usize) -> usize {
        (count as f64 / self.step).ceil() as usize + 2
    }

    pub(super) fn process(&mut self, source: &[f32], output: &mut [f32]) -> usize {
        if source.is_empty() {
            return 0;
        }
        let count = source.len();
        let previous = self.previous.unwrap_or(source[0]);
        let frames = if self.position > count as f64 {
            0
        } else {
            ((count as f64 - self.position) / self.step).floor() as usize + 1
        };
        for (index, result) in output[..frames].iter_mut().enumerate() {
            let position = (self.position + index as f64 * self.step).min(count as f64);
            let left = position as usize;
            let fraction = position - left as f64;
            let a = f64::from(if left == 0 {
                previous
            } else {
                source[left - 1]
            });
            let b = f64::from(source[left.min(count - 1)]);
            *result = (a * (1.0 - fraction) + b * fraction) as f32;
        }
        self.position = (self.position + frames as f64 * self.step - count as f64).max(0.0);
        self.previous = source.last().copied();
        frames
    }
}

pub(super) struct SilenceProbe {
    remaining: usize,
    done: bool,
}

impl SilenceProbe {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            remaining: rate as usize * 2 / 5,
            done: false,
        }
    }

    pub(super) fn should_switch(&mut self, samples: &[f32]) -> bool {
        if self.done {
            return false;
        }
        if samples.iter().any(|sample| sample.abs() > 1e-5) {
            self.done = true;
            return false;
        }
        self.remaining = self.remaining.saturating_sub(samples.len());
        self.done = self.remaining == 0;
        self.done
    }
}

type State = *mut c_void;
type Destroy = unsafe extern "C" fn(State);

struct SpeexApi {
    _library: Library,
    create: unsafe extern "C" fn(i32, i32) -> State,
    control: unsafe extern "C" fn(State, i32, *mut i32) -> i32,
    process: unsafe extern "C" fn(State, *mut i16) -> i32,
    destroy: Destroy,
}

impl SpeexApi {
    fn load() -> Result<Self, String> {
        let library = Library::load("libspeexdsp.dll")?;
        Ok(Self {
            create: symbol!(
                library,
                "speex_preprocess_state_init",
                unsafe extern "C" fn(i32, i32) -> State
            ),
            control: symbol!(
                library,
                "speex_preprocess_ctl",
                unsafe extern "C" fn(State, i32, *mut i32) -> i32
            ),
            process: symbol!(
                library,
                "speex_preprocess_run",
                unsafe extern "C" fn(State, *mut i16) -> i32
            ),
            destroy: symbol!(library, "speex_preprocess_state_destroy", Destroy),
            _library: library,
        })
    }
}

pub(super) struct Speex {
    api: &'static SpeexApi,
    state: State,
    pcm: [i16; FRAME_SIZE],
}

impl Speex {
    fn new() -> Result<Self, String> {
        static API: OnceLock<Result<SpeexApi, String>> = OnceLock::new();
        let api = API
            .get_or_init(SpeexApi::load)
            .as_ref()
            .map_err(Clone::clone)?;
        let state = unsafe { (api.create)(FRAME_SIZE as i32, SAMPLE_RATE as i32) };
        if state.is_null() {
            return Err("Speex could not initialize its state.".into());
        }
        let result = Self {
            api,
            state,
            pcm: [0; FRAME_SIZE],
        };
        // Denoise, noise suppression in dB, AGC, VAD, and dereverb.
        for (request, mut value) in [(0, 1), (18, -60), (2, 0), (4, 0), (8, 0)] {
            if unsafe { (api.control)(state, request, &mut value) } != 0 {
                return Err(format!("Speex rejected control {request}."));
            }
        }
        Ok(result)
    }

    fn process(&mut self, source: &[f32; FRAME_SIZE], output: &mut [f32; FRAME_SIZE]) -> f64 {
        for (pcm, sample) in self.pcm.iter_mut().zip(source) {
            *pcm = pcm16(*sample, 32768.0);
        }
        let result = unsafe { (self.api.process)(self.state, self.pcm.as_mut_ptr()) };
        for (sample, pcm) in output.iter_mut().zip(self.pcm) {
            *sample = f32::from(pcm) * (1.0 / 32768.0);
        }
        f64::from(result)
    }
}

impl Drop for Speex {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.state);
        }
    }
}

struct RnNoiseApi {
    _library: Library,
    create: unsafe extern "C" fn() -> State,
    process: unsafe extern "C" fn(State, *const f32, *mut f32) -> i32,
    latency: unsafe extern "C" fn(State) -> i32,
    destroy: Destroy,
}

impl RnNoiseApi {
    fn load() -> Result<Self, String> {
        let library = Library::load("micronoise_rnnoise122.dll")?;
        Ok(Self {
            create: symbol!(
                library,
                "mn_rnnoise122_create",
                unsafe extern "C" fn() -> State
            ),
            process: symbol!(
                library,
                "mn_rnnoise122_process",
                unsafe extern "C" fn(State, *const f32, *mut f32) -> i32
            ),
            latency: symbol!(
                library,
                "mn_rnnoise122_latency",
                unsafe extern "C" fn(State) -> i32
            ),
            destroy: symbol!(library, "mn_rnnoise122_destroy", Destroy),
            _library: library,
        })
    }
}

pub(super) struct RnNoise {
    api: &'static RnNoiseApi,
    state: State,
}

impl RnNoise {
    fn new() -> Result<Self, String> {
        static API: OnceLock<Result<RnNoiseApi, String>> = OnceLock::new();
        let api = API
            .get_or_init(RnNoiseApi::load)
            .as_ref()
            .map_err(Clone::clone)?;
        let state = unsafe { (api.create)() };
        if state.is_null() {
            return Err("Noise Suppression v1.22 native core could not start.".into());
        }
        Ok(Self { api, state })
    }

    fn process(
        &mut self,
        source: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
    ) -> Result<f64, String> {
        if unsafe { (self.api.process)(self.state, source.as_ptr(), output.as_mut_ptr()) } != 1 {
            return Err("Noise Suppression v1.22 could not process the block.".into());
        }
        Ok(0.0) // The native bridge exposes the audio, not the internal VAD probability.
    }

    fn latency(&self) -> i32 {
        unsafe { (self.api.latency)(self.state) }
    }
}

impl Drop for RnNoise {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.state);
        }
    }
}

pub(super) enum Processor {
    Light(Speex),
    Strong(RnNoise),
    Passthrough,
}

impl Processor {
    pub(super) fn create(mode: Mode) -> Result<Self, String> {
        match mode {
            Mode::Light => Speex::new().map(Self::Light),
            Mode::Strong => RnNoise::new().map(Self::Strong),
        }
    }

    pub(super) fn process(
        &mut self,
        source: &[f32; FRAME_SIZE],
        output: &mut [f32; FRAME_SIZE],
    ) -> Result<f64, String> {
        match self {
            Self::Light(processor) => Ok(processor.process(source, output)),
            Self::Strong(processor) => processor.process(source, output),
            Self::Passthrough => {
                output.copy_from_slice(source);
                Ok(0.0)
            }
        }
    }
}

pub(super) fn test_dsp() -> Result<(), String> {
    if pcm16(-1.0, 32768.0) != i16::MIN
        || pcm16(1.0, 32768.0) != i16::MAX
        || level(&[0.0; 4]) != 0.0
    {
        return Err("PCM and level conversion failed".into());
    }
    let mut resampler = Resampler::new(44100, 48000);
    let frames = [0.25; 441];
    let mut data = vec![0.0; resampler.capacity(frames.len())];
    let mut total = 0usize;
    for _ in 0..100 {
        let count = resampler.process(&frames, &mut data);
        total += count;
        if data[..count]
            .iter()
            .any(|sample| (*sample - 0.25).abs() > 1e-6)
        {
            return Err("Resampler did not preserve constant signal".into());
        }
    }
    if total.abs_diff(48000) > 1 {
        return Err("Resampler dropped or duplicated samples".into());
    }
    let mut silence = SilenceProbe::new(44100);
    for _ in 0..39 {
        if silence.should_switch(&[0.0; 441]) {
            return Err("Input switched before 400 ms".into());
        }
    }
    if !silence.should_switch(&[0.0; 441]) || silence.should_switch(&[0.0; 441]) {
        return Err("Silent input did not switch once at 400 ms".into());
    }
    let mut probe = SilenceProbe::new(44100);
    if probe.should_switch(&[0.00002; 441]) || (0..40).any(|_| probe.should_switch(&[0.0; 441])) {
        return Err("Quiet working input unexpectedly switched APIs".into());
    }
    let mut source = [0.0; FRAME_SIZE];
    let mut output = [0.0; FRAME_SIZE];
    for mode in [Mode::Light, Mode::Strong] {
        let mut processor = Processor::create(mode)?;
        if let Processor::Strong(core) = &processor {
            if core.latency() != 1440 {
                return Err("Noise Suppression v1.22 latency differs from 1440 samples".into());
            }
        }
        for frame in 0..120 {
            for (index, sample) in source.iter_mut().enumerate() {
                *sample = (0.1
                    * ((frame * FRAME_SIZE + index) as f64 * std::f64::consts::TAU * 300.0
                        / f64::from(SAMPLE_RATE))
                    .sin()) as f32;
            }
            let score = processor.process(&source, &mut output)?;
            if !(0.0..=1.0).contains(&score)
                || output
                    .iter()
                    .any(|sample| !sample.is_finite() || sample.abs() > 1.1)
            {
                return Err(format!("{mode:?} denoiser output is invalid"));
            }
        }
    }
    Ok(())
}
