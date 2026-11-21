//! Player-drawn monsters.
//!
//! A custom monster is a 16x16 EGA pixel sprite plus one of the eight original
//! monster behaviours. The level editor treats it as a monster brush; gameplay
//! keeps the selected behaviour (speed, damage, shooting, footprint) and only
//! swaps the artwork. Files live in `assets/custom/monsters` and are loaded at
//! runtime, like custom levels.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::art::{
    BLACK, BLUE, BROWN, CYAN, DGRAY, GREEN, LBLUE, LCYAN, LGRAY, LGREEN, LMAGENTA, LRED, MAGENTA,
    RED, Rgba, WHITE, YELLOW,
};

/// Side of the designer canvas, in pixels.
pub const GRID: usize = 16;
/// How many custom monsters the editor palette can expose at once.
pub const MAX: usize = 16;
/// The eight original monsters are also available as designer templates.
pub const BUILTIN_NAMES: [&str; 8] = [
    "GOBLIN", "SKELETON", "OGRE", "GARGOYLE", "DRAGON", "TURBOGRE", "GUN N", "GUN W",
];
pub const BUILTIN_COUNT: usize = BUILTIN_NAMES.len();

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

/// Turn one original monster's first frame into an editable 16x16 grid.
///
/// The bundled sprite tables use the same EGA indices as [`PALETTE`], with `.`
/// for transparent pixels. Larger monsters are sampled down to the designer's
/// 16x16 canvas while keeping that behaviour as their base kind.
pub fn builtin_monster(kind: u8) -> CustomMonster {
    let mut monster = CustomMonster::blank(
        BUILTIN_NAMES
            .get(kind as usize)
            .copied()
            .unwrap_or("MONSTER"),
    );
    monster.base_kind = kind.min((BUILTIN_COUNT - 1) as u8);
    let (frames, size) = crate::monster_art::frames(kind);
    let Some(frame) = frames.first() else {
        return monster;
    };
    let pixels: Vec<char> = frame.chars().collect();
    for y in 0..GRID {
        for x in 0..GRID {
            let sx = x * size / GRID;
            let sy = y * size / GRID;
            let ch = pixels.get(sy * size + sx).copied().unwrap_or('.');
            let color = ch.to_digit(16).map(|v| v as i8).unwrap_or(TRANSPARENT);
            monster.set(x, y, color);
        }
    }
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
    /// Row-major 16x16 grid of palette indices, `TRANSPARENT` for empty pixels.
    pub pixels: Vec<i8>,
}

impl CustomMonster {
    pub fn blank(name: impl Into<String>) -> CustomMonster {
        CustomMonster {
            name: name.into(),
            base_kind: 0,
            pixels: vec![TRANSPARENT; GRID * GRID],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> i8 {
        if x >= GRID || y >= GRID {
            return TRANSPARENT;
        }
        self.pixels[y * GRID + x]
    }

    pub fn set(&mut self, x: usize, y: usize, color: i8) {
        if x < GRID && y < GRID {
            self.pixels[y * GRID + x] = color.clamp(TRANSPARENT, 15);
        }
    }

    pub fn any_pixels(&self) -> bool {
        self.pixels.iter().any(|&p| p != TRANSPARENT)
    }

    pub fn to_value(&self) -> serde_json::Value {
        let rows: Vec<String> = (0..GRID)
            .map(|y| {
                (0..GRID)
                    .map(|x| match self.get(x, y) {
                        TRANSPARENT => '.'.to_string(),
                        color => format!("{:X}", color as u8),
                    })
                    .collect()
            })
            .collect();
        serde_json::json!({
            "version": 1,
            "name": self.name,
            "base_kind": self.base_kind,
            "grid": GRID,
            "pixels": rows,
        })
    }

    pub fn from_value(value: &serde_json::Value) -> Result<CustomMonster, String> {
        if value.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
            return Err("unsupported custom monster version".to_string());
        }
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
        let rows = value
            .get("pixels")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "custom monster has no pixels".to_string())?;
        if rows.len() != GRID {
            return Err("custom monster must have 16 pixel rows".to_string());
        }
        let mut pixels = Vec::with_capacity(GRID * GRID);
        for row in rows {
            let row = row
                .as_str()
                .ok_or_else(|| "custom monster pixel row is not a string".to_string())?;
            if row.chars().count() != GRID {
                return Err("custom monster pixel row must be 16 chars".to_string());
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
        Ok(CustomMonster {
            name,
            base_kind,
            pixels,
        })
    }

    pub fn from_json(bytes: &[u8]) -> Result<CustomMonster, String> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid monster JSON: {e}"))?;
        Self::from_value(&value)
    }
}

/// Convert an image file into an editable 16x16 EGA sprite.
///
/// The image is resampled with nearest-neighbour sampling so the result still
/// reads as pixel art. Fully transparent pixels stay empty. When all four
/// corners are the same opaque colour, that colour is also treated as a
/// transparent background, which makes JPEG/BMP sprites with a flat backdrop
/// usable without a separate alpha channel. Every remaining pixel maps to the
/// closest original EGA colour.
pub fn monster_from_image(path: impl AsRef<Path>) -> Result<CustomMonster, String> {
    let path = path.as_ref();
    let image =
        image::open(path).map_err(|e| format!("failed to open image {}: {e}", path.display()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("MONSTER");
    let mut monster = CustomMonster::blank(clean_stem(stem));
    let scaled = image
        .resize_exact(
            GRID as u32,
            GRID as u32,
            image::imageops::FilterType::Nearest,
        )
        .to_rgba8();

    let corner = scaled.get_pixel(0, 0).0;
    let corners = [
        scaled.get_pixel(0, 0).0,
        scaled.get_pixel((GRID - 1) as u32, 0).0,
        scaled.get_pixel(0, (GRID - 1) as u32).0,
        scaled.get_pixel((GRID - 1) as u32, (GRID - 1) as u32).0,
    ];
    let uniform_background =
        corner[3] >= 128 && corners.iter().all(|pixel| color_close(pixel, &corner, 12));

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
            monster.set(x, y, index as i8);
        }
    }
    Ok(monster)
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

fn monster_dir() -> PathBuf {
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

pub fn load_custom_monsters() -> Vec<CustomMonster> {
    custom_monster_files()
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| CustomMonster::from_json(&bytes).ok())
        .take(MAX)
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_monster_json_round_trips_art_and_behaviour() {
        let mut monster = CustomMonster::blank("GHOST");
        monster.base_kind = 4;
        monster.set(0, 0, 14);
        monster.set(15, 15, 0);
        monster.set(8, 8, TRANSPARENT);
        let value = monster.to_value();
        let back = CustomMonster::from_value(&value).unwrap();
        assert_eq!(back.name, "GHOST");
        assert_eq!(back.base_kind, 4);
        assert_eq!(back.get(0, 0), 14);
        assert_eq!(back.get(15, 15), 0);
        assert_eq!(back.get(8, 8), TRANSPARENT);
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
        let first = save_custom_monster(&monster).unwrap();
        let second = save_custom_monster(&monster).unwrap();
        assert_ne!(first, second);
        assert_eq!(load_custom_monsters().len() >= 2, true);
        let back = CustomMonster::from_json(&std::fs::read(&first).unwrap()).unwrap();
        assert_eq!(back.get(1, 1), 15);
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    fn write_test_ppm(stem: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "{stem}_{}_{}.ppm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut data = format!("P6\n{GRID} {GRID}\n255\n").into_bytes();
        for y in 0..GRID {
            for x in 0..GRID {
                let corner = matches!((x, y), (0, 0) | (15, 0) | (0, 15) | (15, 15));
                let color = if corner { BLACK } else { WHITE };
                data.extend_from_slice(&color[..3]);
            }
        }
        std::fs::write(&path, data).unwrap();
        path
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
        assert_eq!(monster.get(0, 0), TRANSPARENT, "corner background clears");
        assert_eq!(monster.get(15, 15), TRANSPARENT);
        assert_eq!(monster.get(8, 8), 15, "white maps to EGA white");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn builtin_monsters_become_editable_grids() {
        let templates = builtin_monsters();
        assert_eq!(templates.len(), BUILTIN_COUNT);
        assert_eq!(templates[0].name, "GOBLIN");
        assert_eq!(templates[0].base_kind, 0);
        assert_eq!(templates[7].name, "GUN W");
        assert!(templates.iter().all(|m| m.pixels.len() == GRID * GRID));
        assert!(
            templates.iter().all(CustomMonster::any_pixels),
            "every original monster should contribute artwork"
        );
    }
}
