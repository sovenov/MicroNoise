use super::portaudio::{Attempt, Stream};
use super::signal::Resampler;
use super::{FRAME_SIZE, SAMPLE_RATE};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

pub(super) fn block_size(rate: u32) -> usize {
    (f64::from(rate) / 100.0).round() as usize
}

pub(super) struct CaptureBuffer {
    raw: Vec<f32>,
    mono: Vec<f32>,
    converted: Vec<f32>,
    resampler: Option<Resampler>,
    frames: usize,
    channels: usize,
}

impl CaptureBuffer {
    pub(super) fn new(stream: &Stream) -> Self {
        let frames = block_size(stream.rate);
        let resampler =
            (stream.rate != SAMPLE_RATE).then(|| Resampler::new(stream.rate, SAMPLE_RATE));
        let converted = resampler.as_ref().map_or(0, |value| value.capacity(frames));
        Self {
            raw: vec![0.0; frames * stream.channels],
            mono: vec![0.0; if stream.channels == 1 { 0 } else { frames }],
            converted: vec![0.0; converted],
            resampler,
            frames,
            channels: stream.channels,
        }
    }

    pub(super) fn read(&mut self, stream: &Stream) -> Result<&[f32], String> {
        stream.read(&mut self.raw, self.frames)?;
        if self.channels == 1 {
            return Ok(&self.raw);
        }
        for (dest, channel) in self
            .mono
            .iter_mut()
            .zip(self.raw.chunks_exact(self.channels))
        {
            *dest = channel[0];
        }
        Ok(&self.mono)
    }

    pub(super) fn convert(&mut self) -> &[f32] {
        let mono = if self.channels == 1 {
            &self.raw
        } else {
            &self.mono
        };
        if let Some(resampler) = &mut self.resampler {
            let count = resampler.process(mono, &mut self.converted);
            &self.converted[..count]
        } else {
            mono
        }
    }
}

pub(super) struct RenderBuffer {
    converted: Vec<f32>,
    interleaved: Vec<f32>,
    resampler: Option<Resampler>,
}

impl RenderBuffer {
    pub(super) fn new(stream: &Stream) -> Self {
        let resampler =
            (stream.rate != SAMPLE_RATE).then(|| Resampler::new(SAMPLE_RATE, stream.rate));
        let frames = resampler
            .as_ref()
            .map_or(FRAME_SIZE, |state| state.capacity(FRAME_SIZE));
        Self {
            converted: vec![0.0; if resampler.is_some() { frames } else { 0 }],
            interleaved: vec![
                0.0;
                if stream.channels == 1 {
                    0
                } else {
                    frames * stream.channels
                }
            ],
            resampler,
        }
    }

    pub(super) fn write(&mut self, stream: &Stream, mono: &[f32]) -> Result<(), String> {
        let mono = if let Some(resampler) = &mut self.resampler {
            let count = resampler.process(mono, &mut self.converted);
            &self.converted[..count]
        } else {
            mono
        };
        if mono.is_empty() {
            return Ok(());
        }
        if stream.channels == 1 {
            return stream.write(mono, mono.len());
        }
        for (channels, sample) in self.interleaved.chunks_exact_mut(stream.channels).zip(mono) {
            channels.fill(*sample);
        }
        stream.write(&self.interleaved, mono.len())
    }
}

pub(super) struct MonitorOutput {
    // Close the PortAudio stream before freeing the callback context.
    _stream: Stream,
    context: Arc<MonitorContext>,
    converted: Vec<f32>,
    resampler: Option<Resampler>,
}

impl MonitorOutput {
    pub(super) fn open(attempts: &[Attempt<'_>]) -> Result<Self, String> {
        let mut error = "No compatible monitoring stream.".to_owned();
        for attempt in attempts {
            let channels = attempt.device.output_channels.min(2) as usize;
            let context = Arc::new(MonitorContext {
                channels,
                ring: Mutex::new(Ring {
                    buffer: vec![0.0; (((attempt.rate as usize) * 8 + 50) / 100) * channels],
                    read: 0,
                    write: 0,
                    buffered: 0,
                    channels,
                }),
            });
            let callback_context = Arc::as_ptr(&context).cast_mut().cast();
            let block = block_size(attempt.rate) as u32;
            match Stream::open(
                attempt,
                false,
                channels as i32,
                block,
                Some((fill_monitor, callback_context)),
            ) {
                Ok(stream) => {
                    let resampler = (stream.rate != SAMPLE_RATE)
                        .then(|| Resampler::new(SAMPLE_RATE, stream.rate));
                    let converted = vec![
                        0.0;
                        resampler
                            .as_ref()
                            .map_or(0, |value| value.capacity(FRAME_SIZE))
                    ];
                    return Ok(Self {
                        _stream: stream,
                        context,
                        converted,
                        resampler,
                    });
                }
                Err(failure) => error = failure,
            }
        }
        Err(error)
    }

    pub(super) fn push(&mut self, samples: &[f32]) {
        let samples = if let Some(resampler) = &mut self.resampler {
            let count = resampler.process(samples, &mut self.converted);
            &self.converted[..count]
        } else {
            samples
        };
        // A slow monitor device never waits or applies backpressure to the cable stream.
        if let Ok(mut ring) = self.context.ring.try_lock() {
            ring.push(samples);
        }
    }
}

struct Ring {
    buffer: Vec<f32>,
    read: usize,
    write: usize,
    buffered: usize,
    channels: usize,
}

impl Ring {
    fn push(&mut self, samples: &[f32]) {
        let capacity = self.buffer.len();
        let first_to_keep = samples.len().saturating_sub(capacity / self.channels);
        let samples = &samples[first_to_keep..];
        let incoming = samples.len() * self.channels;
        let overwritten = (self.buffered + incoming).saturating_sub(capacity);
        self.read = (self.read + overwritten) % capacity;
        self.buffered -= overwritten;
        for sample in samples {
            self.buffer[self.write..self.write + self.channels]
                .fill((f64::from(*sample) * 0.7) as f32);
            self.write += self.channels;
            if self.write == capacity {
                self.write = 0;
            }
        }
        self.buffered += incoming;
    }

    fn fill(&mut self, output: &mut [f32]) {
        let available = output.len().min(self.buffered);
        let before_wrap = available.min(self.buffer.len() - self.read);
        output[..before_wrap].copy_from_slice(&self.buffer[self.read..self.read + before_wrap]);
        output[before_wrap..available].copy_from_slice(&self.buffer[..available - before_wrap]);
        self.read = (self.read + available) % self.buffer.len();
        self.buffered -= available;
        output[available..].fill(0.0);
    }
}

// PortAudio may call this while push() owns the mutex. Read the immutable
// channel count even then by bundling it with the mutex in the stable context.
unsafe extern "C" fn fill_monitor(
    _input: *const c_void,
    output: *mut c_void,
    frames: u32,
    _time: *const c_void,
    _flags: u32,
    context: *mut c_void,
) -> i32 {
    if output.is_null() {
        return 0;
    }
    let context = unsafe { &*context.cast::<MonitorContext>() };
    let count = frames as usize * context.channels;
    let output = unsafe { std::slice::from_raw_parts_mut(output.cast::<f32>(), count) };
    if let Ok(mut ring) = context.ring.try_lock() {
        ring.fill(output);
    } else {
        output.fill(0.0);
    }
    0 // paContinue
}

struct MonitorContext {
    channels: usize,
    ring: Mutex<Ring>,
}
