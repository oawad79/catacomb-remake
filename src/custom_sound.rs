//! Player-generated PC-speaker sounds.
//!
//! The original game plays a stream of 16-bit 8253 timer divisors. A divisor of
//! `0` is one tick of silence and `65535` ends the effect. These files keep that
//! exact representation, with a short note-list "score" stored alongside it so
//! the generator can reload a sound into editable form.
//!
//! Example score: `A4:4, -:2, C#5:8, 1804:2`
//!
//! Notes are converted with `divisor = 1_193_182 / frequency`, so the generated
//! data sounds like the PC speaker rather than a sampled WAV.

use std::path::{Path, PathBuf};

const PIT_CLOCK: f32 = 1_193_182.0;
const A4_HZ: f32 = 440.0;
const MAX_STEPS: usize = 512;
const MAX_DURATION: usize = 64;
const MAX_FILES: usize = 64;

pub const FORMAT_VERSION: u64 = 1;
pub const DEFAULT_PRIORITY: u8 = 128;
pub const DEFAULT_SAMPLES: u8 = 1;
pub const MIN_SAMPLES: u8 = 1;
pub const MAX_SAMPLES: u8 = 8;
/// Placeholder score shown when the generator opens with a blank draft.
pub const DEFAULT_SCORE: &str = "A4:4, -:2, C5:8";

#[derive(Clone, Copy, Debug)]
pub struct SoundPreset {
    pub name: &'static str,
    /// Short description shown in the friendly generator.
    pub hint: &'static str,
    pub score: &'static str,
    pub priority: u8,
    pub samples: u8,
}

/// Built-in templates. "DOOM-STYLE" entries are PC-speaker approximations
/// inspired by classic FPS effects; they are not original Doom audio assets.
pub const PRESETS: &[SoundPreset] = &[
    SoundPreset {
        name: "PICKUP",
        hint: "SHORT HAPPY CHIME",
        score: "C5:2, E5:2, G5:3, C6:4",
        priority: 128,
        samples: 1,
    },
    SoundPreset {
        name: "POWERUP",
        hint: "RISING REWARD",
        score: "C4:2, E4:2, G4:2, C5:2, E5:2, G5:4",
        priority: 140,
        samples: 1,
    },
    SoundPreset {
        name: "LASER",
        hint: "FAST DOWN SWEEP",
        score: "C7:1, B6:1, A6:1, G6:1, F6:1, E6:1, D6:2, C6:3",
        priority: 150,
        samples: 1,
    },
    SoundPreset {
        name: "HIT",
        hint: "SHORT PUNCH",
        score: "G3:1, C3:1, F2:2, -:1",
        priority: 160,
        samples: 1,
    },
    SoundPreset {
        name: "EXPLOSION",
        hint: "LOW RUMBLE",
        score: "C2:2, D#2:2, G1:2, A#1:2, C2:3, G1:4, -:2",
        priority: 180,
        samples: 2,
    },
    SoundPreset {
        name: "ALERT",
        hint: "TWO-TONE WARNING",
        score: "A5:2, -:1, A5:2, -:1, E6:4",
        priority: 170,
        samples: 1,
    },
    SoundPreset {
        name: "DOOR",
        hint: "MECHANICAL SLIDE",
        score: "D2:2, F2:2, A2:2, C3:2, A2:2, F2:2, D2:3",
        priority: 120,
        samples: 2,
    },
    SoundPreset {
        name: "MONSTER",
        hint: "LOW GROWL",
        score: "D2:2, F2:1, D2:2, A#1:2, G1:4",
        priority: 150,
        samples: 2,
    },
    SoundPreset {
        name: "DOOM-STYLE SHOT",
        hint: "INSPIRED PC SPEAKER, NOT DOOM AUDIO",
        score: "C6:1, G5:1, D4:1, G2:2, C2:3, -:1",
        priority: 190,
        samples: 1,
    },
    SoundPreset {
        name: "DOOM-STYLE DOOR",
        hint: "INSPIRED PC SPEAKER, NOT DOOM AUDIO",
        score: "A1:2, C2:2, D2:2, F2:3, D2:2, C2:2, A1:4",
        priority: 130,
        samples: 2,
    },
    SoundPreset {
        name: "DOOM-STYLE IMP",
        hint: "INSPIRED PC SPEAKER, NOT DOOM AUDIO",
        score: "E3:1, G3:1, C4:2, A#2:1, G2:2, D2:3, -:1",
        priority: 170,
        samples: 2,
    },
    SoundPreset {
        name: "DOOM-STYLE PICKUP",
        hint: "INSPIRED PC SPEAKER, NOT DOOM AUDIO",
        score: "G4:1, C5:1, E5:1, G5:2, C6:3",
        priority: 140,
        samples: 1,
    },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSoundFile {
    /// Stable uppercase file stem. This is what a monster stores in its JSON.
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub priority: u8,
    pub samples: u8,
    pub score: String,
    /// Divisor stream, normally ending in `u16::MAX`.
    pub data: Vec<u16>,
}

impl CustomSoundFile {
    fn from_value(path: PathBuf, value: &serde_json::Value) -> Result<CustomSoundFile, String> {
        if value.get("version").and_then(serde_json::Value::as_u64) != Some(FORMAT_VERSION) {
            return Err("unsupported custom sound version".to_string());
        }
        let title = value
            .get("title")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("SOUND")
            .to_string();
        let priority = value
            .get("priority")
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(DEFAULT_PRIORITY);
        let samples = value
            .get("samples")
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(DEFAULT_SAMPLES)
            .clamp(MIN_SAMPLES, MAX_SAMPLES);
        let score = value
            .get("score")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let values = value
            .get("data")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "custom sound has no data".to_string())?;
        if values.is_empty() || values.len() > MAX_STEPS + 1 {
            return Err("custom sound data has an invalid length".to_string());
        }
        let mut data = Vec::with_capacity(values.len());
        for value in values {
            data.push(
                value
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .ok_or_else(|| "custom sound data must be 16-bit integers".to_string())?,
            );
        }
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("SOUND")
            .to_ascii_uppercase();
        Ok(CustomSoundFile {
            id,
            path,
            title,
            priority,
            samples,
            score,
            data,
        })
    }

    pub fn from_json(path: PathBuf, bytes: &[u8]) -> Result<CustomSoundFile, String> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid sound JSON: {e}"))?;
        Self::from_value(path, &value)
    }

    fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "version": FORMAT_VERSION,
            "title": self.title,
            "priority": self.priority,
            "samples": self.samples,
            "score": self.score,
            "data": self.data,
        })
    }
}

fn sound_dir() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_default()
        .join("assets")
        .join("custom")
        .join("sounds")
}

/// Every valid saved sound, sorted by file name so generator list indices are
/// stable for the lifetime of a screen.
pub fn load_all() -> Vec<CustomSoundFile> {
    let Ok(entries) = std::fs::read_dir(sound_dir()) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .take(MAX_FILES)
        .filter_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            CustomSoundFile::from_json(path, &bytes).ok()
        })
        .collect()
}

pub fn clean_id(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    if clean.is_empty() {
        "SOUND".to_string()
    } else {
        clean
    }
}

/// Save a newly generated sound without overwriting anything already on disk.
pub fn save_custom_sound(sound: &CustomSoundFile) -> Result<CustomSoundFile, String> {
    let dir = sound_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    let base = clean_id(&sound.title);
    let mut path = dir.join(format!("{base}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.json"));
        n += 1;
    }
    let mut saved = sound.clone();
    saved.path = path.clone();
    saved.id = clean_id(path.file_stem().and_then(|s| s.to_str()).unwrap_or(&base));
    let json = serde_json::to_string_pretty(&saved.to_value())
        .map_err(|e| format!("failed to encode sound: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(saved)
}

/// Delete one exact saved-sound file. The parent check keeps a stale list index
/// from ever removing anything outside `assets/custom/sounds`.
pub fn delete_custom_sound_path(path: &Path) -> Result<String, String> {
    if path.parent() != Some(sound_dir().as_path()) {
        return Err("refusing to delete outside the custom sound folder".to_string());
    }
    let bytes =
        std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let sound = CustomSoundFile::from_json(path.to_path_buf(), &bytes)?;
    std::fs::remove_file(path).map_err(|e| format!("failed to delete {}: {e}", path.display()))?;
    Ok(sound.title)
}

/// Convert a note name to the PIT divisor that produces its equal-tempered
/// frequency. `-`, `R`, and `REST` are silence; a raw number is a divisor.
pub fn note_to_divisor(note: &str) -> Option<u16> {
    let token = note.trim();
    if token.is_empty() {
        return None;
    }
    let upper = token.to_ascii_uppercase();
    if upper == "-" || upper == "R" || upper == "REST" {
        return Some(0);
    }
    if let Ok(divisor) = upper.parse::<u16>() {
        return (divisor != u16::MAX).then_some(divisor);
    }

    let bytes = upper.as_bytes();
    let semitone = match bytes[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return None,
    };
    let mut index = 1;
    let mut pitch = semitone;
    if index < bytes.len() && (bytes[index] == b'#' || bytes[index] == b'B') {
        pitch += if bytes[index] == b'#' { 1 } else { -1 };
        index += 1;
    }
    let octave = upper.get(index..)?.parse::<i32>().ok()?;
    let midi = (octave + 1) * 12 + pitch;
    if !(24..=108).contains(&midi) {
        return None;
    }
    let frequency = A4_HZ * 2.0f32.powf((midi - 69) as f32 / 12.0);
    Some((PIT_CLOCK / frequency).round().clamp(1.0, 65534.0) as u16)
}

/// Turn the editable note list into a PIT divisor stream with an end marker.
pub fn compile_score(score: &str) -> Result<Vec<u16>, String> {
    let mut data = Vec::new();
    for token in score.split(|c: char| c == ',' || c.is_whitespace()) {
        if token.is_empty() {
            continue;
        }
        let (note, duration) = match token.split_once(':') {
            Some((note, count)) => {
                let count = count
                    .parse::<usize>()
                    .map_err(|_| format!("bad duration in '{token}'"))?
                    .clamp(1, MAX_DURATION);
                (note, count)
            }
            None => (token, 1),
        };
        let divisor =
            note_to_divisor(note).ok_or_else(|| format!("unknown note or divisor '{note}'"))?;
        if data.len() + duration > MAX_STEPS {
            return Err(format!("sound is limited to {MAX_STEPS} steps"));
        }
        data.extend(std::iter::repeat_n(divisor, duration));
    }
    if data.is_empty() {
        return Err("enter at least one note".to_string());
    }
    data.push(u16::MAX);
    Ok(data)
}

fn transpose_note(note: &str, semitones: i8) -> String {
    let token = note.trim().to_ascii_uppercase();
    if token == "-" || token == "R" || token == "REST" {
        return "-".to_string();
    }
    if token.parse::<u16>().is_ok() {
        if let Ok(divisor) = token.parse::<i32>() {
            let shifted = (divisor as f32 / 2.0f32.powf(semitones as f32 / 12.0))
                .round()
                .clamp(1.0, 65534.0) as u16;
            return shifted.to_string();
        }
        return token;
    }
    let bytes = token.as_bytes();
    let Some((&head, tail)) = bytes.split_first() else {
        return note.to_string();
    };
    let base = match head {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => return note.to_string(),
    };
    let mut index = 0usize;
    let mut pitch = base;
    if let Some(&acc) = tail.get(index) {
        if acc == b'#' || acc == b'B' {
            pitch += if acc == b'#' { 1 } else { -1 };
            index += 1;
        }
    }
    let octave_str = &token[1 + index..];
    let Ok(octave) = octave_str.parse::<i32>() else {
        return note.to_string();
    };
    let midi = ((octave + 1) * 12 + pitch + semitones as i32).clamp(24, 108);
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(midi.rem_euclid(12)) as usize], midi / 12 - 1)
}

/// Build a friendly preset score, transposed and stretched for the simple UI.
pub fn preset_score(preset: &SoundPreset, pitch: i8, length: u8) -> String {
    let length = length.clamp(1, 8) as usize;
    let mut out = Vec::new();
    for token in preset.score.split(|c: char| c == ',' || c.is_whitespace()) {
        if token.is_empty() {
            continue;
        }
        let (note, duration) = match token.split_once(':') {
            Some((note, count)) => (
                note,
                count.parse::<usize>().unwrap_or(1).clamp(1, MAX_DURATION),
            ),
            None => (token, 1),
        };
        let note = transpose_note(note, pitch);
        let duration = (duration * length).clamp(1, MAX_DURATION);
        if duration == 1 {
            out.push(note);
        } else {
            out.push(format!("{note}:{duration}"));
        }
    }
    out.join(", ")
}

fn divisor_note(divisor: u16) -> String {
    if divisor == 0 {
        return "-".to_string();
    }
    let frequency = PIT_CLOCK / divisor as f32;
    let midi = (69.0 + 12.0 * (frequency / A4_HZ).log2()).round() as i32;
    if !(24..=108).contains(&midi) {
        return divisor.to_string();
    }
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!("{}{}", NAMES[(midi.rem_euclid(12)) as usize], midi / 12 - 1)
}

/// Import an MP3 file and convert it into a PC-speaker-style monophonic sound.
/// The audio is downmixed, windowed, and pitch-detected into PIT divisors.
pub fn import_audio_file(path: &Path) -> Result<CustomSoundFile, String> {
    let (sample_rate, mono) = decode_audio_mono(path)?;
    let (priority, samples, data) = audio_to_divisors(&mono, sample_rate);
    let score = score_from_data(&data);
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_uppercase())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "IMPORTED".to_string());
    Ok(CustomSoundFile {
        id: clean_id(&title),
        path: PathBuf::new(),
        title,
        priority,
        samples,
        score,
        data,
    })
}

fn decode_audio_mono(path: &Path) -> Result<(u32, Vec<f32>), String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file =
        std::fs::File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("failed to read audio {}: {e}", path.display()))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| "audio file has no tracks".to_string())?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| "audio sample rate unknown".to_string())?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("unsupported audio codec: {e}"))?;
    let mut mono = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("failed to decode audio: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(format!("failed to decode audio: {e}")),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut sample_buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sample_buf.copy_interleaved_ref(decoded);
        let samples = sample_buf.samples();
        for frame in samples.chunks(channels) {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / channels as f32);
        }
        if mono.len() > sample_rate as usize * 30 {
            mono.truncate(sample_rate as usize * 30);
            break;
        }
    }
    if mono.is_empty() {
        return Err("audio file contained no samples".to_string());
    }
    Ok((sample_rate, mono))
}

fn audio_to_divisors(mono: &[f32], sample_rate: u32) -> (u8, u8, Vec<u16>) {
    let samples_per_tick = 1u8;
    let tick_hz = (PIT_CLOCK / 65_536.0) * samples_per_tick as f32;
    let window = ((sample_rate as f32 / tick_hz).round() as usize).clamp(80, 8_000);
    let hop = window;

    // Normalize to a consistent amplitude for analysis.
    let peak = mono
        .iter()
        .copied()
        .map(f32::abs)
        .fold(0.0f32, f32::max)
        .max(1e-6);
    let normalized: Vec<f32> = mono.iter().map(|s| (s / peak).clamp(-1.0, 1.0)).collect();

    let mut rms_values = Vec::new();
    let mut pos = 0usize;
    while pos < normalized.len() {
        let end = (pos + window).min(normalized.len());
        let chunk = &normalized[pos..end];
        let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len().max(1) as f32).sqrt();
        rms_values.push(rms);
        if end == normalized.len() {
            break;
        }
        pos += hop;
    }
    let max_rms = rms_values.iter().copied().fold(0.0f32, f32::max);
    let silence_rms = (max_rms * 0.10).max(0.015);

    let mut raw: Vec<u16> = Vec::new();
    pos = 0usize;
    while pos < normalized.len() && raw.len() < MAX_STEPS {
        let end = (pos + window).min(normalized.len());
        let chunk = &normalized[pos..end];
        let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len().max(1) as f32).sqrt();
        if rms < silence_rms {
            raw.push(0);
        } else {
            let freq = detect_pitch(chunk, sample_rate);
            let divisor = freq.and_then(freq_to_note_divisor).unwrap_or(0);
            raw.push(divisor);
        }
        if end == normalized.len() {
            break;
        }
        pos += hop;
    }

    let mut data = smooth_divisors(&raw);
    while data.last() == Some(&0) {
        data.pop();
    }
    if data.is_empty() {
        data.push(0);
    }
    data.truncate(MAX_STEPS);
    data.push(u16::MAX);
    (DEFAULT_PRIORITY, samples_per_tick, data)
}

fn freq_to_note_divisor(freq: f32) -> Option<u16> {
    if !(55.0..=4000.0).contains(&freq) {
        return None;
    }
    let midi = (69.0 + 12.0 * (freq / A4_HZ).log2()).round() as i32;
    if !(36..=96).contains(&midi) {
        return None;
    }
    let note_freq = A4_HZ * 2.0f32.powf((midi - 69) as f32 / 12.0);
    let divisor = (PIT_CLOCK / note_freq).round().clamp(1.0, 65_534.0) as u16;
    Some(divisor)
}

fn smooth_divisors(raw: &[u16]) -> Vec<u16> {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(raw.len());
    for i in 0..raw.len() {
        let start = i.saturating_sub(1);
        let end = (i + 2).min(raw.len());
        let window = &raw[start..end];
        let mut zeroes = 0usize;
        for &d in window {
            if d == 0 {
                zeroes += 1;
            }
        }
        if zeroes * 2 > window.len() {
            out.push(0);
            continue;
        }
        // Pick most common non-zero divisor in the small window.
        let mut best = raw[i];
        let mut best_count = 0usize;
        for &cand in window {
            if cand == 0 {
                continue;
            }
            let count = window.iter().filter(|&&d| d == cand).count();
            if count > best_count || (count == best_count && cand == raw[i]) {
                best = cand;
                best_count = count;
            }
        }
        out.push(if best_count == 0 { 0 } else { best });
    }
    out
}

fn detect_pitch(samples: &[f32], sample_rate: u32) -> Option<f32> {
    if samples.len() < 64 {
        return None;
    }
    let mean = samples.iter().copied().sum::<f32>() / samples.len() as f32;
    let mut buf: Vec<f32> = samples.iter().map(|s| s - mean).collect();

    // Simple low-pass: one-pole moving average to reduce high-frequency noise.
    let mut prev = buf[0];
    for s in &mut buf {
        prev += (*s - prev) * 0.35;
        *s = prev;
    }

    let energy: f32 = buf.iter().map(|s| s * s).sum();
    if energy < 1e-5 {
        return None;
    }

    let min_freq = 70.0f32;
    let max_freq = 1800.0f32;
    let min_lag = ((sample_rate as f32 / max_freq).floor() as usize).max(1);
    let max_lag = ((sample_rate as f32 / min_freq).ceil() as usize).min(buf.len() / 2);
    if min_lag >= max_lag {
        return None;
    }

    let mut best_lag = min_lag;
    let mut best_corr = 0.0f32;
    let mut second_corr = 0.0f32;
    for lag in min_lag..=max_lag {
        let mut corr = 0.0f32;
        let mut norm_a = 0.0f32;
        let mut norm_b = 0.0f32;
        let limit = buf.len() - lag;
        let mut i = 0usize;
        while i < limit {
            let a = buf[i];
            let b = buf[i + lag];
            corr += a * b;
            norm_a += a * a;
            norm_b += b * b;
            i += 1;
        }
        let denom = (norm_a * norm_b).sqrt();
        let n = if denom > 1e-9 { corr / denom } else { 0.0 };
        if n > best_corr {
            second_corr = best_corr;
            best_corr = n;
            best_lag = lag;
        } else if n > second_corr {
            second_corr = n;
        }
    }
    // Require a clear enough periodic signal.
    if best_corr < 0.45 || best_corr - second_corr < 0.01 {
        return None;
    }

    // Refine lag with parabolic interpolation around the peak.
    let refined_lag = if best_lag > min_lag && best_lag < max_lag {
        let corr_at = |lag: usize| -> f32 {
            let mut corr = 0.0f32;
            let mut norm_a = 0.0f32;
            let mut norm_b = 0.0f32;
            let limit = buf.len() - lag;
            for i in 0..limit {
                let a = buf[i];
                let b = buf[i + lag];
                corr += a * b;
                norm_a += a * a;
                norm_b += b * b;
            }
            let denom = (norm_a * norm_b).sqrt();
            if denom > 1e-9 { corr / denom } else { 0.0 }
        };
        let c1 = corr_at(best_lag - 1);
        let c2 = corr_at(best_lag);
        let c3 = corr_at(best_lag + 1);
        let denom = c1 - 2.0 * c2 + c3;
        if denom.abs() > 1e-9 {
            (best_lag as f32 - 0.5 * (c3 - c1) / denom).clamp(min_lag as f32, max_lag as f32)
        } else {
            best_lag as f32
        }
    } else {
        best_lag as f32
    };

    Some(sample_rate as f32 / refined_lag)
}

/// Rebuild an editable score from a divisor stream. Repeated values are run
/// length encoded, so built-in effects show up as a compact note list too.
pub fn score_from_data(data: &[u16]) -> String {
    let mut parts: Vec<(String, usize)> = Vec::new();
    for &divisor in data.iter().take_while(|&&value| value != u16::MAX) {
        let note = divisor_note(divisor);
        if let Some(last) = parts.last_mut() {
            if last.0 == note {
                last.1 += 1;
                continue;
            }
        }
        parts.push((note, 1));
    }
    parts
        .into_iter()
        .flat_map(|(note, count)| {
            let mut remaining = count;
            let mut tokens = Vec::new();
            while remaining > 0 {
                let chunk = remaining.min(MAX_DURATION);
                tokens.push(if chunk == 1 {
                    note.clone()
                } else {
                    format!("{note}:{chunk}")
                });
                remaining -= chunk;
            }
            tokens
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_lists_compile_to_pit_divisors() {
        let data = compile_score("A4:2, -, C5").unwrap();
        assert_eq!(data.len(), 5);
        assert_eq!(data[0], note_to_divisor("A4").unwrap());
        assert_eq!(data[1], data[0]);
        assert_eq!(data[2], 0);
        assert_eq!(data[3], note_to_divisor("C5").unwrap());
        assert_eq!(data[4], u16::MAX);
        assert_eq!(
            note_to_divisor("A4"),
            Some((PIT_CLOCK / 440.0).round() as u16)
        );
        assert_eq!(note_to_divisor("R"), Some(0));
        assert_eq!(note_to_divisor("H9"), None);
    }

    #[test]
    fn compiled_scores_round_trip_through_the_editor_format() {
        let score = "C4:3, D#4, -:2, G4:4";
        let data = compile_score(score).unwrap();
        let restored = score_from_data(&data);
        assert_eq!(compile_score(&restored).unwrap(), data);
    }

    #[test]
    fn sound_files_round_trip_and_never_overwrite() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let title = format!(
            "SOUND_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut sound = CustomSoundFile {
            id: clean_id(&title),
            path: PathBuf::new(),
            title: title.clone(),
            priority: 160,
            samples: 2,
            score: "A4:2, C5:2".to_string(),
            data: compile_score("A4:2, C5:2").unwrap(),
        };
        let first = save_custom_sound(&sound).unwrap();
        sound.title = title.clone();
        let second = save_custom_sound(&sound).unwrap();
        assert_ne!(first.path, second.path);
        let bytes = std::fs::read(&first.path).unwrap();
        let back = CustomSoundFile::from_json(first.path.clone(), &bytes).unwrap();
        assert_eq!(back.title, title);
        assert_eq!(back.priority, 160);
        assert_eq!(back.samples, 2);
        assert_eq!(back.data, sound.data);
        assert_eq!(delete_custom_sound_path(&first.path).unwrap(), title);
        assert_eq!(delete_custom_sound_path(&second.path).unwrap(), title);
    }

    #[test]
    fn presets_are_available_and_compile() {
        assert!(!PRESETS.is_empty());
        assert!(
            PRESETS.iter().any(|p| p.name.contains("DOOM-STYLE")),
            "expected Doom-style inspired presets"
        );
        for preset in PRESETS {
            let score = preset_score(preset, 0, 1);
            let data = compile_score(&score).expect("preset score should compile");
            assert_eq!(*data.last().unwrap(), u16::MAX);
            assert!(preset.hint.contains("INSPIRED") || !preset.name.contains("DOOM-STYLE"));
        }
    }

    #[test]
    fn preset_pitch_and_length_change_score() {
        let preset = &PRESETS[0];
        let base = preset_score(preset, 0, 1);
        let pitched = preset_score(preset, 2, 1);
        let longer = preset_score(preset, 0, 2);
        assert_ne!(base, pitched);
        assert_ne!(base, longer);
        assert!(compile_score(&pitched).is_ok());
        assert!(compile_score(&longer).is_ok());
    }

    #[test]
    fn audio_import_reports_missing_file() {
        let err = import_audio_file(Path::new("does_not_exist.mp3")).unwrap_err();
        assert!(err.to_ascii_lowercase().contains("failed to open"));
    }
}
