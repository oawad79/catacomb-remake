//! PC-speaker sound effects decoded from the original `SOUNDS.CAT` into
//! `assets/audio/sounds.json`.
//!
//! The original plays a stream of 16-bit PIT divisors through the PC speaker.
//! Each word is held for one "sample" period (the header records how many
//! timer ticks a sample lasts), and `0` is silence while `0xFFFF` ends the
//! sound. We synthesise the same square waves with [`cpal`] instead of poking
//! the 8253 timer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

use crate::custom_sound;

/// 8253 input clock.
pub const PIT_CLOCK: f32 = 1_193_182.0;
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

pub const SOUND_COUNT: usize = 18;

impl Sfx {
    /// Stable index order, matching [`Sfx`] and `SOUNDS.CAT`.
    pub const ALL: [Sfx; SOUND_COUNT] = [
        Sfx::Blocked,
        Sfx::Item,
        Sfx::Treasure,
        Sfx::BigShot,
        Sfx::Shot,
        Sfx::TagWall,
        Sfx::TagMon,
        Sfx::TagPlayer,
        Sfx::KillMon,
        Sfx::KillPlayer,
        Sfx::OpenDoor,
        Sfx::Potion,
        Sfx::Spell,
        Sfx::NoItem,
        Sfx::NoName,
        Sfx::HighScore,
        Sfx::LevelDone,
        Sfx::FoundSound,
    ];

    /// Clamp a saved numeric sound id to a known effect.
    pub fn from_index(index: u8) -> Sfx {
        Sfx::ALL.get(index as usize).copied().unwrap_or(Sfx::TagMon)
    }

    /// Short label for the compact designer control.
    pub fn name(self) -> &'static str {
        match self {
            Sfx::Blocked => "BLOCK",
            Sfx::Item => "ITEM",
            Sfx::Treasure => "TREASURE",
            Sfx::BigShot => "BIG SHOT",
            Sfx::Shot => "SHOT",
            Sfx::TagWall => "WALL",
            Sfx::TagMon => "HIT MON",
            Sfx::TagPlayer => "HIT PLAYER",
            Sfx::KillMon => "KILL MON",
            Sfx::KillPlayer => "KILL PLAYER",
            Sfx::OpenDoor => "DOOR",
            Sfx::Potion => "POTION",
            Sfx::Spell => "SPELL",
            Sfx::NoItem => "NO ITEM",
            Sfx::NoName => "NO NAME",
            Sfx::HighScore => "HIGH SCORE",
            Sfx::LevelDone => "LEVEL DONE",
            Sfx::FoundSound => "FOUND",
        }
    }
}

/// One sound request from the simulation or the sound generator.
///
/// `Custom` is resolved from `assets/custom/sounds` by the monster's saved id;
/// `Raw` lets the generator preview an unsaved score without touching the
/// filesystem first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaySound {
    Builtin(Sfx),
    Custom(String),
    Raw {
        priority: u8,
        samples: u8,
        data: Vec<u16>,
    },
}

impl From<Sfx> for PlaySound {
    fn from(sfx: Sfx) -> Self {
        PlaySound::Builtin(sfx)
    }
}

#[derive(Clone)]
struct Sound {
    priority: u8,
    /// How many PIT divisors are consumed per second.
    tick_hz: f32,
    data: Vec<u16>,
}

impl Sound {
    fn new(priority: u8, samples: u8, data: Vec<u16>) -> Option<Arc<Sound>> {
        if data.is_empty() {
            return None;
        }
        Some(Arc::new(Sound {
            priority,
            tick_hz: TICK_HZ * samples.max(1) as f32,
            data,
        }))
    }
}

/// All 18 original effects plus the player-generated sounds loaded at start-up.
pub struct SoundBank {
    original: Vec<Arc<Sound>>,
    custom: Arc<Mutex<HashMap<String, Arc<Sound>>>>,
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

        let mut original = Vec::with_capacity(SOUND_COUNT);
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
            original.push(Sound::new(priority, samples, data)?);
        }
        Some(SoundBank {
            original,
            custom: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn reload_custom(&self) {
        if let Ok(mut custom) = self.custom.lock() {
            *custom = Self::custom_map();
        }
    }

    fn custom_map() -> HashMap<String, Arc<Sound>> {
        let mut custom = HashMap::new();
        for sound in custom_sound::load_all() {
            if let Some(data) = Sound::new(sound.priority, sound.samples, sound.data.clone()) {
                custom.insert(sound.id.to_ascii_uppercase(), data);
            }
        }
        custom
    }
}

/// Original effect data needed by the generator's editable score view.
pub fn original_sound_for_editor(index: usize) -> Option<(u8, u8, Vec<u16>)> {
    static BANK: OnceLock<SoundBank> = OnceLock::new();
    let bank = BANK.get_or_init(|| {
        SoundBank::from_json(include_bytes!("../assets/audio/sounds.json"))
            .expect("sounds.json parses")
    });
    let sound = bank.original.get(index)?;
    let samples = (sound.tick_hz / TICK_HZ).round().clamp(1.0, 255.0) as u8;
    Some((sound.priority, samples, sound.data.clone()))
}

struct Voice {
    sound: Arc<Sound>,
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
    pub fn play(&mut self, request: PlaySound) {
        let sound = match request {
            PlaySound::Builtin(sfx) => self.bank.original.get(sfx as usize).cloned(),
            PlaySound::Custom(id) => self
                .bank
                .custom
                .lock()
                .ok()
                .and_then(|custom| custom.get(&id.to_ascii_uppercase()).cloned()),
            PlaySound::Raw {
                priority,
                samples,
                data,
            } => Sound::new(priority, samples, data),
        };
        let Some(sound) = sound else {
            return;
        };
        if let Some(voice) = &self.voice {
            if sound.priority < voice.priority {
                return;
            }
        }
        let priority = sound.priority;
        self.voice = Some(Voice {
            sound,
            elapsed: 0.0,
            phase: 0.0,
            priority,
        });
    }

    fn next_sample(&mut self) -> f32 {
        let mut finished = false;
        let sample = {
            let Some(voice) = self.voice.as_mut() else {
                return 0.0;
            };
            let index = (voice.elapsed * voice.sound.tick_hz) as usize;
            if index >= voice.sound.data.len() || voice.sound.data[index] == u16::MAX {
                finished = true;
                0.0
            } else {
                let divisor = voice.sound.data[index];
                voice.elapsed += 1.0 / self.sample_rate;
                if divisor == 0 {
                    voice.phase = 0.0;
                    0.0
                } else {
                    let phase_step = (PIT_CLOCK / divisor as f32) / self.sample_rate;
                    voice.phase = (voice.phase + phase_step).fract();
                    if voice.phase < 0.5 {
                        AMPLITUDE
                    } else {
                        -AMPLITUDE
                    }
                }
            }
        };
        if finished {
            self.voice = None;
        }
        sample
    }
}

/// Owns the output stream and the shared mixer.
pub struct Audio {
    _stream: cpal::Stream,
    mixer: Arc<Mutex<Mixer>>,
    custom: Arc<Mutex<HashMap<String, Arc<Sound>>>>,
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
        bank.reload_custom();
        let custom = bank.custom.clone();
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
            custom,
        })
    }

    /// Re-read `assets/custom/sounds` after the generator saves or deletes a
    /// file, so monsters can immediately use the new id.
    pub fn reload_custom(&self) {
        if let Ok(mut custom) = self.custom.lock() {
            *custom = SoundBank::custom_map();
        }
    }

    pub fn play(&self, request: PlaySound) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.play(request);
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
        assert_eq!(bank.original.len(), SOUND_COUNT);
        for (i, sound) in bank.original.iter().enumerate() {
            assert!(!sound.data.is_empty(), "sound {i} has no data");
            assert!(sound.tick_hz > 0.0);
        }
        // `???????????` is an empty placeholder in the original table, and the
        // last sound is cut off by the end of the file, so not every record
        // ends with the 0xFFFF terminator.
        let terminated = bank
            .original
            .iter()
            .filter(|sound| sound.data.last() == Some(&u16::MAX))
            .count();
        assert!(terminated >= 16, "only {terminated} sounds terminated");
        assert_eq!(bank.original[Sfx::Shot as usize].priority, 100);
        assert_eq!(bank.original[Sfx::KillPlayer as usize].priority, 255);
    }

    #[test]
    fn sound_ids_round_trip_for_the_designer_selector() {
        for (index, sfx) in Sfx::ALL.into_iter().enumerate() {
            assert_eq!(sfx as usize, index);
            assert_eq!(Sfx::from_index(index as u8), sfx);
            assert!(!sfx.name().is_empty());
        }
        assert_eq!(Sfx::from_index(u8::MAX), Sfx::TagMon);
    }

    #[test]
    fn shot_renders_an_audible_wave() {
        let mut mixer = Mixer::new(Arc::new(bank()), 48_000.0);
        mixer.play(PlaySound::Builtin(Sfx::Shot));
        let peak = (0..4_800)
            .map(|_| mixer.next_sample().abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.1, "mixer produced silence, peak {peak}");
    }

    #[test]
    fn generated_sound_previews_without_a_file() {
        let mut mixer = Mixer::new(Arc::new(bank()), 48_000.0);
        let data = custom_sound::compile_score("A4:16").unwrap();
        mixer.play(PlaySound::Raw {
            priority: 200,
            samples: 1,
            data,
        });
        let peak = (0..1_200)
            .map(|_| mixer.next_sample().abs())
            .fold(0.0f32, f32::max);
        assert!(peak > 0.1, "generated score produced silence, peak {peak}");
    }

    #[test]
    fn lower_priority_does_not_interrupt() {
        let mut mixer = Mixer::new(Arc::new(bank()), 48_000.0);
        mixer.play(PlaySound::Builtin(Sfx::TagPlayer));
        let priority = mixer.voice.as_ref().unwrap().priority;
        mixer.play(PlaySound::Builtin(Sfx::Blocked));
        assert_eq!(mixer.voice.as_ref().unwrap().priority, priority);
        mixer.play(PlaySound::Builtin(Sfx::KillPlayer));
        assert_eq!(mixer.voice.as_ref().unwrap().priority, 255);
    }
}
