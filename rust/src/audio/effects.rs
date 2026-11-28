use super::{signal, FRAME_SIZE, SAMPLE_RATE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum VoiceEffect {
    None,
    Announcer,
    Headset2005,
    SmallHall,
}

impl VoiceEffect {
    pub(super) fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Announcer,
            2 => Self::Headset2005,
            3 => Self::SmallHall,
            _ => Self::None,
        }
    }
}

pub(super) struct PostProcessor {
    announcer: Announcer,
    headset: Headset,
    hall: Hall,
    previous: [f32; FRAME_SIZE],
    active: VoiceEffect,
}

impl PostProcessor {
    pub(super) fn new(active: VoiceEffect) -> Self {
        Self {
            announcer: Announcer::new(),
            headset: Headset::new(),
            hall: Hall::new(),
            previous: [0.0; FRAME_SIZE],
            active,
        }
    }

    pub(super) fn process(
        &mut self,
        frame: &mut [f32; FRAME_SIZE],
        gain: f64,
        requested: VoiceEffect,
    ) {
        if requested == self.active {
            process_preset(
                frame,
                gain,
                self.active,
                &mut self.announcer,
                &mut self.headset,
                &mut self.hall,
            );
            return;
        }
        self.previous.copy_from_slice(frame);
        process_preset(
            &mut self.previous,
            gain,
            self.active,
            &mut self.announcer,
            &mut self.headset,
            &mut self.hall,
        );
        match requested {
            VoiceEffect::None => (),
            VoiceEffect::Announcer => self.announcer.reset(),
            VoiceEffect::Headset2005 => self.headset.reset(),
            VoiceEffect::SmallHall => self.hall.reset(),
        }
        process_preset(
            frame,
            gain,
            requested,
            &mut self.announcer,
            &mut self.headset,
            &mut self.hall,
        );
        let step = 1.0 / (FRAME_SIZE - 1) as f32;
        frame[0] = self.previous[0];
        for (index, sample) in frame.iter_mut().enumerate().take(FRAME_SIZE - 1).skip(1) {
            let weight = index as f32 * step;
            *sample = (1.0 - weight) * self.previous[index] + weight * *sample;
        }
        self.active = requested;
    }
}

fn process_preset(
    frame: &mut [f32],
    gain: f64,
    effect: VoiceEffect,
    announcer: &mut Announcer,
    headset: &mut Headset,
    hall: &mut Hall,
) {
    if effect == VoiceEffect::None {
        signal::gain(frame, gain);
        return;
    }
    for sample in frame.iter_mut() {
        let value = f64::from(*sample) * gain;
        *sample = if value.is_nan() {
            0.0
        } else {
            value.clamp(-64.0, 64.0) as f32
        };
    }
    match effect {
        VoiceEffect::Announcer => announcer.process(frame),
        VoiceEffect::Headset2005 => headset.process(frame),
        VoiceEffect::SmallHall => hall.process(frame),
        VoiceEffect::None => (),
    }
    signal::gain(frame, 1.0);
}

fn soft_ceiling(sample: f32, knee: f32, ceiling: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= knee {
        return sample;
    }
    let over = magnitude - knee;
    let range = ceiling - knee;
    (knee + over * range / (over + range)).copysign(sample)
}

fn smooth(current: f32, target: f32, attack: f32, release: f32) -> f32 {
    current + (target - current) * if target > current { attack } else { release }
}

fn coefficient(milliseconds: f64) -> f32 {
    (1.0 - (-1000.0 / (f64::from(SAMPLE_RATE) * milliseconds)).exp()) as f32
}

fn silence_tiny(value: f32) -> f32 {
    if value.abs() < 1e-18 {
        0.0
    } else {
        value
    }
}

struct Announcer {
    rumble: Biquad,
    body: Biquad,
    boxiness: Biquad,
    presence: Biquad,
    sibilance: Biquad,
    level: f32,
    ess: f32,
    level_attack: f32,
    level_release: f32,
    ess_attack: f32,
    ess_release: f32,
}

impl Announcer {
    fn new() -> Self {
        Self {
            rumble: Biquad::pass(76.0, 0.707, true),
            body: Biquad::peak(170.0, 0.9, 2.6),
            boxiness: Biquad::peak(390.0, 1.05, -2.0),
            presence: Biquad::peak(2850.0, 0.85, 1.8),
            sibilance: Biquad::pass(5400.0, 0.707, true),
            level: 0.0,
            ess: 0.0,
            level_attack: coefficient(4.0),
            level_release: coefficient(115.0),
            ess_attack: coefficient(1.5),
            ess_release: coefficient(48.0),
        }
    }

    fn process(&mut self, frame: &mut [f32]) {
        for sample in frame {
            let mut voiced = self.presence.next(
                self.boxiness
                    .next(self.body.next(self.rumble.next(*sample))),
            );
            let bright = self.sibilance.next(voiced);
            self.level = smooth(
                self.level,
                voiced.abs(),
                self.level_attack,
                self.level_release,
            );
            self.ess = smooth(self.ess, bright.abs(), self.ess_attack, self.ess_release);
            let excess = self.ess - (0.028 + 0.36 * self.level);
            if excess > 0.0 {
                voiced -= bright * (0.44 * excess / (excess + 0.045));
            }
            const THRESHOLD: f32 = 0.120;
            const HALF_KNEE: f32 = 0.030;
            let above = self.level - (THRESHOLD - HALF_KNEE);
            let reduction = if above > 2.0 * HALF_KNEE {
                0.67 * (self.level - THRESHOLD)
            } else if above > 0.0 {
                (0.67 / (4.0 * HALF_KNEE)) * above * above
            } else {
                0.0
            };
            let amplitude = if reduction > 0.0 {
                1.0 - reduction / self.level
            } else {
                1.0
            };
            *sample = soft_ceiling(voiced * (1.57 * amplitude), 0.83, 0.98);
        }
        self.rumble.suppress_tiny();
        self.body.suppress_tiny();
        self.boxiness.suppress_tiny();
        self.presence.suppress_tiny();
        self.sibilance.suppress_tiny();
        self.level = silence_tiny(self.level);
        self.ess = silence_tiny(self.ess);
    }

    fn reset(&mut self) {
        self.rumble.reset();
        self.body.reset();
        self.boxiness.reset();
        self.presence.reset();
        self.sibilance.reset();
        self.level = 0.0;
        self.ess = 0.0;
    }
}

struct Headset {
    rumble: Biquad,
    body: Biquad,
    hollow: Biquad,
    presence: Biquad,
    treble: Biquad,
    level: f32,
    treble_memory: f32,
    level_attack: f32,
    level_release: f32,
}

impl Headset {
    fn new() -> Self {
        Self {
            rumble: Biquad::pass(110.0, 0.707, true),
            body: Biquad::peak(515.0, 0.78, 2.8),
            hollow: Biquad::peak(1550.0, 0.95, -1.8),
            presence: Biquad::peak(2980.0, 0.85, 2.7),
            treble: Biquad::pass(8800.0, 0.707, false),
            level: 0.0,
            treble_memory: 0.0,
            level_attack: coefficient(2.5),
            level_release: coefficient(85.0),
        }
    }

    fn process(&mut self, frame: &mut [f32]) {
        for sample in frame {
            let mut voiced = self
                .presence
                .next(self.hollow.next(self.body.next(self.rumble.next(*sample))));
            self.level = smooth(
                self.level,
                voiced.abs(),
                self.level_attack,
                self.level_release,
            );
            const THRESHOLD: f32 = 0.20;
            if self.level > THRESHOLD {
                voiced *= 0.56 + (0.44 * THRESHOLD) / self.level;
            }
            let driven = voiced * 1.14;
            let colored = soft_ceiling(driven, 0.25, 0.70);
            let filtered = self.treble.next(driven + 0.30 * (colored - driven));
            self.treble_memory += 0.44 * (filtered - self.treble_memory);
            let softened = filtered + 0.32 * (self.treble_memory - filtered);
            *sample = soft_ceiling(softened, 0.42, 0.64);
        }
        self.rumble.suppress_tiny();
        self.body.suppress_tiny();
        self.hollow.suppress_tiny();
        self.presence.suppress_tiny();
        self.treble.suppress_tiny();
        self.level = silence_tiny(self.level);
        self.treble_memory = silence_tiny(self.treble_memory);
    }

    fn reset(&mut self) {
        self.rumble.reset();
        self.body.reset();
        self.hollow.reset();
        self.presence.reset();
        self.treble.reset();
        self.level = 0.0;
        self.treble_memory = 0.0;
    }
}

struct Hall {
    early: Delay,
    comb_a: Comb,
    comb_b: Comb,
    comb_c: Comb,
    diffuser: Delay,
    wet_low: f32,
    bass: f32,
}

impl Hall {
    fn new() -> Self {
        Self {
            early: Delay::new(3025),
            comb_a: Comb::new(1327, 0.72),
            comb_b: Comb::new(1723, 0.70),
            comb_c: Comb::new(2153, 0.68),
            diffuser: Delay::new(337),
            wet_low: 0.0,
            bass: 0.0,
        }
    }

    fn process(&mut self, frame: &mut [f32]) {
        for dry in frame {
            let send = soft_ceiling(*dry, 0.76, 1.0);
            self.bass += 0.020 * (send - self.bass);
            self.wet_low += 0.48 * (send - self.bass - self.wet_low);
            let reflections = 0.116 * self.early.at(624) + 0.074 * self.early.at(1296)
                - 0.052 * self.early.at(2064)
                + 0.043 * self.early.at(3024);
            self.early.write(self.wet_low);
            let tail = 0.35 * self.comb_a.next(self.wet_low)
                + 0.33 * self.comb_b.next(self.wet_low)
                + 0.32 * self.comb_c.next(self.wet_low);
            let diffused = self.diffuser.oldest() - 0.54 * tail;
            self.diffuser.write(tail + 0.54 * diffused);
            *dry = soft_ceiling(0.90 * *dry + reflections + 0.123 * diffused, 0.83, 0.98);
        }
        self.wet_low = silence_tiny(self.wet_low);
        self.bass = silence_tiny(self.bass);
        self.comb_a.filtered = silence_tiny(self.comb_a.filtered);
        self.comb_b.filtered = silence_tiny(self.comb_b.filtered);
        self.comb_c.filtered = silence_tiny(self.comb_c.filtered);
    }

    fn reset(&mut self) {
        self.early.reset();
        self.comb_a.reset();
        self.comb_b.reset();
        self.comb_c.reset();
        self.diffuser.reset();
        self.wet_low = 0.0;
        self.bass = 0.0;
    }
}

struct Delay {
    buffer: Vec<f32>,
    cursor: usize,
}

impl Delay {
    fn new(length: usize) -> Self {
        Self {
            buffer: vec![0.0; length],
            cursor: 0,
        }
    }

    fn at(&self, offset: usize) -> f32 {
        self.buffer[if self.cursor >= offset {
            self.cursor - offset
        } else {
            self.cursor + self.buffer.len() - offset
        }]
    }

    fn oldest(&self) -> f32 {
        self.buffer[self.cursor]
    }

    fn write(&mut self, value: f32) {
        self.buffer[self.cursor] = silence_tiny(value);
        self.cursor += 1;
        if self.cursor == self.buffer.len() {
            self.cursor = 0;
        }
    }

    fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.cursor = 0;
    }
}

struct Comb {
    delay: Delay,
    feedback: f32,
    filtered: f32,
}

impl Comb {
    fn new(length: usize, feedback: f32) -> Self {
        Self {
            delay: Delay::new(length),
            feedback,
            filtered: 0.0,
        }
    }

    fn next(&mut self, sample: f32) -> f32 {
        let echo = self.delay.oldest();
        self.filtered += 0.35 * (echo - self.filtered);
        self.delay.write(sample + self.filtered * self.feedback);
        echo
    }

    fn reset(&mut self) {
        self.delay.reset();
        self.filtered = 0.0;
    }
}

struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn new(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn pass(hz: f64, q: f64, high: bool) -> Self {
        let angle = std::f64::consts::TAU * hz / f64::from(SAMPLE_RATE);
        let cosine = angle.cos();
        let alpha = angle.sin() / (2.0 * q);
        let sign = if high { 1.0 } else { -1.0 };
        let b = (1.0 + sign * cosine) / 2.0;
        Self::new(
            b,
            -sign * 2.0 * b,
            b,
            1.0 + alpha,
            -2.0 * cosine,
            1.0 - alpha,
        )
    }

    fn peak(hz: f64, q: f64, gain_db: f64) -> Self {
        let angle = std::f64::consts::TAU * hz / f64::from(SAMPLE_RATE);
        let alpha = angle.sin() / (2.0 * q);
        let middle = -2.0 * angle.cos();
        let amplitude = 10.0_f64.powf(gain_db / 40.0);
        Self::new(
            1.0 + alpha * amplitude,
            middle,
            1.0 - alpha * amplitude,
            1.0 + alpha / amplitude,
            middle,
            1.0 - alpha / amplitude,
        )
    }

    fn next(&mut self, sample: f32) -> f32 {
        let result = self.b0 * sample + self.z1;
        self.z1 = self.b1 * sample - self.a1 * result + self.z2;
        self.z2 = self.b2 * sample - self.a2 * result;
        result
    }

    fn suppress_tiny(&mut self) {
        self.z1 = silence_tiny(self.z1);
        self.z2 = silence_tiny(self.z2);
    }
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

pub(super) fn test_effects() -> Result<(), String> {
    let mut processor = PostProcessor::new(VoiceEffect::None);
    let mut frame = [0.6; FRAME_SIZE];
    processor.process(&mut frame, 2.0, VoiceEffect::None);
    if frame.iter().any(|value| *value != 1.0) {
        return Err("Gain path does not clip identically".into());
    }
    for effect in [
        VoiceEffect::Announcer,
        VoiceEffect::Headset2005,
        VoiceEffect::SmallHall,
    ] {
        let mut processor = PostProcessor::new(VoiceEffect::None);
        frame = [0.02; FRAME_SIZE];
        processor.process(&mut frame, 1.0, effect);
        if frame[0] != 0.02
            || frame == [0.02; FRAME_SIZE]
            || frame
                .iter()
                .any(|value| !value.is_finite() || value.abs() > 1.0)
        {
            return Err(format!(
                "{effect:?} did not crossfade to a finite processed block"
            ));
        }
    }
    let mut room = PostProcessor::new(VoiceEffect::SmallHall);
    frame = [0.0; FRAME_SIZE];
    frame[0] = 0.7;
    room.process(&mut frame, 1.0, VoiceEffect::SmallHall);
    frame.fill(0.0);
    room.process(&mut frame, 1.0, VoiceEffect::SmallHall);
    if frame.iter().all(|value| value.abs() < 1e-6) {
        return Err("Hall did not retain delayed reflections".into());
    }
    Ok(())
}
