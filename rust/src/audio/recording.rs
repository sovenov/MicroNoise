use super::buffers::RenderBuffer;
use super::native::{ComScope, MultimediaThread};
use super::portaudio::{attempts, default_device, list_devices};
use super::{open_output, signal, FRAME_SIZE, SAMPLE_RATE};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Recording {
    capture: Option<(Vec<i16>, usize)>,
    saved: Option<Arc<[i16]>>,
}

impl Recording {
    pub(super) fn start(&mut self, seconds: u32) -> bool {
        if !(1..=60).contains(&seconds) || self.capture.is_some() {
            return false;
        }
        let target = (SAMPLE_RATE * seconds) as usize;
        self.capture = Some((Vec::with_capacity(target), target));
        true
    }

    pub(super) fn stop(&mut self) -> bool {
        let Some((samples, _)) = self.capture.take() else {
            return false;
        };
        if !samples.is_empty() {
            self.saved = Some(samples.into());
        }
        true
    }

    pub(super) fn push(&mut self, frame: &[f32]) -> bool {
        let Some((samples, target)) = &mut self.capture else {
            return false;
        };
        let frames_to_add = frame.len().min(*target - samples.len());
        samples.extend(
            frame[..frames_to_add]
                .iter()
                .map(|value| signal::pcm16(*value, 32767.0)),
        );
        if samples.len() == *target {
            return self.stop();
        }
        false
    }

    pub(super) fn progress(&self) -> f64 {
        self.capture.as_ref().map_or(0.0, |(samples, target)| {
            samples.len() as f64 / *target as f64
        })
    }

    pub(super) fn saved(&self) -> Option<Arc<[i16]>> {
        self.saved.clone()
    }
}

pub(super) fn save(path: &Path, samples: &[i16]) -> Result<(), String> {
    let file = File::create(path).map_err(|error| error.to_string())?;
    write_wave(BufWriter::new(file), samples).map_err(|error| error.to_string())
}

fn write_wave(mut file: impl Write, samples: &[i16]) -> io::Result<()> {
    let data_bytes = samples.len() as u32 * 2;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + data_bytes).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&1u16.to_le_bytes())?; // PCM
    file.write_all(&1u16.to_le_bytes())?; // mono
    file.write_all(&SAMPLE_RATE.to_le_bytes())?;
    file.write_all(&(SAMPLE_RATE * 2).to_le_bytes())?;
    file.write_all(&2u16.to_le_bytes())?;
    file.write_all(&16u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&data_bytes.to_le_bytes())?;
    for sample in samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    file.flush()
}

pub(super) fn play(samples: &[i16], device: i32, stop: &AtomicBool) -> Result<(), String> {
    let _com = ComScope::enter()?;
    let _priority = MultimediaThread::enter();
    let devices = list_devices()?;
    let target = if device >= 0 {
        device
    } else {
        default_device(false)?
    };
    let stream = open_output(&attempts(&devices, target, false)?)?;
    let mut render = RenderBuffer::new(&stream);
    let mut frame = [0.0; FRAME_SIZE];
    for chunk in samples.chunks(FRAME_SIZE) {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        for (sample, pcm) in frame.iter_mut().zip(chunk) {
            *sample = f32::from(*pcm) * (1.0 / 32768.0);
        }
        render.write(&stream, &frame[..chunk.len()])?;
    }
    if !stop.load(Ordering::Acquire) {
        stream.drain()?;
    }
    Ok(())
}

pub(super) fn test_recording() -> Result<(), String> {
    let mut recorder = Recording::default();
    if !recorder.start(1) || recorder.start(1) {
        return Err("Recording state is inconsistent".into());
    }
    let frame = [-0.5; FRAME_SIZE];
    if recorder.push(&frame) || recorder.progress() != 0.01 {
        return Err("Recording progress differs from elapsed audio".into());
    }
    if !recorder.stop() {
        return Err("Could not finish recording".into());
    }
    let samples = recorder.saved().ok_or("Recording not saved")?;
    if samples.len() != FRAME_SIZE || samples[0] != -16383 {
        return Err("Recorded PCM does not match input".into());
    }
    let mut wave = Vec::new();
    write_wave(&mut wave, &samples).map_err(|error| error.to_string())?;
    if &wave[..4] != b"RIFF" || &wave[36..40] != b"data" || wave.len() != 44 + FRAME_SIZE * 2 {
        return Err("Invalid recorded WAV header".into());
    }
    Ok(())
}
