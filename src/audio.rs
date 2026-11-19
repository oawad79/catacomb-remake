//! PC-speaker sound effects decoded from the original `SOUNDS.CAT` into
//! `assets/audio/sounds.json`.
//!
//! The original plays a stream of 16-bit PIT divisors through the PC speaker.
//! Each word is held for one "sample" period (the header records how many
//! timer ticks a sample lasts), and `0` is silence while `0xFFFF` ends the
//! sound. We synthesise the same square waves with [`cpal`] instead of poking
//! the 8253 timer.

use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

/// 8253 input clock.
const PIT_CLOCK: f32 = 1_193_182.0;
/// The original timer tick rate (`0x10000` counts of the PIT).
const TICK_HZ: f32 = PIT_CLOCK / 65_536.0;
/// Peak amplitude of the generated square wave. PC speakers are loud and
/// harsh; this keeps the effects present without drowning the room.
const AMPLITUDE: f32 = 0.20;

/// Sound identifiers, in the same order as the records in `SOUNDS.CAT` and
/// `SOUNDS.H` (blocked is 1 in the C source, so this table starts one lower).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Sfx {
    Blocked = 0,
    Item = 1,
    Treasure = 2,
    BigShot = 3,
    Shot = 4,
    TagWall = 5,
    TagMon = 6,
    TagPlayer = 7,
    KillMon = 8,
    KillPlayer = 9,
    OpenDoor = 10,
    Potion = 11,
    Spell = 12,
    NoItem = 13,
    NoName = 14,
    HighScore = 15,
    LevelDone = 16,
    FoundSound = 17,
}

const SOUND_COUNT: usize = 18;

struct Sound {
    priority: u8,
    /// How many PIT divisors are consumed per second.
    tick_hz: f32,
    data: Vec<u16>,
}

/// All 18 effects from `assets/audio/sounds.json`.
pub struct SoundBank {
    sounds: Vec<Sound>,
}

impl SoundBank {
    /// Load the decoded `assets/audio/sounds.json` asset produced by
    /// `tools/export_sounds.py`. The JSON holds the same priorities, sample
    /// periods and PIT divisor streams as the original SPK container.
    pub fn from_json(bytes: &[u8]) -> Option<SoundBank> {
        let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        if json.get("version")?.as_u64()? != 1
            || json.get("count")?.as_u64()? != SOUND_COUNT as u64
            || json.get("title")?.as_str()? != "SOUNDS"
        {
            return None;
        }
        let records = json.get("sounds")?.as_array()?;
        if records.len() != SOUND_COUNT {
            return None;
        }

        let mut sounds = Vec::with_capacity(SOUND_COUNT);
        for (i, record) in records.iter().enumerate() {
            if record.get("id")?.as_u64()? != i as u64 {
                return None;
            }
            let priority = record
                .get("priority")?
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())?;
            let samples = record
                .get("samples")?
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())?
                .max(1);
            let values = record.get("data")?.as_array()?;
            if values.is_empty() {
                return None;
            }
            let mut data = Vec::with_capacity(values.len());
            for value in values {
                data.push(value.as_u64().and_then(|n| u16::try_from(n).ok())?);
            }
            sounds.push(Sound {
                priority,
                tick_hz: TICK_HZ * samples as f32,
                data,
            });
        }
        Some(SoundBank { sounds })
    }
}

struct Voice {
    sound: usize,
    elapsed: f32,
    phase: f32,
    priority: u8,
}

/// Mixes one PC-speaker voice at the output device's sample rate.
pub struct Mixer {
    bank: Arc<SoundBank>,
    sample_rate: f32,
    voice: Option<Voice>,
}

impl Mixer {
    pub fn new(bank: Arc<SoundBank>, sample_rate: f32) -> Mixer {
        Mixer {
            bank,
            sample_rate,
            voice: None,
        }
    }

    /// Same rule as the original `PlaySound`: a sound with lower priority than
    /// the one already playing is ignored.
    pub fn play(&mut self, sfx: Sfx) {
        let index = sfx as usize;
        let Some(sound) = self.bank.sounds.get(index) else {
            return;
        };
        if let Some(voice) = &self.voice {
            if sound.priority < voice.priority {
                return;
            }
        }
        self.voice = Some(Voice {
            sound: index,
            elapsed: 0.0,
            phase: 0.0,
            priority: sound.priority,
        });
    }

    fn next_sample(&mut self) -> f32 {
        let Some(voice) = self.voice.as_mut() else {
            return 0.0;
        };
        let sound = &self.bank.sounds[voice.sound];
        let index = (voice.elapsed * sound.tick_hz) as usize;
        if index >= sound.data.len() {
            self.voice = None;
            return 0.0;
        }
        let divisor = sound.data[index];
        if divisor == u16::MAX {
            self.voice = None;
            return 0.0;
        }
        voice.elapsed += 1.0 / self.sample_rate;
        if divisor == 0 {
            voice.phase = 0.0;
            return 0.0;
        }
        let phase_step = (PIT_CLOCK / divisor as f32) / self.sample_rate;
        voice.phase = (voice.phase + phase_step).fract();
        if voice.phase < 0.5 {
            AMPLITUDE
        } else {
            -AMPLITUDE
        }
    }
}

/// Owns the output stream and the shared mixer.
pub struct Audio {
    _stream: cpal::Stream,
    mixer: Arc<Mutex<Mixer>>,
}

impl Audio {
    /// Opens the default output device. Returns `None` (and logs why) when
    /// there is no usable device, so the game still runs silently.
    pub fn new() -> Option<Audio> {
        if std::env::var_os("CATACOMB_MUTE").is_some() {
            return None;
        }
        let bank = Arc::new(SoundBank::from_json(include_bytes!(
            "../assets/audio/sounds.json"
        ))?);
        let host = cpal::default_host();
        let device = match host.default_output_device() {
            Some(device) => device,
            None => {
                eprintln!("catacomb: no audio output device, running silent");
                return None;
            }
        };
        let name = device
            .description()
            .map(|description| description.name().to_string())
            .unwrap_or_else(|_| "default output".into());
        let supported = match device.default_output_config() {
            Ok(config) => config,
            Err(err) => {
                eprintln!("catacomb: audio device has no default format: {err}");
                return None;
            }
        };
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let channels = config.channels as usize;
        let sample_rate = config.sample_rate as f32;
        let mixer = Arc::new(Mutex::new(Mixer::new(bank, sample_rate)));

        let stream = match format {
            SampleFormat::F32 => build_stream::<f32>(&device, &config, channels, mixer.clone()),
            SampleFormat::I16 => build_stream::<i16>(&device, &config, channels, mixer.clone()),
            SampleFormat::U16 => build_stream::<u16>(&device, &config, channels, mixer.clone()),
            other => {
                eprintln!("catacomb: unsupported audio sample format {other:?}");
                return None;
            }
        };
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                eprintln!("catacomb: could not open audio stream: {err}");
                return None;
            }
        };
        if let Err(err) = stream.play() {
            eprintln!("catacomb: could not start audio stream: {err}");
            return None;
        }
        println!(
            "catacomb: audio on \"{}\" ({:.0} Hz, {channels} ch)",
            name.trim(),
            sample_rate
        );
        Some(Audio {
            _stream: stream,
            mixer,
        })
    }

    pub fn play(&self, sfx: Sfx) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.play(sfx);
        }
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    mixer: Arc<Mutex<Mixer>>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32>,
{
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut mixer = match mixer.lock() {
                Ok(mixer) => mixer,
                Err(poisoned) => poisoned.into_inner(),
            };
            for frame in data.chunks_mut(channels) {
                let sample = mixer.next_sample();
                for out in frame.iter_mut() {
                    *out = T::from_sample(sample);
                }
            }
        },
        move |err| eprintln!("catacomb: audio stream error: {err}"),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank() -> SoundBank {
        SoundBank::from_json(include_bytes!("../assets/audio/sounds.json"))
            .expect("sounds.json parses")
    }

    #[test]
    fn all_original_sounds_decode() {
        let bank = bank();
        assert_eq!(bank.sounds.len(), SOUND_COUNT);
        for (i, sound) in bank.sounds.iter().enumerate() {
            assert!(!sound.data.is_empty(), "sound {i} has no data");
            assert!(sound.tick_hz > 0.0);
        }
        // `???????????` is an empty placeholder in the original table, and the
        // last sound is cut off by the end of the file, so not every record
        // ends with the 0xFFFF terminator.
        let terminated = bank
            .sounds
            .iter()
            .filter(|sound| sound.data.last() == Some(&u16::MAX))
            .count();
        assert!(terminated >= 16, "only {terminated} sounds terminated");
        assert_eq!(bank.sounds[Sfx::Shot as usize].priority, 100);
        assert_eq!(bank.sounds[Sfx::KillPlayer as usize].priority, 255);
    }

    #[test]
    fn shot_renders_an_audible_wave() {
        let mut mixer = Mixer::new(Arc::new(bank()), 48_000.0);
        mixer.play(Sfx::Shot);
        let peak = (0..4_800)
            .map(|_| mixer.next_sample().abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.1, "mixer produced silence, peak {peak}");
    }

    #[test]
    fn lower_priority_does_not_interrupt() {
        let mut mixer = Mixer::new(Arc::new(bank()), 48_000.0);
        mixer.play(Sfx::TagPlayer);
        mixer.play(Sfx::Blocked);
        assert_eq!(
            mixer.voice.as_ref().map(|v| v.sound),
            Some(Sfx::TagPlayer as usize)
        );
        mixer.play(Sfx::KillPlayer);
        assert_eq!(
            mixer.voice.as_ref().map(|v| v.sound),
            Some(Sfx::KillPlayer as usize)
        );
    }
}
