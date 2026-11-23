//! Player-drawn monsters.
//!
//! A custom monster is one or more 64x64 EGA pixel frames plus one of the eight
//! original monster behaviours. The level editor treats it as a monster brush;
//! gameplay keeps the selected behaviour (speed, damage, shooting, footprint)
//! and cycles the artwork frames while it moves. Files live in
//! `assets/custom/monsters` and are loaded at runtime, like custom levels.
//! Version-1 (16x16) and version-2 (32x32) files are upscaled on load.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::art::{
    BLACK, BLUE, BROWN, CYAN, DGRAY, GREEN, LBLUE, LCYAN, LGRAY, LGREEN, LMAGENTA, LRED, MAGENTA,
    RED, Rgba, WHITE, YELLOW,
};
use crate::audio::{SOUND_COUNT, Sfx};
use crate::custom_sound;

/// Side of each designer frame, in pixels. Four times the original 16x16
/// canvas, drawn at quarter-size cells so it keeps the same screen footprint.
pub const GRID: usize = 64;
/// Saved-file versions. Version 1 held one 16x16 grid, version 2 held 32x32
/// frames, and version 3 stores the current 64x64 frames.
const LEGACY_V1_GRID: usize = 16;
const LEGACY_V2_GRID: usize = 32;
const CURRENT_VERSION: u64 = 3;
/// Maximum number of animation frames in one custom monster.
pub const MAX_FRAMES: usize = 8;
/// Animation speed range. Higher means a shorter delay between frames. Saved
/// files already use these values, so the range stays 1..=8 while the schedule
/// below is slower at the low end than the old linear 30 Hz mapping.
pub const MIN_FRAME_SPEED: u8 = 1;
pub const MAX_FRAME_SPEED: u8 = 8;
pub const DEFAULT_FRAME_SPEED: u8 = 4;
/// Seconds between frames for speeds 1 through 8. The old fastest setting is
/// unchanged (30 Hz), while speed 1 now holds for a full second so long walks
/// and slow breathing animations are possible.
pub const FRAME_INTERVALS: [f32; MAX_FRAME_SPEED as usize] =
    [1.0, 0.75, 0.5, 0.35, 1.0 / 6.0, 0.1, 1.0 / 20.0, 1.0 / 30.0];
/// Default signature sound: the original monster-hit effect.
pub const DEFAULT_SOUND: u8 = Sfx::TagMon as u8;
/// How many custom monsters the editor palette can expose at once.
pub const MAX: usize = 16;
/// The eight original monsters are also available as designer templates.
pub const BUILTIN_NAMES: [&str; 8] = [
    "GOBLIN", "SKELETON", "OGRE", "GARGOYLE", "DRAGON", "TURBOGRE", "GUN N", "GUN W",
];
pub const BUILTIN_COUNT: usize = BUILTIN_NAMES.len();
/// Relative danger of each original monster, reused when copying one as a template.
const BUILTIN_SEVERITIES: [u8; BUILTIN_COUNT] = [1, 2, 3, 3, 5, 4, 2, 2];
/// Original shooters keep the firing effect; walkers use the monster-hit effect.
fn builtin_sound(kind: u8) -> u8 {
    match kind {
        3 | 4 | 6 | 7 => Sfx::Shot as u8,
        _ => DEFAULT_SOUND,
    }
}
/// Designer severity range. Higher means more damage, speed, size and spawns.
pub const MIN_SEVERITY: u8 = 1;
pub const MAX_SEVERITY: u8 = 5;

pub fn clamp_severity(value: u8) -> u8 {
    value.clamp(MIN_SEVERITY, MAX_SEVERITY)
}

pub fn clamp_frame_speed(value: u8) -> u8 {
    value.clamp(MIN_FRAME_SPEED, MAX_FRAME_SPEED)
}

/// Clamp a saved sound id to the original `SOUNDS.CAT` effect range.
pub fn clamp_sound(value: u8) -> u8 {
    if (value as usize) < SOUND_COUNT {
        value
    } else {
        DEFAULT_SOUND
    }
}

fn optional_sound(value: &serde_json::Value, key: &str) -> Option<u8> {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|n| u8::try_from(n).ok())
        .filter(|sound| (*sound as usize) < SOUND_COUNT)
}

fn optional_custom_sound(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.trim().is_empty())
        .map(custom_sound::clean_id)
}

/// Seconds between frames for one designer speed value.
pub fn frame_interval_for_speed(speed: u8) -> f32 {
    let speed = clamp_frame_speed(speed);
    FRAME_INTERVALS[(speed - MIN_FRAME_SPEED) as usize]
}

pub const PALETTE: [(&str, Rgba); 16] = [
    ("BLACK", BLACK),
    ("BLUE", BLUE),
    ("GREEN", GREEN),
    ("CYAN", CYAN),
    ("RED", RED),
    ("MAGENTA", MAGENTA),
    ("BROWN", BROWN),
    ("LGRAY", LGRAY),
    ("DGRAY", DGRAY),
    ("LBLUE", LBLUE),
    ("LGREEN", LGREEN),
    ("LCYAN", LCYAN),
    ("LRED", LRED),
    ("LMAGENTA", LMAGENTA),
    ("YELLOW", YELLOW),
    ("WHITE", WHITE),
];

/// Transparent is palette entry -1, every colour is 0..=15.
pub const TRANSPARENT: i8 = -1;

/// Turn an original monster's animation into editable 64x64 frames.
///
/// The bundled sprite tables use the same EGA indices as [`PALETTE`], with `.`
/// for transparent pixels. Larger monsters are sampled to the designer grid
/// while keeping that behaviour as their base kind. Guns only have one frame.
pub fn builtin_monster(kind: u8) -> CustomMonster {
    let mut monster = CustomMonster::blank(
        BUILTIN_NAMES
            .get(kind as usize)
            .copied()
            .unwrap_or("MONSTER"),
    );
    let kind = kind.min((BUILTIN_COUNT - 1) as u8);
    monster.base_kind = kind;
    monster.original = true;
    monster.severity = BUILTIN_SEVERITIES[kind as usize];
    monster.sound = builtin_sound(kind);
    let (art, size) = crate::monster_art::frames(kind);
    monster.frames.clear();
    for frame in art.iter().take(MAX_FRAMES) {
        let pixels: Vec<char> = frame.chars().collect();
        let mut grid = vec![TRANSPARENT; GRID * GRID];
        for y in 0..GRID {
            for x in 0..GRID {
                let sx = x * size / GRID;
                let sy = y * size / GRID;
                let ch = pixels.get(sy * size + sx).copied().unwrap_or('.');
                grid[y * GRID + x] = ch.to_digit(16).map(|v| v as i8).unwrap_or(TRANSPARENT);
            }
        }
        monster.frames.push(grid);
    }
    if monster.frames.is_empty() {
        monster.frames.push(vec![TRANSPARENT; GRID * GRID]);
    }
    monster.frame_speed = DEFAULT_FRAME_SPEED;
    monster
}

static BUILTINS: OnceLock<Vec<CustomMonster>> = OnceLock::new();

/// Cached original-monster templates, in behaviour order 0..7.
pub fn builtin_monsters() -> &'static [CustomMonster] {
    BUILTINS
        .get_or_init(|| (0..BUILTIN_COUNT as u8).map(builtin_monster).collect())
        .as_slice()
}

#[derive(Clone, Debug)]
pub struct CustomMonster {
    pub name: String,
    /// One of the eight original behaviours: 0 goblin .. 7 west gun.
    pub base_kind: u8,
    /// Row-major 64x64 grids of palette indices, `TRANSPARENT` for empty cells.
    /// There is always at least one frame; frame 0 is the still/template image.
    pub frames: Vec<Vec<i8>>,
    /// 1..=8. Higher means the animation advances more quickly.
    pub frame_speed: u8,
    /// Auto-add this monster to levels loaded from the bundled original set.
    pub original: bool,
    /// Auto-add this monster to levels loaded from the Watabou pool.
    pub watabou: bool,
    /// 1..=5. Higher severity means tougher, stronger, faster, larger, and more spawns.
    pub severity: u8,
    /// Fallback index into the original `SOUNDS.CAT` effects. Used when no
    /// generated sound id is set.
    pub sound: u8,
    /// Id of a generated sound in `assets/custom/sounds`, if one was assigned.
    /// This takes priority over `sound` so a custom creature can have its own
    /// voice without touching the bundled 18 effects.
    pub custom_sound: Option<String>,
    /// Optional state sounds. When unset, the game falls back to the original
    /// event sound (or the monster's legacy signature sound where applicable).
    pub detect_sound: Option<u8>,
    pub detect_custom_sound: Option<String>,
    pub chase_sound: Option<u8>,
    pub chase_custom_sound: Option<String>,
    pub hit_sound: Option<u8>,
    pub hit_custom_sound: Option<String>,
}

impl CustomMonster {
    pub fn blank(name: impl Into<String>) -> CustomMonster {
        CustomMonster {
            name: name.into(),
            base_kind: 0,
            frames: vec![vec![TRANSPARENT; GRID * GRID]],
            frame_speed: DEFAULT_FRAME_SPEED,
            original: false,
            watabou: false,
            severity: MIN_SEVERITY,
            sound: DEFAULT_SOUND,
            custom_sound: None,
            detect_sound: None,
            detect_custom_sound: None,
            chase_sound: None,
            chase_custom_sound: None,
            hit_sound: None,
            hit_custom_sound: None,
        }
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len().max(1)
    }

    pub fn frame_data(&self, frame: usize) -> &[i8] {
        let index = frame.min(self.frame_count() - 1);
        &self.frames[index]
    }

    /// First-frame accessor kept for still-image callers and tests.
    #[allow(dead_code)]
    pub fn get(&self, x: usize, y: usize) -> i8 {
        self.get_frame(0, x, y)
    }

    #[allow(dead_code)]
    pub fn set(&mut self, x: usize, y: usize, color: i8) {
        self.set_frame(0, x, y, color);
    }

    pub fn get_frame(&self, frame: usize, x: usize, y: usize) -> i8 {
        if x >= GRID || y >= GRID {
            return TRANSPARENT;
        }
        self.frame_data(frame)[y * GRID + x]
    }

    pub fn set_frame(&mut self, frame: usize, x: usize, y: usize, color: i8) {
        if frame >= self.frames.len() || x >= GRID || y >= GRID {
            return;
        }
        self.frames[frame][y * GRID + x] = color.clamp(TRANSPARENT, 15);
    }

    pub fn any_pixels(&self) -> bool {
        self.frames
            .iter()
            .any(|frame| frame.iter().any(|&p| p != TRANSPARENT))
    }

    /// Add a frame by duplicating the last one, so the animation starts still
    /// and the artist can nudge individual frames.
    pub fn add_frame(&mut self) -> bool {
        if self.frames.len() >= MAX_FRAMES {
            return false;
        }
        let last = self.frames.last().cloned().unwrap_or_default();
        self.frames.push(last);
        true
    }

    /// Remove a frame and return the closest remaining frame index.
    pub fn delete_frame(&mut self, frame: usize) -> usize {
        if self.frames.len() > 1 && frame < self.frames.len() {
            self.frames.remove(frame);
        }
        frame.min(self.frame_count() - 1)
    }

    /// Overwrite frames starting at `start` with imported art. Frames before
    /// the start (and after a short sheet) are preserved; new frames are
    /// appended when needed, up to [`MAX_FRAMES`]. Returns the frames written.
    pub fn import_frames(&mut self, start: usize, incoming: &[Vec<i8>]) -> usize {
        let start = start.min(self.frame_count() - 1);
        let count = incoming.len().min(MAX_FRAMES - start);
        while self.frames.len() < start + count {
            self.frames.push(vec![TRANSPARENT; GRID * GRID]);
        }
        for (offset, frame) in incoming.iter().take(count).enumerate() {
            self.frames[start + offset] = frame.clone();
        }
        count
    }

    /// Seconds between animation frames at the current speed setting.
    pub fn frame_interval(&self) -> f32 {
        frame_interval_for_speed(self.frame_speed)
    }

    /// Frame to show after `time` seconds of animation.
    pub fn frame_index_at_time(&self, time: f32) -> usize {
        let count = self.frame_count();
        if count <= 1 {
            return 0;
        }
        (time / self.frame_interval()).floor().max(0.0) as usize % count
    }

    pub fn to_value(&self) -> serde_json::Value {
        let frames: Vec<Vec<String>> = self
            .frames
            .iter()
            .map(|frame| {
                (0..GRID)
                    .map(|y| {
                        (0..GRID)
                            .map(|x| match frame[y * GRID + x] {
                                TRANSPARENT => '.'.to_string(),
                                color => format!("{:X}", color as u8),
                            })
                            .collect()
                    })
                    .collect()
            })
            .collect();
        serde_json::json!({
            "version": CURRENT_VERSION,
            "name": self.name,
            "base_kind": self.base_kind,
            "original": self.original,
            "watabou": self.watabou,
            "severity": self.severity,
            "sound": self.sound,
            "custom_sound": self.custom_sound,
            "detect_sound": self.detect_sound,
            "detect_custom_sound": self.detect_custom_sound,
            "chase_sound": self.chase_sound,
            "chase_custom_sound": self.chase_custom_sound,
            "hit_sound": self.hit_sound,
            "hit_custom_sound": self.hit_custom_sound,
            "grid": GRID,
            "frame_speed": self.frame_speed,
            "frames": frames,
        })
    }

    pub fn from_value(value: &serde_json::Value) -> Result<CustomMonster, String> {
        let version = value.get("version").and_then(serde_json::Value::as_u64);
        let source_grid = match version {
            Some(1) => LEGACY_V1_GRID,
            Some(2) => LEGACY_V2_GRID,
            Some(3) => GRID,
            _ => return Err("unsupported custom monster version".to_string()),
        };
        let name = value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("MONSTER")
            .to_string();
        let base_kind = value
            .get("base_kind")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            .min(7) as u8;
        let frames: Vec<Vec<i8>> = if version == Some(1) {
            let rows = value
                .get("pixels")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| "custom monster has no pixels".to_string())?;
            let legacy = parse_grid(rows, source_grid)?;
            vec![upscale_grid(&legacy, source_grid)]
        } else {
            let saved = value
                .get("frames")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| "custom monster has no frames".to_string())?;
            saved
                .iter()
                .take(MAX_FRAMES)
                .map(|frame| -> Result<Vec<i8>, String> {
                    let rows = frame
                        .as_array()
                        .ok_or_else(|| "custom monster frame is not a grid".to_string())?;
                    let parsed = parse_grid(rows, source_grid)?;
                    if source_grid == GRID {
                        Ok(parsed)
                    } else {
                        Ok(upscale_grid(&parsed, source_grid))
                    }
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        if frames.is_empty() || frames.iter().any(|frame| frame.len() != GRID * GRID) {
            return Err("custom monster frame has the wrong size".to_string());
        }
        Ok(CustomMonster {
            name,
            base_kind,
            frames,
            frame_speed: clamp_frame_speed(
                value
                    .get("frame_speed")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(DEFAULT_FRAME_SPEED as u64)
                    .min(MAX_FRAME_SPEED as u64) as u8,
            ),
            original: value
                .get("original")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            watabou: value
                .get("watabou")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            severity: clamp_severity(
                value
                    .get("severity")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(MIN_SEVERITY as u64)
                    .min(MAX_SEVERITY as u64) as u8,
            ),
            sound: clamp_sound(
                value
                    .get("sound")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| u8::try_from(n).ok())
                    .unwrap_or(DEFAULT_SOUND),
            ),
            custom_sound: value
                .get("custom_sound")
                .and_then(serde_json::Value::as_str)
                .filter(|id| !id.trim().is_empty())
                .map(custom_sound::clean_id),
            detect_sound: optional_sound(value, "detect_sound"),
            detect_custom_sound: optional_custom_sound(value, "detect_custom_sound"),
            chase_sound: optional_sound(value, "chase_sound"),
            chase_custom_sound: optional_custom_sound(value, "chase_custom_sound"),
            hit_sound: optional_sound(value, "hit_sound"),
            hit_custom_sound: optional_custom_sound(value, "hit_custom_sound"),
        })
    }

    pub fn from_json(bytes: &[u8]) -> Result<CustomMonster, String> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid monster JSON: {e}"))?;
        Self::from_value(&value)
    }
}

/// Parse one square grid of hex digits. Versions 1, 2 and 3 used 16x16, 32x32
/// and the current 64x64 designer grids respectively.
fn parse_grid(rows: &[serde_json::Value], grid: usize) -> Result<Vec<i8>, String> {
    if rows.len() != grid {
        return Err(format!("custom monster frame must have {grid} rows"));
    }
    let mut pixels = Vec::with_capacity(grid * grid);
    for row in rows {
        let row = row
            .as_str()
            .ok_or_else(|| "custom monster pixel row is not a string".to_string())?;
        if row.chars().count() != grid {
            return Err(format!("custom monster pixel row must be {grid} chars"));
        }
        for ch in row.chars() {
            let color = if ch == '.' {
                TRANSPARENT
            } else {
                ch.to_digit(16)
                    .map(|v| v as i8)
                    .ok_or_else(|| format!("invalid custom monster pixel '{ch}'"))?
            };
            pixels.push(color.clamp(TRANSPARENT, 15));
        }
    }
    Ok(pixels)
}

/// Expand a saved grid to the current canvas by repeating each source pixel.
/// A 16x16 grid becomes 4x4 blocks and a 32x32 grid becomes 2x2 blocks.
fn upscale_grid(pixels: &[i8], source_grid: usize) -> Vec<i8> {
    let factor = GRID / source_grid;
    let mut out = vec![TRANSPARENT; GRID * GRID];
    for y in 0..GRID {
        for x in 0..GRID {
            out[y * GRID + x] = pixels[(y / factor) * source_grid + x / factor];
        }
    }
    out
}

/// Convert an image (or a spritesheet) into editable 64x64 EGA frames.
///
/// Images whose width and height are multiples of 64 are sliced into 64x64
/// cells, left-to-right and top-to-bottom, up to [`MAX_FRAMES`]. Other images
/// become one frame scaled to the designer grid. Resampling is nearest-neighbour
/// so the result still reads as pixel art. Fully transparent pixels stay empty.
/// When a cell's four corners are the same opaque colour, that colour is also
/// treated as a transparent background, which makes JPEG/BMP sprites with a
/// flat backdrop usable without an alpha channel. Every remaining pixel maps to
/// the closest original EGA colour.
pub fn frames_from_image(path: impl AsRef<Path>) -> Result<Vec<Vec<i8>>, String> {
    let path = path.as_ref();
    let rgba = image::open(path)
        .map_err(|e| format!("failed to open image {}: {e}", path.display()))?
        .to_rgba8();
    let (width, height) = rgba.dimensions();
    let (cols, rows, cell_w, cell_h) = sheet_layout(width, height);
    let mut frames = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let cell = image::RgbaImage::from_fn(cell_w, cell_h, |x, y| {
                *rgba.get_pixel(col * cell_w + x, row * cell_h + y)
            });
            let scaled = image::imageops::resize(
                &cell,
                GRID as u32,
                GRID as u32,
                image::imageops::FilterType::Nearest,
            );
            frames.push(frame_from_rgba(&scaled));
        }
    }
    if frames.is_empty() {
        frames.push(vec![TRANSPARENT; GRID * GRID]);
    }
    Ok(frames)
}

/// Convenience wrapper that builds a standalone monster from an image. The
/// designer uses [`frames_from_image`] so it can fill the frame being edited
/// without discarding the rest of the work-in-progress monster.
#[allow(dead_code)]
pub fn monster_from_image(path: impl AsRef<Path>) -> Result<CustomMonster, String> {
    let path = path.as_ref();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MONSTER");
    let mut monster = CustomMonster::blank(clean_stem(stem));
    monster.frames = frames_from_image(path)?;
    Ok(monster)
}

/// A 64x64-multiple image is a spritesheet; anything else is a single frame.
fn sheet_layout(width: u32, height: u32) -> (u32, u32, u32, u32) {
    let grid = GRID as u32;
    if width >= grid && height >= grid && width % grid == 0 && height % grid == 0 {
        let cols = (width / grid).min(MAX_FRAMES as u32).max(1);
        let rows = (height / grid).min(MAX_FRAMES as u32 / cols).max(1);
        return (cols, rows, grid, grid);
    }
    (1, 1, width.max(1), height.max(1))
}

fn frame_from_rgba(scaled: &image::RgbaImage) -> Vec<i8> {
    let corner = scaled.get_pixel(0, 0).0;
    let corners = [
        corner,
        scaled.get_pixel((GRID - 1) as u32, 0).0,
        scaled.get_pixel(0, (GRID - 1) as u32).0,
        scaled.get_pixel((GRID - 1) as u32, (GRID - 1) as u32).0,
    ];
    let uniform_background =
        corner[3] >= 128 && corners.iter().all(|pixel| color_close(pixel, &corner, 12));
    let mut pixels = vec![TRANSPARENT; GRID * GRID];
    for y in 0..GRID {
        for x in 0..GRID {
            let pixel = scaled.get_pixel(x as u32, y as u32).0;
            if pixel[3] < 96 || (uniform_background && color_close(&pixel, &corner, 24)) {
                continue;
            }
            let (index, _) = PALETTE
                .iter()
                .enumerate()
                .min_by_key(|(_, (_, palette))| color_distance(&pixel, palette))
                .expect("the EGA palette is never empty");
            pixels[y * GRID + x] = index as i8;
        }
    }
    pixels
}

fn color_close(a: &[u8; 4], b: &[u8; 4], tolerance: u8) -> bool {
    let tol = tolerance as i32;
    (0..4).all(|i| (a[i] as i32 - b[i] as i32).abs() <= tol)
}

/// Weighted squared RGB distance. Green gets a little more weight because the
/// eye is most sensitive to it; alpha only decides transparency above.
fn color_distance(pixel: &[u8; 4], palette: &Rgba) -> u32 {
    let dr = pixel[0] as i32 - palette[0] as i32;
    let dg = pixel[1] as i32 - palette[1] as i32;
    let db = pixel[2] as i32 - palette[2] as i32;
    (dr * dr * 3 + dg * dg * 6 + db * db * 2) as u32
}

pub fn monster_dir() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_default()
        .join("assets")
        .join("custom")
        .join("monsters")
}

pub fn custom_monster_files() -> Vec<PathBuf> {
    let Ok(files) = std::fs::read_dir(monster_dir()) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = files
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    files.truncate(MAX);
    files
}

/// Valid saved monsters paired with their backing files, in the exact order
/// used by `custom` spawn indices. Keeping the path alongside the parsed
/// monster means deletion can never remove a different file.
pub fn custom_monster_entries() -> Vec<(PathBuf, CustomMonster)> {
    custom_monster_files()
        .into_iter()
        .filter_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            let monster = CustomMonster::from_json(&bytes).ok()?;
            Some((path, monster))
        })
        .take(MAX)
        .collect()
}

pub fn load_custom_monsters() -> Vec<CustomMonster> {
    custom_monster_entries()
        .into_iter()
        .map(|(_, monster)| monster)
        .collect()
}

/// Backing file for a saved monster index, when one exists.
pub fn custom_monster_path(index: usize) -> Option<PathBuf> {
    custom_monster_entries()
        .into_iter()
        .nth(index)
        .map(|(path, _)| path)
}

/// Delete one exact saved-monster file.
///
/// The eight original game monsters are built into the executable and have no
/// file here. The parent check keeps a stale index from ever deleting anything
/// outside `assets/custom/monsters`.
pub fn delete_custom_monster_path(path: &Path) -> Result<String, String> {
    if path.parent() != Some(monster_dir().as_path()) {
        return Err("refusing to delete outside the custom monster folder".to_string());
    }
    let bytes =
        std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let monster = CustomMonster::from_json(&bytes)?;
    std::fs::remove_file(path).map_err(|e| format!("failed to delete {}: {e}", path.display()))?;
    Ok(monster.name)
}

fn clean_stem(name: &str) -> String {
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
        "MONSTER".to_string()
    } else {
        clean
    }
}

/// Save a new monster without ever overwriting an existing file.
pub fn save_custom_monster(monster: &CustomMonster) -> Result<PathBuf, String> {
    let dir = monster_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    let base = clean_stem(&monster.name);
    let mut path = dir.join(format!("{base}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.json"));
        n += 1;
    }
    let json = serde_json::to_string_pretty(&monster.to_value())
        .map_err(|e| format!("failed to encode monster: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(path)
}

/// Update an existing custom monster file in place. The path must be inside the
/// custom monster directory.
pub fn update_custom_monster(path: &Path, monster: &CustomMonster) -> Result<PathBuf, String> {
    let dir = monster_dir();
    if path.parent() != Some(dir.as_path()) {
        return Err("refusing to update outside the custom monster folder".to_string());
    }
    if !path.exists() {
        return Err(format!("custom monster file missing: {}", path.display()));
    }
    let json = serde_json::to_string_pretty(&monster.to_value())
        .map_err(|e| format!("failed to encode monster: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_monster_json_round_trips_art_and_behaviour() {
        let mut monster = CustomMonster::blank("GHOST");
        monster.base_kind = 4;
        monster.original = true;
        monster.watabou = true;
        monster.severity = 4;
        monster.sound = Sfx::KillMon as u8;
        monster.custom_sound = Some("MY VOICE".to_string());
        monster.detect_custom_sound = Some("DETECT VOICE".to_string());
        monster.chase_sound = Some(Sfx::Shot as u8);
        monster.hit_custom_sound = Some("HIT VOICE".to_string());
        monster.set(0, 0, 14);
        monster.set(GRID - 1, GRID - 1, 0);
        monster.set(8, 8, TRANSPARENT);
        let value = monster.to_value();
        assert_eq!(value["version"], CURRENT_VERSION);
        assert_eq!(value["grid"], GRID);
        let back = CustomMonster::from_value(&value).unwrap();
        assert_eq!(back.name, "GHOST");
        assert_eq!(back.base_kind, 4);
        assert_eq!(back.get(0, 0), 14);
        assert_eq!(back.get(GRID - 1, GRID - 1), 0);
        assert_eq!(back.get(8, 8), TRANSPARENT);
        assert!(back.original);
        assert!(back.watabou);
        assert_eq!(back.severity, 4);
        assert_eq!(back.sound, Sfx::KillMon as u8);
        assert_eq!(back.custom_sound.as_deref(), Some("MY_VOICE"));
        assert_eq!(back.detect_custom_sound.as_deref(), Some("DETECT_VOICE"));
        assert_eq!(back.chase_sound, Some(Sfx::Shot as u8));
        assert_eq!(back.hit_custom_sound.as_deref(), Some("HIT_VOICE"));
        assert_eq!(back.detect_sound, None);
        assert_eq!(back.chase_custom_sound, None);
        assert_eq!(back.frame_count(), 1);
        assert_eq!(back.frame_speed, DEFAULT_FRAME_SPEED);
    }

    #[test]
    fn sound_defaults_and_clamps_to_the_original_bank() {
        assert_eq!(CustomMonster::blank("X").sound, DEFAULT_SOUND);
        assert_eq!(clamp_sound(Sfx::FoundSound as u8), Sfx::FoundSound as u8);
        assert_eq!(clamp_sound(u8::MAX), DEFAULT_SOUND);
        assert_eq!(builtin_monster(4).sound, Sfx::Shot as u8, "dragons shoot");
        assert_eq!(builtin_monster(0).sound, DEFAULT_SOUND);

        let legacy = serde_json::json!({
            "version": 1,
            "name": "OLD",
            "pixels": vec![".".repeat(LEGACY_V1_GRID); LEGACY_V1_GRID],
        });
        let back = CustomMonster::from_value(&legacy).unwrap();
        assert_eq!(
            back.sound, DEFAULT_SOUND,
            "old files without a sound keep working"
        );
        assert_eq!(back.detect_custom_sound, None);
        assert_eq!(back.chase_custom_sound, None);
        assert_eq!(back.hit_custom_sound, None);
        assert_eq!(back.detect_sound, None);
        assert_eq!(back.chase_sound, None);
        assert_eq!(back.hit_sound, None);
    }

    #[test]
    fn animation_frames_and_speed_round_trip() {
        let mut monster = CustomMonster::blank("WALKER");
        monster.set(1, 1, 10);
        assert!(monster.add_frame());
        monster.set_frame(1, 2, 2, 12);
        monster.set_frame(1, 1, 1, TRANSPARENT);
        monster.frame_speed = MAX_FRAME_SPEED;
        let mut back = CustomMonster::from_value(&monster.to_value()).unwrap();
        assert_eq!(back.frame_count(), 2);
        assert_eq!(back.get_frame(0, 1, 1), 10);
        assert_eq!(back.get_frame(1, 1, 1), TRANSPARENT);
        assert_eq!(back.get_frame(1, 2, 2), 12);
        assert_eq!(back.frame_speed, MAX_FRAME_SPEED);
        assert!(
            back.frame_interval() < CustomMonster::blank("X").frame_interval(),
            "a higher speed should shorten the delay"
        );
        assert_eq!(back.delete_frame(0), 0);
        assert_eq!(back.frame_count(), 1);
        assert_eq!(back.get(1, 1), TRANSPARENT, "the second frame remains");
    }

    #[test]
    fn frame_speed_schedule_allows_much_slower_animation() {
        let slow = frame_interval_for_speed(MIN_FRAME_SPEED);
        let fast = frame_interval_for_speed(MAX_FRAME_SPEED);
        assert!(
            (slow - 1.0).abs() < 0.001,
            "speed 1 should hold a frame for a full second"
        );
        assert!(
            (fast - 1.0 / 30.0).abs() < 0.001,
            "the old fastest setting is preserved"
        );
        for speed in MIN_FRAME_SPEED..MAX_FRAME_SPEED {
            assert!(
                frame_interval_for_speed(speed) > frame_interval_for_speed(speed + 1),
                "each speed step should shorten the delay"
            );
        }

        let mut monster = CustomMonster::blank("SLOW");
        monster.frame_speed = MIN_FRAME_SPEED;
        assert!(monster.add_frame());
        assert_eq!(monster.frame_index_at_time(0.99), 0);
        assert_eq!(monster.frame_index_at_time(1.01), 1);
    }

    #[test]
    fn legacy_custom_monsters_are_upscaled_and_default_to_unlisted_and_mild() {
        let mut rows = vec![".".repeat(LEGACY_V1_GRID); LEGACY_V1_GRID];
        rows[0] = format!("F{}", ".".repeat(LEGACY_V1_GRID - 1));
        let value = serde_json::json!({
            "version": 1,
            "name": "OLD",
            "base_kind": 2,
            "pixels": rows,
        });
        let monster = CustomMonster::from_value(&value).unwrap();
        assert_eq!(monster.frame_count(), 1);
        assert_eq!(monster.frames[0].len(), GRID * GRID);
        assert_eq!(monster.get(0, 0), 15, "old pixels expand to 4x4 blocks");
        assert_eq!(monster.get(3, 3), 15);
        assert_eq!(monster.get(4, 0), TRANSPARENT);
        assert!(!monster.original);
        assert!(!monster.watabou);
        assert_eq!(monster.severity, MIN_SEVERITY);
        assert_eq!(monster.frame_speed, DEFAULT_FRAME_SPEED);
    }

    #[test]
    fn version_two_frames_are_upscaled_to_the_current_grid() {
        let mut rows = vec![".".repeat(LEGACY_V2_GRID); LEGACY_V2_GRID];
        rows[0] = format!("F{}", ".".repeat(LEGACY_V2_GRID - 1));
        let value = serde_json::json!({
            "version": 2,
            "name": "OLD32",
            "base_kind": 1,
            "frame_speed": 6,
            "frames": [rows],
        });
        let monster = CustomMonster::from_value(&value).unwrap();
        assert_eq!(monster.frame_count(), 1);
        assert_eq!(monster.get(0, 0), 15, "32x32 pixels expand to 2x2 blocks");
        assert_eq!(monster.get(1, 1), 15);
        assert_eq!(monster.get(2, 0), TRANSPARENT);
        assert_eq!(monster.frame_speed, 6);
    }

    #[test]
    fn imported_frames_overwrite_from_the_selected_frame() {
        let mut monster = CustomMonster::blank("KEEP");
        monster.base_kind = 3;
        monster.original = true;
        monster.severity = 4;
        monster.frame_speed = 7;
        monster.set(0, 0, 14);
        assert!(monster.add_frame());
        monster.set_frame(1, 5, 5, 10);
        assert!(monster.add_frame());
        monster.set_frame(2, 7, 7, 9);

        let mut first = vec![TRANSPARENT; GRID * GRID];
        first[10 * GRID + 10] = 12;
        assert_eq!(monster.import_frames(1, &[first.clone()]), 1);
        assert_eq!(monster.frame_count(), 3);
        assert_eq!(monster.get_frame(0, 0, 0), 14, "earlier frames survive");
        assert_eq!(monster.get_frame(1, 5, 5), TRANSPARENT);
        assert_eq!(monster.get_frame(1, 10, 10), 12);
        assert_eq!(monster.get_frame(2, 7, 7), 9, "later frames survive");

        let mut second = vec![TRANSPARENT; GRID * GRID];
        second[20 * GRID + 20] = 11;
        assert_eq!(monster.import_frames(2, &[first.clone(), second]), 2);
        assert_eq!(monster.frame_count(), 4);
        assert_eq!(monster.get_frame(1, 10, 10), 12, "earlier import survives");
        assert_eq!(monster.get_frame(2, 10, 10), 12);
        assert_eq!(monster.get_frame(3, 20, 20), 11, "new frame is appended");
        assert_eq!(monster.get_frame(0, 0, 0), 14);
        assert_eq!(monster.base_kind, 3);
        assert!(monster.original);
        assert_eq!(monster.severity, 4);
        assert_eq!(monster.frame_speed, 7);
    }

    #[test]
    fn severity_values_are_clamped_on_load() {
        let mut value = serde_json::json!({
            "version": 1,
            "name": "WILD",
            "pixels": vec!["F".repeat(16); 16],
        });
        value["severity"] = serde_json::json!(99);
        assert_eq!(
            CustomMonster::from_value(&value).unwrap().severity,
            MAX_SEVERITY
        );
        value["severity"] = serde_json::json!(0);
        assert_eq!(
            CustomMonster::from_value(&value).unwrap().severity,
            MIN_SEVERITY
        );
        value["severity"] = serde_json::json!(256);
        assert_eq!(
            CustomMonster::from_value(&value).unwrap().severity,
            MAX_SEVERITY
        );
        value["severity"] = serde_json::json!(u64::MAX);
        assert_eq!(
            CustomMonster::from_value(&value).unwrap().severity,
            MAX_SEVERITY
        );
    }

    #[test]
    fn custom_monster_files_never_overwrite() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "MONSTER_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut monster = CustomMonster::blank(&name);
        monster.set(1, 1, 15);
        monster.original = true;
        monster.watabou = true;
        monster.severity = 5;
        let first = save_custom_monster(&monster).unwrap();
        let second = save_custom_monster(&monster).unwrap();
        assert_ne!(first, second);
        assert_eq!(load_custom_monsters().len() >= 2, true);
        let back = CustomMonster::from_json(&std::fs::read(&first).unwrap()).unwrap();
        assert_eq!(back.get(1, 1), 15);
        assert!(back.original);
        assert!(back.watabou);
        assert_eq!(back.severity, 5);
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    #[test]
    fn update_custom_monster_overwrites_selected_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "MONSTER_UPDATE_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut monster = CustomMonster::blank(&name);
        monster.set(1, 1, 15);
        let path = save_custom_monster(&monster).unwrap();
        monster.name = format!("{name}_EDITED");
        monster.set(2, 2, 9);
        monster.severity = 4;
        let updated = update_custom_monster(&path, &monster).unwrap();
        assert_eq!(updated, path);
        let back = CustomMonster::from_json(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(back.name, format!("{name}_EDITED"));
        assert_eq!(back.get(2, 2), 9);
        assert_eq!(back.severity, 4);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn multiframe_monster_saves_as_one_template_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "MULTIFRAME_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut monster = CustomMonster::blank(&name);
        monster.set(2, 2, 14);
        assert!(monster.add_frame());
        monster.set_frame(1, 6, 6, 12);
        assert!(monster.add_frame());
        monster.set_frame(2, 10, 10, 10);
        let path = save_custom_monster(&monster).unwrap();

        let matches: Vec<_> = load_custom_monsters()
            .into_iter()
            .filter(|saved| saved.name == name)
            .collect();
        assert_eq!(matches.len(), 1, "three frames must still be one monster");
        assert_eq!(matches[0].frame_count(), 3);
        assert_eq!(matches[0].get_frame(2, 10, 10), 10);
        assert_eq!(custom_monster_files().len() >= 1, true);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saved_monster_can_be_deleted_by_path() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "DELETE_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut monster = CustomMonster::blank(&name);
        monster.set(4, 4, 13);
        let path = save_custom_monster(&monster).unwrap();

        assert_eq!(delete_custom_monster_path(&path).unwrap(), name);
        assert!(!path.exists(), "delete should remove the backing JSON file");
        assert!(load_custom_monsters().iter().all(|m| m.name != name));
        let _ = std::fs::remove_file(path);
    }

    fn write_test_ppm_size<F>(stem: &str, width: usize, height: usize, pixel: F) -> PathBuf
    where
        F: Fn(usize, usize) -> Rgba,
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "{stem}_{}_{}.ppm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut data = format!("P6\n{width} {height}\n255\n").into_bytes();
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&pixel(x, y)[..3]);
            }
        }
        std::fs::write(&path, data).unwrap();
        path
    }

    fn write_test_ppm(stem: &str) -> PathBuf {
        write_test_ppm_size(stem, GRID, GRID, |x, y| {
            let last = GRID - 1;
            let corner = (x == 0 || x == last) && (y == 0 || y == last);
            if corner { BLACK } else { WHITE }
        })
    }

    #[test]
    fn image_import_maps_to_ega_pixels_and_transparent_background() {
        let path = write_test_ppm("CATACOMB_IMAGE_IMPORT");
        let monster = monster_from_image(&path).unwrap();
        assert!(
            monster.name.starts_with("CATACOMB_IMAGE_IMPORT"),
            "file stem should name the monster: {}",
            monster.name
        );
        let last = GRID - 1;
        assert_eq!(monster.get(0, 0), TRANSPARENT, "corner background clears");
        assert_eq!(monster.get(last, last), TRANSPARENT);
        assert_eq!(
            monster.get(GRID / 2, GRID / 2),
            15,
            "white maps to EGA white"
        );
        assert!(!monster.original);
        assert!(!monster.watabou);
        assert_eq!(monster.severity, MIN_SEVERITY);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn image_import_slices_a_spritesheet_into_frames() {
        let path = write_test_ppm_size("CATACOMB_SHEET", GRID * 2, GRID, |x, y| {
            let last = GRID - 1;
            let local_x = x % GRID;
            let corner = (local_x == 0 || local_x == last) && (y == 0 || y == last);
            if corner {
                BLACK
            } else if x < GRID {
                WHITE
            } else {
                RED
            }
        });
        let monster = monster_from_image(&path).unwrap();
        assert_eq!(monster.frame_count(), 2, "a two-cell sheet has two frames");
        assert_eq!(monster.get_frame(0, GRID / 2, GRID / 2), 15);
        let red = PALETTE.iter().position(|(_, color)| *color == RED).unwrap() as i8;
        assert_eq!(monster.get_frame(1, GRID / 2, GRID / 2), red);
        assert_eq!(
            monster.get_frame(0, 0, 0),
            TRANSPARENT,
            "each cell clears its own background"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn builtin_monsters_become_editable_grids() {
        let templates = builtin_monsters();
        assert_eq!(templates.len(), BUILTIN_COUNT);
        assert_eq!(templates[0].name, "GOBLIN");
        assert_eq!(templates[0].base_kind, 0);
        assert_eq!(templates[0].severity, 1);
        assert!(templates[0].original);
        assert_eq!(
            templates[4].severity, 5,
            "the dragon is the most severe built-in"
        );
        assert_eq!(templates[7].name, "GUN W");
        assert!(
            templates
                .iter()
                .all(|m| m.frames.iter().all(|f| f.len() == GRID * GRID))
        );
        assert!(templates[0].frame_count() > 1, "walking monsters animate");
        assert_eq!(templates[7].frame_count(), 1, "guns are stationary");
        assert!(
            templates.iter().all(CustomMonster::any_pixels),
            "every original monster should contribute artwork"
        );
    }
}
