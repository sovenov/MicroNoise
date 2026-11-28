use crate::audio::{Mode, VoiceEffect};
use std::collections::HashSet;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    Russian,
    English,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtraVolumeOption {
    pub endpoint_id: String,
    pub name: String,
    pub enabled: bool,
    pub level: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VolumeOptions {
    pub enabled: bool,
    pub input_enabled: bool,
    pub output_enabled: bool,
    pub input_level: u8,
    pub output_level: u8,
    pub interval_seconds: u16,
    pub extra_inputs: Vec<ExtraVolumeOption>,
}

impl Default for VolumeOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            input_enabled: true,
            output_enabled: true,
            input_level: 100,
            output_level: 100,
            interval_seconds: 5,
            extra_inputs: Vec::new(),
        }
    }
}

pub struct Settings {
    pub language: Language,
    pub input_device_key: String,
    pub output_device_key: String,
    pub monitor_device_key: String,
    pub gain_db: f64,
    pub mode: Mode,
    pub voice_effect: VoiceEffect,
    pub power_on: bool,
    pub monitor_enabled: bool,
    pub volume: VolumeOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: Language::Russian,
            input_device_key: String::new(),
            output_device_key: String::new(),
            monitor_device_key: String::new(),
            gain_db: 0.0,
            mode: Mode::Light,
            voice_effect: VoiceEffect::None,
            power_on: true,
            monitor_enabled: false,
            volume: VolumeOptions::default(),
        }
    }
}

const LIMIT: usize = 256 * 1024;

impl Settings {
    pub fn load() -> Self {
        settings_path()
            .and_then(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&settings_path()?)
    }

    fn load_from(path: &Path) -> io::Result<Self> {
        let mut text = String::new();
        File::open(path)?
            .take(LIMIT as u64 + 1)
            .read_to_string(&mut text)?;
        if text.len() > LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Settings exceed size limit",
            ));
        }
        Ok(Self::decode(&text))
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid settings directory"))?;
        fs::create_dir_all(directory)?;
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let suffix = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let temporary = directory.join(format!("settings.{}.{suffix}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)?;
        let result = file
            .write_all(self.encode().as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let result = result.and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    fn decode(text: &str) -> Self {
        let mut result = Self::default();
        let mut endpoints = HashSet::new();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "language" => {
                    result.language = if value == "en" {
                        Language::English
                    } else {
                        Language::Russian
                    }
                }
                "input_device" => result.input_device_key = setting_string(value, 2048),
                "output_device" => result.output_device_key = setting_string(value, 2048),
                "monitor_device" => result.monitor_device_key = setting_string(value, 2048),
                "gain_db" => {
                    if let Ok(gain) = value.parse::<f64>() {
                        if gain.is_finite() {
                            result.gain_db = gain.clamp(0.0, 30.0);
                        }
                    }
                }
                "mode" => {
                    result.mode = if value == "strong" {
                        Mode::Strong
                    } else {
                        Mode::Light
                    }
                }
                "voice_effect" => {
                    result.voice_effect = match value {
                        "announcer" => VoiceEffect::Announcer,
                        "headset" => VoiceEffect::Headset2005,
                        "hall" => VoiceEffect::SmallHall,
                        _ => VoiceEffect::None,
                    }
                }
                "power" => parse_bool(value, &mut result.power_on),
                "monitor" => parse_bool(value, &mut result.monitor_enabled),
                "volume_lock" => parse_bool(value, &mut result.volume.enabled),
                "volume_input" => parse_bool(value, &mut result.volume.input_enabled),
                "volume_output" => parse_bool(value, &mut result.volume.output_enabled),
                "volume_input_level" => {
                    result.volume.input_level = parse_level(value, result.volume.input_level)
                }
                "volume_output_level" => {
                    result.volume.output_level = parse_level(value, result.volume.output_level)
                }
                "volume_interval" => {
                    if let Ok(interval) = value.parse::<i32>() {
                        result.volume.interval_seconds = interval.clamp(1, 300) as u16;
                    }
                }
                "volume_extra" if result.volume.extra_inputs.len() < 64 => {
                    let parts: Vec<&str> = value.splitn(4, '\t').collect();
                    if let [enabled, level, id, name] = parts.as_slice() {
                        let endpoint_id = setting_string(id, 512);
                        if !endpoint_id.is_empty()
                            && endpoints.insert(endpoint_id.to_ascii_lowercase())
                        {
                            result.volume.extra_inputs.push(ExtraVolumeOption {
                                endpoint_id,
                                name: setting_string(name, 512),
                                enabled: *enabled == "true",
                                level: parse_level(level, 100),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        result
    }

    fn encode(&self) -> String {
        use std::fmt::Write as _;
        let mut value = String::from("# MicroNoise Rust settings\n");
        let language = if self.language == Language::English {
            "en"
        } else {
            "ru"
        };
        let mode = match self.mode {
            Mode::Light => "light",
            Mode::Strong => "strong",
        };
        let effect = match self.voice_effect {
            VoiceEffect::None => "none",
            VoiceEffect::Announcer => "announcer",
            VoiceEffect::Headset2005 => "headset",
            VoiceEffect::SmallHall => "hall",
        };
        let _ = writeln!(
            value,
            "language={language}\nmode={mode}\nvoice_effect={effect}"
        );
        let _ = writeln!(value, "input_device={}", escape(&self.input_device_key));
        let _ = writeln!(value, "output_device={}", escape(&self.output_device_key));
        let _ = writeln!(value, "monitor_device={}", escape(&self.monitor_device_key));
        let _ = writeln!(
            value,
            "gain_db={}\npower={}\nmonitor={}",
            self.gain_db, self.power_on, self.monitor_enabled
        );
        let _ = writeln!(
            value,
            "volume_lock={}\nvolume_input={}\nvolume_output={}",
            self.volume.enabled, self.volume.input_enabled, self.volume.output_enabled
        );
        let _ = writeln!(
            value,
            "volume_input_level={}\nvolume_output_level={}\nvolume_interval={}",
            self.volume.input_level, self.volume.output_level, self.volume.interval_seconds
        );
        for extra in self.volume.extra_inputs.iter().take(64) {
            let _ = writeln!(
                value,
                "volume_extra={}\t{}\t{}\t{}",
                extra.enabled,
                extra.level,
                escape(&extra.endpoint_id),
                escape(&extra.name)
            );
        }
        value
    }
}

fn settings_path() -> io::Result<PathBuf> {
    let roaming = env::var_os("APPDATA")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env::var_os("USERPROFILE")
                .filter(|path| !path.is_empty())
                .map(|path| PathBuf::from(path).join("AppData").join("Roaming"))
        });
    Ok(roaming
        .ok_or_else(|| io::Error::other("Cannot locate the user's roaming settings directory"))?
        .join("MicroNoise-Rust")
        .join("settings.ini"))
}

fn parse_bool(value: &str, into: &mut bool) {
    if let Ok(value) = value.parse() {
        *into = value;
    }
}

fn parse_level(value: &str, default: u8) -> u8 {
    value
        .parse::<i32>()
        .map(|level| level.clamp(0, 100) as u8)
        .unwrap_or(default)
}

fn escape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '%' => result.push_str("%25"),
            '\t' => result.push_str("%09"),
            '\r' => result.push_str("%0D"),
            '\n' => result.push_str("%0A"),
            other => result.push(other),
        }
    }
    result
}

fn setting_string(value: &str, max_chars: usize) -> String {
    let mut bytes = Vec::with_capacity(value.len());
    let mut input = value.as_bytes();
    while !input.is_empty() {
        let escaped = match input.get(..3) {
            Some(b"%25") => Some(b'%'),
            Some(b"%09") => Some(b'\t'),
            Some(b"%0D") => Some(b'\r'),
            Some(b"%0A") => Some(b'\n'),
            _ => None,
        };
        if let Some(ch) = escaped {
            bytes.push(ch);
            input = &input[3..];
        } else {
            bytes.push(input[0]);
            input = &input[1..];
        }
    }
    let value = String::from_utf8(bytes).unwrap_or_default();
    if value.trim().is_empty() || value.contains('\0') || value.chars().count() > max_chars {
        String::new()
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn round_trip_preserves_unicode_and_preset() {
        let raw = "language=en\nmode=strong\nvoice_effect=headset\ninput_device=Микрофон%0A%2525\nvolume_extra=true\t35\tid\tКабель%09А\n";
        let decoded = Settings::decode(raw);
        let copied = Settings::decode(&decoded.encode());
        assert_eq!(copied.language, Language::English);
        assert!(matches!(copied.mode, Mode::Strong));
        assert!(matches!(copied.voice_effect, VoiceEffect::Headset2005));
        assert_eq!(copied.input_device_key, "Микрофон\n%25");
        assert_eq!(copied.volume.extra_inputs[0].name, "Кабель\tА");
        assert_eq!(copied.volume, decoded.volume);
    }

    #[test]
    fn bounds_values_and_skips_duplicate_endpoints() {
        let decoded = Settings::decode("gain_db=NaN\nvolume_interval=900\nvolume_input_level=-1\nvolume_output_level=130\nvolume_lock=?\nvolume_extra=true\t20\tA\tOne\nvolume_extra=true\t100\ta\tTwo\n");
        assert_eq!(decoded.gain_db, 0.0);
        assert_eq!(decoded.volume.interval_seconds, 300);
        assert_eq!(decoded.volume.input_level, 0);
        assert_eq!(decoded.volume.output_level, 100);
        assert!(!decoded.volume.enabled);
        assert_eq!(decoded.volume.extra_inputs.len(), 1);
    }

    #[test]
    fn replaces_settings_and_leaves_no_staging_file() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = env::temp_dir().join(format!(
            "micronoise-rust-settings-{}-{stamp}",
            std::process::id()
        ));
        let file = directory.join("settings.ini");
        let mut source = Settings::default();
        source.gain_db = 17.25;
        source.save_to(&file).unwrap();
        assert_eq!(Settings::load_from(&file).unwrap().gain_db, 17.25);
        source.gain_db = 0.5;
        source.save_to(&file).unwrap();
        assert_eq!(Settings::load_from(&file).unwrap().gain_db, 0.5);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
