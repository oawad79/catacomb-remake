//! Loading of the original Catacomb level JSON assets.
//!
//! The ten shareware `.CAT` files are decoded once by
//! `tools/export_original_levels.py` into `assets/original/levelN.json`. Each
//! JSON file holds a 64x64 row-major grid of raw tile ids with the same values
//! the original loader read after RLE decompression. At runtime the game copies
//! that grid into a larger scrolling map, strips the spawn markers (`>= 0xE6`)
//! out into an object table and leaves the rest untouched.
//!
//! Tile ids follow the released GPL source (`CATACOMB.C` / `CAT_PLAY.C`):
//!
//! | id            | meaning                                             |
//! |---------------|-----------------------------------------------------|
//! | `0x80`        | blank floor                                         |
//! | `0x81..0x87`  | solid wall (shots only spark off it)                |
//! | `0x88..0x91`  | cracked wall: shots destroy it; `0x8F..0x91` hide   |
//! |               | a potion / scroll / key                             |
//! | `0xA2`        | potion pickup                                       |
//! | `0xA3`        | scroll pickup (random bolt or nuke)                  |
//! | `0xA4`        | key pickup                                          |
//! | `0xA5`        | vertical door (uses a key, clears a vertical run)   |
//! | `0xA6`        | horizontal door (uses a key, clears a horizontal run)|
//! | `0xA7`        | treasure chest (+500 points)                        |
//! | `0xD1..0xDA`  | ASCII `'0'..'9'` warp digits, embossed into a wall  |
//! | `0xE6`        | player spawn                                        |
//! | `0xE7`        | teleporter (goal)                                   |
//! | `0xE8..0xED`  | goblin / skeleton / ogre / gargoyle / dragon / turbo |
//! | `0xEE`        | north-firing gun                                    |
//! | `0xEF`        | west-firing gun                                     |
//! | `0xF0`        | secret gate (goal)                                  |

use std::path::{Path, PathBuf};

/// Runtime map size. The original level JSON payloads are still 64x64; Watabou
/// exports are scaled into this larger canvas so rooms are physically bigger.
pub const MAP_W: usize = 256;
pub const MAP_H: usize = 256;
const MAP_LEN: usize = MAP_W * MAP_H;

/// Source dimensions of every shipped original level JSON asset.
pub const CAT_W: usize = 64;
pub const CAT_H: usize = 64;
pub const CAT_LEN: usize = CAT_W * CAT_H;

/// Largest integer scale applied to one Watabou cell. The actual factor is the
/// biggest value that still fits the 256x256 runtime map with a wall border.
const WATABOU_MAX_SCALE: i32 = 4;

/// Monster counts from the ten original level JSON assets, in level order.
/// Watabou maps are bigger, so they can carry the same population without the
/// start-room crush that made the original 64x64 density feel unfair.
const ORIGINAL_MONSTER_COUNTS: [usize; 10] = [15, 30, 39, 37, 42, 42, 34, 58, 38, 64];

/// Empty, walkable floor.
pub const T_FLOOR: u8 = 0x80;
pub const T_WALL_FIRST: u8 = 0x81;
pub const T_WALL_LAST: u8 = 0x87;
pub const T_CRACKED_FIRST: u8 = 0x88;
pub const T_CRACKED_LAST: u8 = 0x91;
pub const T_POTION: u8 = 0xA2;
pub const T_SCROLL: u8 = 0xA3;
pub const T_KEY: u8 = 0xA4;
pub const T_DOOR_V: u8 = 0xA5;
pub const T_DOOR_H: u8 = 0xA6;
pub const T_CHEST: u8 = 0xA7;
pub const T_WARP_DIGIT_FIRST: u8 = 0xD1;
pub const T_WARP_DIGIT_LAST: u8 = 0xDA;

/// First spawn marker. Everything at or above this becomes an entity.
pub const T_SPAWN_BASE: u8 = 0xE6;
pub const T_PLAYER: u8 = 0xE6;
pub const T_TELEPORTER: u8 = 0xE7;
pub const T_SECRET_GATE: u8 = 0xF0;

/// A level token that ends the level when the player touches it.
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub x: i32,
    pub y: i32,
    /// 1-based destination level encoded as two digits under the token.
    /// `None` means "continue with the next level".
    pub warp: Option<usize>,
    /// `true` for a secret gate (`0xF0`), `false` for a teleporter.
    pub secret: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MonsterSpawn {
    pub x: i32,
    pub y: i32,
    /// 0 goblin, 1 skeleton, 2 ogre, 3 gargoyle, 4 dragon, 5 turbogre,
    /// 6 north-firing gun, 7 west-firing gun.
    pub kind: u8,
    /// Original level tokens store the footprint's upper-left tile. Editor
    /// brushes store the tile under the visible sprite centre instead, so a
    /// click lands exactly on the monster even for even-sized footprints.
    pub centered: bool,
    /// Index into the runtime custom-monster pool. `None` uses original art.
    pub custom: Option<u8>,
}

impl MonsterSpawn {
    /// Footprint in tiles, straight from `OBJECTS.C`.
    pub fn size(kind: u8) -> i32 {
        match kind {
            0 | 1 => 2,
            2 | 5 => 3,
            3 => 4,
            4 => 5,
            _ => 2, // both stationary guns are 2x2
        }
    }

    /// Sprite centre in map-tile units.
    pub fn center(&self) -> (f32, f32) {
        if self.centered {
            (self.x as f32 + 0.5, self.y as f32 + 0.5)
        } else {
            let half = Self::size(self.kind) as f32 * 0.5;
            (self.x as f32 + half, self.y as f32 + half)
        }
    }

    /// Upper-left corner of the collision footprint in map-tile units.
    pub fn origin(&self) -> (f32, f32) {
        if self.centered {
            let half = Self::size(self.kind) as f32 * 0.5;
            (self.x as f32 + 0.5 - half, self.y as f32 + 0.5 - half)
        } else {
            (self.x as f32, self.y as f32)
        }
    }
}

#[derive(Clone)]
pub struct Level {
    pub tiles: Vec<u8>,
    pub player_start: (i32, i32),
    /// Teleporters and secret gates. Any of them completes the level.
    pub goals: Vec<Goal>,
    pub monsters: Vec<MonsterSpawn>,
    /// Inclusive active playable rectangle. Everything outside it is padding
    /// and must not be walked into or shown by the camera.
    pub bounds: (i32, i32, i32, i32),
    /// How many runtime tiles represent one source cell. Original and internal
    /// levels use 1; Watabou layouts use the largest factor that fits.
    #[allow(dead_code)] // asserted by the Watabou pool test
    pub cell_scale: i32,
}

/// Active rectangle used by the ten shipped original level JSON assets.
pub fn original_bounds() -> (i32, i32, i32, i32) {
    (0, 0, CAT_W as i32 - 1, CAT_H as i32 - 1)
}

impl Level {
    /// Parse one `assets/original/levelN.json` asset. The RLE container was
    /// decoded by `tools/export_original_levels.py`, so this only validates the
    /// grid and hands it to the original token-to-object conversion.
    pub fn from_json(bytes: &[u8]) -> Result<Level, String> {
        let json: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid level JSON: {e}"))?;
        if json.get("width").and_then(serde_json::Value::as_u64) != Some(CAT_W as u64)
            || json.get("height").and_then(serde_json::Value::as_u64) != Some(CAT_H as u64)
        {
            return Err(format!("expected a {CAT_W}x{CAT_H} tile grid"));
        }
        let values = json
            .get("tiles")
            .and_then(serde_json::Value::as_array)
            .ok_or("level JSON is missing tiles")?;
        if values.len() != CAT_LEN {
            return Err(format!("expected {CAT_LEN} tiles, got {}", values.len()));
        }
        let px = values
            .iter()
            .enumerate()
            .map(|(i, value)| {
                let tile = value
                    .as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| format!("tile {i} is not a byte"))?;
                Ok::<u8, String>(tile)
            })
            .collect::<Result<Vec<u8>, String>>()?;
        Self::from_tiles(&px)
    }

    /// Shared conversion from a decoded 64x64 source grid to a runtime level.
    fn from_tiles(px: &[u8]) -> Result<Level, String> {
        if px.len() != CAT_LEN {
            return Err(format!("expected {CAT_LEN} tiles, got {}", px.len()));
        }

        // Keep the original payload at (0,0) so its source coordinates and the
        // tests that check them stay unchanged. The rest of the runtime map is
        // solid padding, not walkable floor.
        let mut tiles = vec![T_WALL_FIRST; MAP_LEN];
        for y in 0..CAT_H {
            for x in 0..CAT_W {
                tiles[y * MAP_W + x] = px[y * CAT_W + x];
            }
        }
        let mut monsters = Vec::new();
        let mut player_start = None;
        let mut goals: Vec<Goal> = Vec::new();

        for y in 0..CAT_H {
            for x in 0..CAT_W {
                let t = tiles[y * MAP_W + x];
                if t < T_SPAWN_BASE {
                    continue;
                }
                // The original loader always blanks the cell back to floor.
                tiles[y * MAP_W + x] = T_FLOOR;
                match t {
                    T_PLAYER => player_start = Some((x as i32, y as i32)),
                    T_TELEPORTER | T_SECRET_GATE => goals.push(Goal {
                        x: x as i32,
                        y: y as i32,
                        warp: None,
                        secret: t == T_SECRET_GATE,
                    }),
                    0xE8..=0xED => monsters.push(MonsterSpawn {
                        x: x as i32,
                        y: y as i32,
                        kind: t - 0xE8,
                        centered: false,
                        custom: None,
                    }),
                    0xEE => monsters.push(MonsterSpawn {
                        x: x as i32,
                        y: y as i32,
                        kind: 6,
                        centered: false,
                        custom: None,
                    }),
                    0xEF => monsters.push(MonsterSpawn {
                        x: x as i32,
                        y: y as i32,
                        kind: 7,
                        centered: false,
                        custom: None,
                    }),
                    _ => {}
                }
            }
        }

        // `levelcleared` reads two ASCII digits two rows below the teleporter
        // marker. A non-digit reads as zero, so single digit warps are stored
        // as "09" etc.
        for g in goals.iter_mut() {
            let tens = warp_digit(tile_at(&tiles, g.x, g.y + 2));
            let ones = warp_digit(tile_at(&tiles, g.x + 1, g.y + 2));
            let value = tens * 10 + ones;
            g.warp = (value > 0).then_some(value);
        }

        // The source falls back to map coordinate (2,2): it initialises the
        // player at (13,13) in the +11 expanded map.
        let player_start = player_start.unwrap_or_else(|| {
            if !Self::is_solid_tile(tile_at(&tiles, 2, 2)) {
                (2, 2)
            } else {
                find_open_tile(&tiles, original_bounds()).unwrap_or((2, 2))
            }
        });

        Ok(Level {
            tiles,
            player_start,
            goals,
            monsters,
            bounds: original_bounds(),
            cell_scale: 1,
        })
    }

    /// Create a blank editor level: wall border, open floor, a player start and
    /// one exit. The width/height are source tiles, 16..=256 in each axis.
    pub fn blank_level(width: usize, height: usize) -> Result<Level, String> {
        if !(16..=MAP_W).contains(&width) || !(16..=MAP_H).contains(&height) {
            return Err(format!(
                "editor levels must be 16..{MAP_W} by 16..{MAP_H} tiles, got {width}x{height}"
            ));
        }
        let mut tiles = vec![T_WALL_FIRST; MAP_LEN];
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                tiles[y * MAP_W + x] = T_FLOOR;
            }
        }
        let goal = (width as i32 - 3, height as i32 - 3);
        tiles[goal.1 as usize * MAP_W + goal.0 as usize] = T_TELEPORTER;
        Ok(Level {
            tiles,
            player_start: (2, 2),
            goals: vec![Goal {
                x: goal.0,
                y: goal.1,
                warp: None,
                secret: false,
            }],
            monsters: Vec::new(),
            bounds: (0, 0, width as i32 - 1, height as i32 - 1),
            cell_scale: 1,
        })
    }

    /// Serialize a level for the editor. Coordinates are relative to the level's
    /// bounds, so a Watabou template with a non-zero origin round-trips exactly.
    pub fn to_editor_value(&self, title: &str) -> serde_json::Value {
        let (x0, y0, x1, y1) = self.bounds;
        let width = (x1 - x0 + 1).max(0) as usize;
        let height = (y1 - y0 + 1).max(0) as usize;
        let mut tiles = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                tiles.push(self.tile(x0 + x as i32, y0 + y as i32));
            }
        }
        let goals: Vec<serde_json::Value> = self
            .goals
            .iter()
            .map(|g| {
                serde_json::json!({
                    "x": g.x - x0,
                    "y": g.y - y0,
                    "warp": g.warp,
                    "secret": g.secret,
                })
            })
            .collect();
        let monsters: Vec<serde_json::Value> = self
            .monsters
            .iter()
            .map(|m| {
                serde_json::json!({
                    "x": m.x - x0,
                    "y": m.y - y0,
                    "kind": m.kind,
                    "centered": m.centered,
                    "custom": m.custom,
                })
            })
            .collect();
        serde_json::json!({
            "version": 2,
            "title": title,
            "width": width,
            "height": height,
            "origin": [x0, y0],
            "tiles": tiles,
            "player_start": [self.player_start.0 - x0, self.player_start.1 - y0],
            "goals": goals,
            "monsters": monsters,
            "cell_scale": self.cell_scale,
        })
    }

    /// Parse the editor's own JSON format. Unlike the original assets this
    /// accepts any size up to the runtime map and keeps explicit object tables.
    pub fn from_editor_value(json: &serde_json::Value) -> Result<Level, String> {
        if json.get("version").and_then(serde_json::Value::as_u64) != Some(2) {
            return Err("unsupported editor level version".to_string());
        }
        let width = json
            .get("width")
            .and_then(serde_json::Value::as_u64)
            .ok_or("editor level is missing width")? as usize;
        let height = json
            .get("height")
            .and_then(serde_json::Value::as_u64)
            .ok_or("editor level is missing height")? as usize;
        if !(1..=MAP_W).contains(&width) || !(1..=MAP_H).contains(&height) {
            return Err(format!("invalid editor level size {width}x{height}"));
        }
        let origin = json
            .get("origin")
            .and_then(serde_json::Value::as_array)
            .ok_or("editor level is missing origin")?;
        let x0 = origin
            .first()
            .and_then(serde_json::Value::as_i64)
            .ok_or("invalid editor origin x")? as i32;
        let y0 = origin
            .get(1)
            .and_then(serde_json::Value::as_i64)
            .ok_or("invalid editor origin y")? as i32;
        let x1 = x0 + width as i32 - 1;
        let y1 = y0 + height as i32 - 1;
        if x0 < 0 || y0 < 0 || x1 >= MAP_W as i32 || y1 >= MAP_H as i32 {
            return Err("editor level does not fit the runtime map".to_string());
        }

        let values = json
            .get("tiles")
            .and_then(serde_json::Value::as_array)
            .ok_or("editor level is missing tiles")?;
        if values.len() != width * height {
            return Err(format!(
                "expected {} editor tiles, got {}",
                width * height,
                values.len()
            ));
        }
        let mut tiles = vec![T_WALL_FIRST; MAP_LEN];
        for (i, value) in values.iter().enumerate() {
            let tile = value
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| format!("editor tile {i} is not a byte"))?;
            let x = x0 + (i % width) as i32;
            let y = y0 + (i / width) as i32;
            tiles[y as usize * MAP_W + x as usize] = tile;
        }

        let bounds = (x0, y0, x1, y1);
        let player_start = json
            .get("player_start")
            .and_then(serde_json::Value::as_array)
            .and_then(|p| {
                let x = p.first()?.as_i64()? as i32;
                let y = p.get(1)?.as_i64()? as i32;
                Some((x + x0, y + y0))
            })
            .unwrap_or_else(|| find_open_tile(&tiles, bounds).unwrap_or((x0 + 2, y0 + 2)));
        let player_start = (player_start.0.clamp(x0, x1), player_start.1.clamp(y0, y1));

        let mut goals = Vec::new();
        if let Some(list) = json.get("goals").and_then(serde_json::Value::as_array) {
            for (i, g) in list.iter().enumerate() {
                let x = g
                    .get("x")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or_else(|| format!("goal {i} has no x"))? as i32
                    + x0;
                let y = g
                    .get("y")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or_else(|| format!("goal {i} has no y"))? as i32
                    + y0;
                let warp = g
                    .get("warp")
                    .and_then(serde_json::Value::as_u64)
                    .map(|v| v as usize);
                goals.push(Goal {
                    x: x.clamp(x0, x1),
                    y: y.clamp(y0, y1),
                    warp,
                    secret: g
                        .get("secret")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                });
            }
        }

        let mut monsters = Vec::new();
        if let Some(list) = json.get("monsters").and_then(serde_json::Value::as_array) {
            for (i, m) in list.iter().enumerate() {
                let x = m
                    .get("x")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or_else(|| format!("monster {i} has no x"))? as i32
                    + x0;
                let y = m
                    .get("y")
                    .and_then(serde_json::Value::as_i64)
                    .ok_or_else(|| format!("monster {i} has no y"))? as i32
                    + y0;
                let kind = m
                    .get("kind")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or_else(|| format!("monster {i} has no kind"))?
                    .min(7) as u8;
                let centered = m
                    .get("centered")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                // Centered editor monsters keep their whole footprint inside
                // the level even when clicked close to an edge.
                let margin = if centered {
                    MonsterSpawn::size(kind) / 2
                } else {
                    0
                };
                monsters.push(MonsterSpawn {
                    x: x.clamp(
                        x0 + margin.min((x1 - x0) / 2),
                        x1 - margin.min((x1 - x0) / 2),
                    ),
                    y: y.clamp(
                        y0 + margin.min((y1 - y0) / 2),
                        y1 - margin.min((y1 - y0) / 2),
                    ),
                    kind,
                    centered,
                    custom: m
                        .get("custom")
                        .and_then(serde_json::Value::as_u64)
                        .map(|v| v.min(255) as u8),
                });
            }
        }

        Ok(Level {
            tiles,
            player_start,
            goals,
            monsters,
            bounds,
            cell_scale: json
                .get("cell_scale")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(1)
                .clamp(1, 4) as i32,
        })
    }

    pub fn to_editor_json(&self, title: &str) -> Result<String, String> {
        serde_json::to_string_pretty(&self.to_editor_value(title))
            .map_err(|e| format!("failed to encode editor level: {e}"))
    }

    pub fn from_editor_json(bytes: &[u8]) -> Result<Level, String> {
        let json: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("invalid editor level JSON: {e}"))?;
        Self::from_editor_value(&json)
    }

    #[inline]
    pub fn tile(&self, x: i32, y: i32) -> u8 {
        let (x0, y0, x1, y1) = self.bounds;
        if x < x0 || y < y0 || x > x1 || y > y1 {
            return T_WALL_FIRST;
        }
        self.tiles[y as usize * MAP_W + x as usize]
    }

    #[inline]
    pub fn set_tile(&mut self, x: i32, y: i32, t: u8) {
        let (x0, y0, x1, y1) = self.bounds;
        if x >= x0 && y >= y0 && x <= x1 && y <= y1 {
            self.tiles[y as usize * MAP_W + x as usize] = t;
        }
    }

    /// Solidity for walking, line of sight and "is this a wall block" art.
    /// Items and the (already blanked) goal tokens are the only exceptions.
    #[inline]
    pub fn is_solid_tile(t: u8) -> bool {
        t != T_FLOOR && !Self::is_item_tile(t) && !is_goal_token(t)
    }

    #[inline]
    pub fn is_solid(&self, x: i32, y: i32) -> bool {
        Self::is_solid_tile(self.tile(x, y))
    }

    /// Destructible cracked wall (`0x88..0x91`).
    #[inline]
    pub fn is_breakable(t: u8) -> bool {
        (T_CRACKED_FIRST..=T_CRACKED_LAST).contains(&t)
    }

    #[inline]
    pub fn is_door(t: u8) -> bool {
        t == T_DOOR_V || t == T_DOOR_H
    }

    #[inline]
    pub fn is_item_tile(t: u8) -> bool {
        matches!(t, T_POTION | T_SCROLL | T_KEY | T_CHEST)
    }

    /// Does this tile stop a projectile? Cracked walls are handled by the
    /// shot code (the shot destroys them and may continue).
    #[inline]
    pub fn blocks_shot(t: u8) -> bool {
        Self::is_solid_tile(t) && !Self::is_breakable(t)
    }

    /// Item sprite index: 0 potion, 1 scroll, 2 key, 3 chest.
    #[inline]
    pub fn item_kind(t: u8) -> Option<u8> {
        match t {
            T_POTION => Some(0),
            T_SCROLL => Some(1),
            T_KEY => Some(2),
            T_CHEST => Some(3),
            _ => None,
        }
    }

    /// Wall tiles below 0x80 are used by the original levels to engrave
    /// lowercase text into large wall blocks ("abandon hope all ye who
    /// enter" on level 1). They are solid, but remember the letter.
    #[allow(dead_code)] // exercised by the level one engraving test
    #[inline]
    pub fn engraving(t: u8) -> Option<u8> {
        if t < 0x80 { Some(t) } else { None }
    }
}

fn tile_at(tiles: &[u8], x: i32, y: i32) -> u8 {
    if x < 0 || y < 0 || x >= MAP_W as i32 || y >= MAP_H as i32 {
        T_WALL_FIRST
    } else {
        tiles[y as usize * MAP_W + x as usize]
    }
}

/// The source subtracts 161 from the tile to recover an ASCII digit, so
/// `'0'..'9'` are tiles `0xD1..0xDA` (209..218).
fn warp_digit(t: u8) -> usize {
    if (T_WARP_DIGIT_FIRST..=T_WARP_DIGIT_LAST).contains(&t) {
        (t - T_WARP_DIGIT_FIRST) as usize
    } else {
        0
    }
}

fn find_open_tile(tiles: &[u8], bounds: (i32, i32, i32, i32)) -> Option<(i32, i32)> {
    let (x0, y0, x1, y1) = bounds;
    for y in y0 + 1..y1 {
        for x in x0 + 1..x1 {
            if !Level::is_solid_tile(tile_at(tiles, x, y)) {
                return Some((x, y));
            }
        }
    }
    None
}

/// Shortest floor route between two points. Used before any Watabou door is
/// locked, so it finds the natural start-to-exit artery through the export.
fn floor_path(
    tiles: &[u8],
    from: (i32, i32),
    to: (i32, i32),
    bounds: (i32, i32, i32, i32),
) -> Option<Vec<(i32, i32)>> {
    use std::collections::VecDeque;
    let (x0, y0, x1, y1) = bounds;
    let idx = |x: i32, y: i32| y as usize * MAP_W + x as usize;
    if from.0 < x0
        || from.1 < y0
        || from.0 > x1
        || from.1 > y1
        || to.0 < x0
        || to.1 < y0
        || to.0 > x1
        || to.1 > y1
    {
        return None;
    }
    let mut prev = vec![None; MAP_LEN];
    let mut seen = vec![false; MAP_LEN];
    let mut queue = VecDeque::new();
    seen[idx(from.0, from.1)] = true;
    queue.push_back(from);
    while let Some((x, y)) = queue.pop_front() {
        if (x, y) == to {
            let mut path = Vec::new();
            let mut node = to;
            loop {
                path.push(node);
                if node == from {
                    break;
                }
                node = prev[idx(node.0, node.1)]?;
            }
            path.reverse();
            return Some(path);
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < x0 || ny < y0 || nx > x1 || ny > y1 {
                continue;
            }
            let i = idx(nx, ny);
            if seen[i] || Level::is_solid_tile(tile_at(tiles, nx, ny)) {
                continue;
            }
            seen[i] = true;
            prev[i] = Some((x, y));
            queue.push_back((nx, ny));
        }
    }
    None
}

#[inline]
fn is_goal_token(t: u8) -> bool {
    matches!(t, T_PLAYER | T_TELEPORTER | T_SECRET_GATE)
}

// `build.rs` embeds the decoded JSON grids in `assets/original/`, keeping the
// binary self contained without shipping the binary .CAT container.
mod original_assets {
    include!(concat!(env!("OUT_DIR"), "/original_levels.rs"));
}
use original_assets::{ORIGINAL_LEVEL_COUNT, ORIGINAL_LEVELS};

pub const LEVEL_COUNT: usize = ORIGINAL_LEVEL_COUNT;

pub fn load_level(index: usize) -> Result<Level, String> {
    if ORIGINAL_LEVELS.is_empty() {
        return Err("no original level JSON assets embedded".into());
    }
    let raw = ORIGINAL_LEVELS[index % ORIGINAL_LEVELS.len()];
    Level::from_json(raw).map_err(|e| format!("level{}.json: {}", index + 1, e))
}

// ---------------------------------------------------------------------------
// Editor-created levels
// ---------------------------------------------------------------------------

/// Saved editor levels live outside the embedded original/Watabou assets, so
/// editing a bundled level can never change the shipped data.
pub fn custom_level_dir() -> PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("assets")
        .join("custom")
}

/// Sorted list of `assets/custom/*.json` files.
pub fn custom_level_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(custom_level_dir()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub fn custom_level_count() -> usize {
    custom_level_files().len()
}

fn custom_level_title(path: &Path) -> String {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|json| {
            json.get("title")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("CUSTOM")
                .to_string()
        })
}

pub fn custom_level_name(index: usize) -> String {
    custom_level_files()
        .get(index)
        .map(|p| custom_level_title(p))
        .unwrap_or_else(|| "--".to_string())
}

pub fn load_custom_level(index: usize) -> Result<Level, String> {
    let path = custom_level_files()
        .get(index)
        .cloned()
        .ok_or_else(|| "no saved editor level at that index".to_string())?;
    let bytes =
        std::fs::read(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    Level::from_editor_json(&bytes)
}

/// Write a new custom level. Existing files are never overwritten: repeated
/// saves create `NAME_2.json`, `NAME_3.json`, and so on.
pub fn save_custom_level(title: &str, level: &Level) -> Result<PathBuf, String> {
    let dir = custom_level_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    let clean: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    let base = if clean.is_empty() {
        "LEVEL".to_string()
    } else {
        clean
    };
    let mut path = dir.join(format!("{base}.json"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.json"));
        n += 1;
    }
    let json = level.to_editor_json(title)?;
    std::fs::write(&path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(path)
}

// The npm asset step downloads these before `cargo build`; `build.rs` turns
// them into this table. An empty table is valid and selects the internal
// generator fallback in `watabou_campaign_level`.
mod watabou_assets {
    include!(concat!(env!("OUT_DIR"), "/watabou_assets.rs"));
}
use watabou_assets::WATABOU_DUNGEONS;

pub fn watabou_level_count() -> usize {
    WATABOU_DUNGEONS.len()
}

/// SplitMix64 finaliser. Small, dependency free and well distributed enough to
/// turn a typed seed plus a level index into a stable pool entry.
fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn put_tile(tiles: &mut [u8], x: i32, y: i32, tile: u8) {
    if x >= 0 && y >= 0 && x < MAP_W as i32 && y < MAP_H as i32 {
        tiles[y as usize * MAP_W + x as usize] = tile;
    }
}

fn json_i32(value: &serde_json::Value, key: &str) -> Option<i32> {
    value.get(key)?.as_i64().and_then(|n| i32::try_from(n).ok())
}

fn json_f32(value: &serde_json::Value, key: &str) -> Option<f32> {
    value.get(key)?.as_f64().map(|n| n as f32)
}

#[derive(Clone, Copy)]
struct WatabouDoor {
    x: i32,
    y: i32,
    dir_x: i32,
    dir_y: i32,
}

/// A Watabou door after scaling into Catacomb tiles. Most of these stay open;
/// at most one becomes a locked Catacomb door run.
#[derive(Clone, Copy)]
struct MappedDoor {
    block: Rect,
    vertical: bool,
}

#[derive(Clone, Copy)]
struct WatabouPoint {
    x: i32,
    y: i32,
}

/// Convert one exported One Page Dungeon into a Catacomb level.
///
/// Watabou's `rects` contain room interiors plus one-cell door squares. We
/// scale the layout into the all-wall 256x256 runtime map, leave Watabou
/// doorways open, optionally lock one route door with a key in the start room,
/// then scatter original items and monsters through the enlarged rooms. Every
/// Watabou dungeon uses Large density; the generated title/story is ignored.
pub fn load_watabou_asset(index: usize, level_index: usize) -> Result<Level, String> {
    let bytes = *WATABOU_DUNGEONS
        .get(index)
        .ok_or_else(|| format!("Watabou asset {index} is not in the compiled pool"))?;
    let json: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("watabou asset {index}: {e}"))?;
    let size = DungeonSize::Large;

    let rects = json
        .get("rects")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("watabou asset {index}: missing rects"))?;

    let mut rooms: Vec<(Rect, bool)> = Vec::new();
    let mut door_cells: Vec<WatabouPoint> = Vec::new();
    for rect in rects {
        let (x, y) = match (json_i32(rect, "x"), json_i32(rect, "y")) {
            (Some(x), Some(y)) => (x, y),
            _ => continue,
        };
        let (w, h) = match (json_i32(rect, "w"), json_i32(rect, "h")) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
            _ => continue,
        };
        let ending = rect
            .get("ending")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if w > 1 || h > 1 {
            rooms.push((Rect { x, y, w, h }, ending));
        } else {
            door_cells.push(WatabouPoint { x, y });
        }
    }
    if rooms.is_empty() {
        return Err(format!("watabou asset {index}: no rooms"));
    }

    let mut doors = Vec::new();
    for door in json
        .get("doors")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        let (x, y) = match (json_i32(door, "x"), json_i32(door, "y")) {
            (Some(x), Some(y)) => (x, y),
            _ => continue,
        };
        let dir = door.get("dir");
        let dir_x = dir.and_then(|d| json_i32(d, "x")).unwrap_or(0);
        let dir_y = dir.and_then(|d| json_i32(d, "y")).unwrap_or(0);
        doors.push(WatabouDoor { x, y, dir_x, dir_y });
    }

    let mut columns = Vec::new();
    for col in json
        .get("columns")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(x), Some(y)) = (json_f32(col, "x"), json_f32(col, "y")) {
            columns.push(WatabouPoint {
                x: x.round() as i32,
                y: y.round() as i32,
            });
        }
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut note = |x: i32, y: i32| {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    for (r, _) in &rooms {
        note(r.x, r.y);
        note(r.x + r.w - 1, r.y + r.h - 1);
    }
    for p in &door_cells {
        note(p.x, p.y);
    }
    for door in &doors {
        note(door.x, door.y);
    }
    for p in &columns {
        note(p.x, p.y);
    }

    let extent_w = max_x - min_x + 1;
    let extent_h = max_y - min_y + 1;
    // Scale the whole layout by an integer factor so a one-cell Watabou room
    // becomes a 2x2..4x4 Catacomb room instead of a cramped one-tile shaft.
    let mut scale = WATABOU_MAX_SCALE;
    while scale > 1 && (extent_w * scale > MAP_W as i32 - 2 || extent_h * scale > MAP_H as i32 - 2)
    {
        scale -= 1;
    }
    let scaled_w = extent_w * scale;
    let scaled_h = extent_h * scale;
    if scaled_w > MAP_W as i32 - 2 || scaled_h > MAP_H as i32 - 2 {
        return Err(format!(
            "watabou asset {index}: layout {extent_w}x{extent_h} does not fit the map"
        ));
    }
    let ox = (MAP_W as i32 - scaled_w) / 2;
    let oy = (MAP_H as i32 - scaled_h) / 2;
    // Include one tile of wall around the scaled floor so the camera can show
    // a closed border without wandering into unused padding.
    let bounds = (ox - 1, oy - 1, ox + scaled_w, oy + scaled_h);
    let mx = |x: i32| ox + (x - min_x) * scale;
    let my = |y: i32| oy + (y - min_y) * scale;

    let mut tiles = vec![T_WALL_FIRST; MAP_LEN];

    let mapped: Vec<(Rect, bool)> = rooms
        .iter()
        .map(|&(r, ending)| {
            let r = Rect {
                x: mx(r.x),
                y: my(r.y),
                w: r.w * scale,
                h: r.h * scale,
            };
            (r, ending)
        })
        .collect();

    for (r, _) in &mapped {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                put_tile(&mut tiles, x, y, T_FLOOR);
            }
        }
    }
    for p in &door_cells {
        let (x, y) = (mx(p.x), my(p.y));
        for yy in y..y + scale {
            for xx in x..x + scale {
                put_tile(&mut tiles, xx, yy, T_FLOOR);
            }
        }
    }
    // Watabou doors describe decorative doorways as well as gates. Start with
    // every one open; below we lock at most one that actually sits on the
    // start-to-exit route. Door cells have already been carved as floor.
    let mapped_doors: Vec<MappedDoor> = doors
        .iter()
        .map(|door| MappedDoor {
            block: Rect {
                x: mx(door.x),
                y: my(door.y),
                w: scale,
                h: scale,
            },
            vertical: door.dir_x.abs() >= door.dir_y.abs(),
        })
        .collect();
    // Columns are drawn as decoration by Watabou; making them solid would
    // pinch several doorways shut (room interiors are only a few cells wide),
    // so they are used for bounds/fingerprinting but not for collision.

    // The pool entry and campaign position are enough to make every layout's
    // item/monster placement stable, so no user-facing seed is needed.
    let placement = (index as u64 ^ 0xA5A5_1234_5678_9ABC)
        .wrapping_add((level_index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut rng = Rng::new(mix64(placement));
    let (ending, _) = mapped
        .iter()
        .find(|&&(_, ending)| ending)
        .copied()
        .unwrap_or(mapped[mapped.len() - 1]);
    let goal_hint = ending.center();

    let mut start_order = mapped.iter().map(|&(r, _)| r).collect::<Vec<_>>();
    start_order.sort_by_key(|r| {
        let (x, y) = r.center();
        std::cmp::Reverse((x - goal_hint.0).abs() + (y - goal_hint.1).abs())
    });
    let mut start = None;
    let mut start_room = None;
    for room in &start_order {
        if let Some(spot) = find_spot_in_room(
            &tiles,
            &mut rng,
            *room,
            2,
            &mut Vec::new(),
            Some((goal_hint, 8.0)),
        ) {
            start = Some(spot);
            start_room = Some(*room);
            break;
        }
    }
    let (px, py) = start
        .or_else(|| find_open_tile(&tiles, bounds))
        .unwrap_or(goal_hint);
    let start_region = start_room.unwrap_or(ending);

    // Only the occupied footprints are reserved. A 3x3 halo would consume
    // entire rooms in compact Watabou exports and leave nowhere to spawn.
    let mut taken = vec![(px, py, 2, 2)];

    // The natural route is used both for the optional locked door and to pace
    // monster difficulty: early rooms stay light, the exit gets the heavies.
    let route = floor_path(&tiles, (px, py), goal_hint, bounds);

    // Pick one door on the natural route, preferring the one furthest along it
    // so the key in the start room still has to be found and carried there.
    let mut locked: Option<MappedDoor> = None;
    if !mapped_doors.is_empty() {
        if let Some(path) = &route {
            let mut furthest = -1i32;
            for (step, &(x, y)) in path.iter().enumerate() {
                for door in &mapped_doors {
                    let r = door.block;
                    if x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h {
                        let step = step as i32;
                        if step > furthest {
                            furthest = step;
                            locked = Some(*door);
                        }
                    }
                }
            }
        }
    }
    // Never lock a door without a reachable key. The start room is always
    // reachable, so a key there is guaranteed to be findable before the door.
    let key_spot = if locked.is_some() {
        find_key_spot(&tiles, &mut rng, start_region, (px, py), &mut taken.clone())
    } else {
        None
    };
    if key_spot.is_none() {
        locked = None;
    }
    if let Some((kx, ky)) = key_spot {
        taken.push((kx, ky, 1, 1));
        put_tile(&mut tiles, kx, ky, T_KEY);
    }

    let (gx, gy) = find_spot_in_room(&tiles, &mut rng, ending, 1, &mut taken, None)
        .filter(|&(x, y)| !Level::is_solid_tile(tiles[y as usize * MAP_W + x as usize]))
        .unwrap_or(goal_hint);
    put_tile(&mut tiles, gx, gy, T_TELEPORTER);
    taken.push((gx, gy, 1, 1));

    if let Some(door) = locked {
        let r = door.block;
        if door.vertical {
            // `dir` crosses east/west: a vertical door plane spans the scaled
            // corridor height so the wider passage cannot be walked around.
            let column = r.x + scale / 2;
            for yy in r.y..r.y + r.h {
                put_tile(&mut tiles, column, yy, T_DOOR_V);
            }
        } else {
            let row = r.y + scale / 2;
            for xx in r.x..r.x + r.w {
                put_tile(&mut tiles, xx, row, T_DOOR_H);
            }
        }
    }

    let mut item_rooms = mapped
        .iter()
        .map(|&(r, _)| r)
        .filter(|r| r.center() != (px, py) && r.center() != (gx, gy))
        .collect::<Vec<_>>();
    if item_rooms.is_empty() {
        item_rooms = mapped.iter().map(|&(r, _)| r).collect();
    }
    rng.shuffle(&mut item_rooms);

    let mut items = vec![T_CHEST];
    items.extend(std::iter::repeat(T_POTION).take(2 + level_index / 3));
    items.extend(std::iter::repeat(T_SCROLL).take(1 + level_index / 4));
    if size == DungeonSize::Large {
        items.push(T_CHEST);
    }
    for (i, tile) in items.into_iter().enumerate() {
        let room = item_rooms[i % item_rooms.len()];
        if let Some((x, y)) =
            find_spot_in_room(&tiles, &mut rng, room, 1, &mut taken, Some(((px, py), 5.0)))
        {
            put_tile(&mut tiles, x, y, tile);
        }
    }

    // Watabou maps are much larger than the original 64x64 levels, so they can
    // carry the same monster population the original campaign used. Keep the
    // start room empty and grow the threat along the start-to-exit route:
    // small creatures first, mid-tier ones in the middle, dragons/gargoyles
    // only near the exit.
    const SAFE_START_RADIUS: f32 = 12.0;
    const LATE_ROOM: f32 = 0.68;
    let monster_count = ORIGINAL_MONSTER_COUNTS[level_index.min(9)];
    let path = route.as_deref().unwrap_or(&[]);
    let mut monster_rooms = mapped
        .iter()
        .filter(|&&(r, _)| r != start_region)
        .map(|&(r, _)| {
            let progress = route_progress(path, r, (px, py), goal_hint);
            (r, progress)
        })
        .collect::<Vec<_>>();
    monster_rooms.sort_by(|a, b| a.1.total_cmp(&b.1));

    let max_large = (2 + (level_index.min(9) / 2)).min(6);
    let mut large_spawns = 0usize;
    let mut monsters = Vec::new();

    for slot in 0..monster_count {
        if monster_rooms.is_empty() {
            break;
        }
        let target = (slot as f32 + 0.5) / monster_count as f32;
        let mut order = (0..monster_rooms.len()).collect::<Vec<_>>();
        order.sort_by(|&a, &b| {
            (monster_rooms[a].1 - target)
                .abs()
                .total_cmp(&(monster_rooms[b].1 - target).abs())
        });

        // Pick the creature for this slot from its position on the route, not
        // from the first available room: that is what makes small enemies come
        // first and the heavy ones appear only towards the exit.
        let mut wanted = watabou_monster_kind(&mut rng, target, level_index);
        loop {
            let footprint = MonsterSpawn::size(wanted);
            let mut placed = false;
            for &ri in &order {
                let (room, progress) = monster_rooms[ri];
                let (cx, cy) = room.center();
                let far_from_start = {
                    let dx = cx - px;
                    let dy = cy - py;
                    (dx * dx + dy * dy) as f32 >= SAFE_START_RADIUS * SAFE_START_RADIUS
                };
                if footprint >= 4
                    && (progress < LATE_ROOM || !far_from_start || large_spawns >= max_large)
                {
                    continue;
                }
                if let Some((x, y)) = find_spot_in_room(
                    &tiles,
                    &mut rng,
                    room,
                    footprint,
                    &mut taken,
                    Some(((px, py), SAFE_START_RADIUS)),
                ) {
                    // A room can be late on a winding BFS route yet still sit
                    // far from the actual exit tile. Check the spawn itself in
                    // map space so "near the exit" means what the player sees.
                    if footprint >= 4 && !large_spawn_near_exit(x, y, wanted, (px, py), (gx, gy)) {
                        taken.pop(); // undo the candidate footprint
                        continue;
                    }
                    monsters.push(MonsterSpawn {
                        x,
                        y,
                        kind: wanted,
                        centered: false,
                        custom: None,
                    });
                    if footprint >= 4 {
                        large_spawns += 1;
                    }
                    placed = true;
                    break;
                }
            }
            if placed {
                break;
            }
            let Some(smaller) = smaller_monster_kind(wanted) else {
                break;
            };
            wanted = smaller;
        }
    }

    // Compact three-room dungeons can leave no valid room for the normal pass.
    // Keep the same safe-start rule and guarantee at least one wandering goblin.
    if monsters.is_empty() {
        let mut reserved = vec![(px, py, 2, 2), (gx, gy, 1, 1)];
        for &(room, _) in &monster_rooms {
            if let Some((x, y)) = find_spot_in_room(
                &tiles,
                &mut rng,
                room,
                2,
                &mut reserved,
                Some(((px, py), SAFE_START_RADIUS)),
            ) {
                monsters.push(MonsterSpawn {
                    x,
                    y,
                    kind: 0,
                    centered: false,
                    custom: None,
                });
                break;
            }
        }
    }
    if monsters.is_empty() {
        let safe_sq = SAFE_START_RADIUS * SAFE_START_RADIUS;
        'search: for y in 1..MAP_H as i32 - 2 {
            for x in 1..MAP_W as i32 - 2 {
                let dx = x - px;
                let dy = y - py;
                if (dx * dx + dy * dy) as f32 >= safe_sq && can_place(&tiles, x, y, 2) {
                    monsters.push(MonsterSpawn {
                        x,
                        y,
                        kind: 0,
                        centered: false,
                        custom: None,
                    });
                    break 'search;
                }
            }
        }
    }

    Ok(Level {
        tiles,
        player_start: (px, py),
        goals: vec![Goal {
            x: gx,
            y: gy,
            warp: None,
            secret: false,
        }],
        monsters,
        bounds,
        cell_scale: scale,
    })
}

/// WATABOU campaign entry point. Uses the fetched pool when the asset build step
/// has run; otherwise the internal generator keeps plain `cargo run` usable.
/// ORIGINAL mode never calls this. The geometry and contents of a level depend
/// only on its index, and every level uses Large density.
pub fn watabou_campaign_level(level_index: usize) -> Level {
    let pool_size = watabou_level_count();
    if pool_size > 0 {
        // The LEVEL row is a direct pool index, so every fetched dungeon is
        // selectable and its contents stay the same from run to run.
        let index = level_index % pool_size;
        match load_watabou_asset(index, level_index) {
            Ok(level) => return level,
            Err(error) => eprintln!("{error}; falling back to the internal generator"),
        }
    }
    let fallback_seed = mix64(level_index as u64 ^ 0x5741_42A0_19C8_D3E7);
    generate_level(fallback_seed, level_index, DungeonSize::Large)
}

/// How much of the 64x64 source region a procedural campaign uses. This is a real
/// generator parameter, not just a different monster count: each size changes
/// the partition depth, room dimensions and the region the BSP tree fills.
/// Watabou levels always select `Large`; the other variants remain for the
/// internal generator's own tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub enum DungeonSize {
    Small,
    Medium,
    Large,
}

impl DungeonSize {
    #[cfg_attr(not(test), allow(dead_code))]
    pub const ALL: [DungeonSize; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Inclusive bounds inside the 64x64 source region. Small and medium leave blank
    /// wall border so the size change is obvious when the level starts.
    fn bounds(self) -> (i32, i32, i32, i32) {
        match self {
            Self::Small => (14, 14, 49, 49),
            Self::Medium => (8, 8, 55, 55),
            Self::Large => (2, 2, 61, 61),
        }
    }

    fn min_leaf(self) -> i32 {
        match self {
            Self::Small | Self::Medium => 9,
            Self::Large => 10,
        }
    }

    fn max_depth(self) -> u32 {
        match self {
            Self::Small => 4,
            Self::Medium | Self::Large => 5,
        }
    }

    fn extra_links(self) -> usize {
        match self {
            Self::Small => 1,
            Self::Medium => 2,
            Self::Large => 3,
        }
    }

    fn base_monsters(self) -> usize {
        match self {
            Self::Small => 6,
            Self::Medium => 9,
            Self::Large => 12,
        }
    }

    fn monsters_per_level(self) -> usize {
        match self {
            Self::Small => 1,
            Self::Medium | Self::Large => 2,
        }
    }

    /// Natural caverns are generated alongside the built dungeon, like DF's
    /// separate cave layers. They are deliberately small on the 64x64 source
    /// region so the BSP rooms still read as constructed architecture.
    fn cave_count(self) -> usize {
        match self {
            Self::Small => 1,
            Self::Medium => 2,
            Self::Large => 3,
        }
    }

    /// Rough target used by the rejection/scoring pass so one size cannot win
    /// simply by carving an accidental arena.
    fn target_floors(self) -> usize {
        let (min_x, min_y, max_x, max_y) = self.bounds();
        ((max_x - min_x + 1) * (max_y - min_y + 1) / 3) as usize
    }
}

/// Deterministic PRNG used only for level layouts. Xorshift keeps the generator
/// dependency free and makes a seed reproducible across runs and platforms.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    /// Float helper for interpolated mesh fields and corridor bends.
    fn unit(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
    }

    fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn center(self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// A seeded value-noise mesh, the same broad idea as DF's terrain meshes: set
/// random values on a coarse lattice, then interpolate them smoothly so nearby
/// tiles belong to the same geological "patch" instead of flickering.
struct Field {
    cells: usize,
    values: Vec<f32>,
}

impl Field {
    fn new(rng: &mut Rng, cells: usize) -> Field {
        let mut values = Vec::with_capacity((cells + 1) * (cells + 1));
        for _ in 0..((cells + 1) * (cells + 1)) {
            values.push(rng.unit());
        }
        Field { cells, values }
    }

    fn sample(&self, x: i32, y: i32) -> f32 {
        // The internal generator still fills one 64x64 source region; the
        // bigger runtime canvas is padding, so keep the mesh scale source-based.
        let span = CAT_W as f32 / self.cells as f32;
        let fx = (x as f32 / span).clamp(0.0, self.cells as f32);
        let fy = (y as f32 / span).clamp(0.0, self.cells as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.cells);
        let y1 = (y0 + 1).min(self.cells);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let sx = tx * tx * (3.0 - 2.0 * tx);
        let sy = ty * ty * (3.0 - 2.0 * ty);
        let at = |xx: usize, yy: usize| self.values[yy * (self.cells + 1) + xx];
        let top = at(x0, y0) * (1.0 - sx) + at(x1, y0) * sx;
        let bottom = at(x0, y1) * (1.0 - sx) + at(x1, y1) * sx;
        top * (1.0 - sy) + bottom * sy
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RoomKind {
    Hall,
    Vault,
    Den,
    Store,
    Cavern,
}

#[derive(Clone, Copy)]
struct Room {
    rect: Rect,
    kind: RoomKind,
    /// True when this room sits on the wide start-to-exit artery, so a dragon
    /// can actually reach it.
    wide: bool,
}

fn carve_rect(tiles: &mut [u8], x: i32, y: i32, w: i32, h: i32) {
    for yy in y..y + h {
        for xx in x..x + w {
            if xx > 0 && yy > 0 && (xx as usize) < MAP_W - 1 && (yy as usize) < MAP_H - 1 {
                tiles[yy as usize * MAP_W + xx as usize] = T_FLOOR;
            }
        }
    }
}

/// Carve a dogleg corridor. `bend` moves the elbow along the horizontal span,
/// so two links between the same rooms do not look like identical Ls. The
/// start-to-exit artery uses width 5 for dragons; side passages are narrower.
fn carve_corridor(tiles: &mut [u8], from: (i32, i32), to: (i32, i32), width: i32, bend: f32) {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let half = width / 2;
    let bx = x0 + ((x1 - x0) as f32 * bend).round() as i32;
    if bx != x0 {
        carve_rect(tiles, x0.min(bx), y0 - half, (bx - x0).abs() + 1, width);
    }
    if y0 != y1 {
        carve_rect(tiles, bx - half, y0.min(y1), width, (y1 - y0).abs() + 1);
    }
    if bx != x1 {
        carve_rect(tiles, bx.min(x1), y1 - half, (x1 - bx).abs() + 1, width);
    }
}

/// Random-walk a few narrow nubs off a BSP leaf's core room. This keeps a
/// rectangular inner area for reliable item/monster placement while breaking up
/// the rigid box silhouette without turning every leaf into one open blob.
fn carve_room_detail(tiles: &mut [u8], rng: &mut Rng, region: Rect, room: Rect) {
    let steps = 3 + (room.w * room.h) / 40;
    let mut x = room.x + rng.below(room.w as usize) as i32;
    let mut y = room.y + rng.below(room.h as usize) as i32;
    let (lo_x, hi_x) = (region.x + 1, region.x + region.w - 2);
    let (lo_y, hi_y) = (region.y + 1, region.y + region.h - 2);
    for i in 0..steps {
        x = (x + rng.below(3) as i32 - 1).clamp(lo_x, hi_x);
        y = (y + rng.below(3) as i32 - 1).clamp(lo_y, hi_y);
        if i % 2 == 0 {
            carve_rect(tiles, x, y, 2, 1);
        } else {
            carve_rect(tiles, x, y, 1, 2);
        }
    }
}

/// Grow an irregular natural cavern, like DF's cave sites: a solid 3x3 core
/// for placement plus a wandering tunnel blob, connected to the built dungeon
/// by a separate narrow crawlway.
fn carve_cave(
    tiles: &mut [u8],
    rng: &mut Rng,
    bounds: (i32, i32, i32, i32),
    avoid: [(i32, i32); 2],
) -> Rect {
    let (min_x, min_y, max_x, max_y) = bounds;
    let mut cx = rng.range((min_x + 6) as usize, (max_x - 6) as usize) as i32;
    let mut cy = rng.range((min_y + 6) as usize, (max_y - 6) as usize) as i32;
    for _ in 0..40 {
        let clear = avoid
            .iter()
            .all(|&(ax, ay)| (cx - ax).abs() + (cy - ay).abs() >= 10);
        if clear {
            break;
        }
        cx = rng.range((min_x + 6) as usize, (max_x - 6) as usize) as i32;
        cy = rng.range((min_y + 6) as usize, (max_y - 6) as usize) as i32;
    }
    let core = Rect {
        x: cx - 1,
        y: cy - 1,
        w: 3,
        h: 3,
    };
    carve_rect(tiles, core.x, core.y, core.w, core.h);

    let radius = rng.range(5, 8) as i32;
    let mut x = cx;
    let mut y = cy;
    for _ in 0..(45 + rng.below(30)) {
        let nx = x + rng.below(3) as i32 - 1;
        let ny = y + rng.below(3) as i32 - 1;
        if (nx - cx).abs() + (ny - cy).abs() > radius {
            continue;
        }
        x = nx.clamp(min_x + 1, max_x - 1);
        y = ny.clamp(min_y + 1, max_y - 1);
        carve_rect(tiles, x, y, 2, 2);
    }
    core
}

/// Recursively split a region and carve one room per leaf. Corridors are
/// recorded as edges instead of carved immediately: once the entrance and exit
/// are known, the edges on their tree path become the wide artery and the rest
/// stay narrow side passages. Returns the half-open `rooms` range owned by this
/// subtree, which keeps sibling connections unambiguous.
fn build_bsp(
    tiles: &mut [u8],
    rng: &mut Rng,
    region: Rect,
    depth: u32,
    size: DungeonSize,
    rooms: &mut Vec<Room>,
    edges: &mut Vec<(usize, usize)>,
) -> (usize, usize) {
    let min_leaf = size.min_leaf();
    let can_split_vertically = region.w >= min_leaf * 2 + 1;
    let can_split_horizontally = region.h >= min_leaf * 2 + 1;

    if depth >= size.max_depth() || (!can_split_vertically && !can_split_horizontally) {
        // Leave a two-tile margin so a 5x5 dragon still fits inside the room.
        let max_w = (region.w - 4).max(6);
        let max_h = (region.h - 4).max(6);
        let span_w = max_w.min(10);
        let span_h = max_h.min(10);
        let mut w = rng.range(6.min(span_w) as usize, span_w as usize) as i32;
        let mut h = rng.range(6.min(span_h) as usize, span_h as usize) as i32;
        // DF's sites are not all the same footprint: mix squares, galleries and
        // tall shafts instead of a wall of equally sized boxes.
        match rng.below(3) {
            0 => h = h.min((w / 2).max(6)).max(6.min(max_h)),
            1 => w = w.min((h / 2).max(6)).max(6.min(max_w)),
            _ => {}
        }
        let x = region.x + 2 + rng.below((region.w - w - 3).max(1) as usize) as i32;
        let y = region.y + 2 + rng.below((region.h - h - 3).max(1) as usize) as i32;
        let rect = Rect { x, y, w, h };
        carve_rect(tiles, x, y, w, h);
        carve_room_detail(tiles, rng, region, rect);
        let index = rooms.len();
        rooms.push(Room {
            rect,
            kind: RoomKind::Hall,
            wide: false,
        });
        return (index, index + 1);
    }

    let split_vertically = if can_split_vertically && can_split_horizontally {
        let ratio = region.w as f32 / region.h as f32;
        if ratio > 1.25 {
            true
        } else if ratio < 0.8 {
            false
        } else {
            rng.below(2) == 0
        }
    } else {
        can_split_vertically
    };

    let (first, second) = if split_vertically {
        let split = rng.range(min_leaf as usize, (region.w - min_leaf) as usize) as i32;
        let left = Rect {
            x: region.x,
            y: region.y,
            w: split,
            h: region.h,
        };
        let right = Rect {
            x: region.x + split,
            y: region.y,
            w: region.w - split,
            h: region.h,
        };
        let a = build_bsp(tiles, rng, left, depth + 1, size, rooms, edges);
        let b = build_bsp(tiles, rng, right, depth + 1, size, rooms, edges);
        (a, b)
    } else {
        let split = rng.range(min_leaf as usize, (region.h - min_leaf) as usize) as i32;
        let top = Rect {
            x: region.x,
            y: region.y,
            w: region.w,
            h: split,
        };
        let bottom = Rect {
            x: region.x,
            y: region.y + split,
            w: region.w,
            h: region.h - split,
        };
        let a = build_bsp(tiles, rng, top, depth + 1, size, rooms, edges);
        let b = build_bsp(tiles, rng, bottom, depth + 1, size, rooms, edges);
        (a, b)
    };

    let a = first.0 + rng.below(first.1 - first.0);
    let b = second.0 + rng.below(second.1 - second.0);
    edges.push((a, b));
    (first.0, second.1)
}

fn rects_overlap(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn can_place(tiles: &[u8], x: i32, y: i32, size: i32) -> bool {
    if x < 1 || y < 1 || x + size >= MAP_W as i32 || y + size >= MAP_H as i32 {
        return false;
    }
    for yy in y..y + size {
        for xx in x..x + size {
            if tiles[yy as usize * MAP_W + xx as usize] != T_FLOOR {
                return false;
            }
        }
    }
    true
}

/// Find a placement inside one particular room. Keeping placement room-scoped
/// is what stops every monster from ending up in the same large chamber.
fn find_spot_in_room(
    tiles: &[u8],
    rng: &mut Rng,
    room: Rect,
    size: i32,
    taken: &mut Vec<(i32, i32, i32, i32)>,
    avoid: Option<((i32, i32), f32)>,
) -> Option<(i32, i32)> {
    if room.w < size || room.h < size {
        return None;
    }
    for _ in 0..80 {
        let x = room.x + rng.below((room.w - size + 1) as usize) as i32;
        let y = room.y + rng.below((room.h - size + 1) as usize) as i32;
        if let Some(((ax, ay), min_dist)) = avoid {
            let dx = x as f32 - ax as f32;
            let dy = y as f32 - ay as f32;
            if dx * dx + dy * dy < min_dist * min_dist {
                continue;
            }
        }
        let rect = (x, y, size, size);
        if can_place(tiles, x, y, size) && !taken.iter().any(|&r| rects_overlap(r, rect)) {
            taken.push(rect);
            return Some((x, y));
        }
    }
    None
}

/// Find a key tile inside the start room. The randomised search is tried first;
/// a direct scan guarantees a key even in a very small start room.
fn find_key_spot(
    tiles: &[u8],
    rng: &mut Rng,
    room: Rect,
    start: (i32, i32),
    taken: &mut Vec<(i32, i32, i32, i32)>,
) -> Option<(i32, i32)> {
    if let Some(spot) = find_spot_in_room(tiles, rng, room, 1, taken, Some((start, 2.0))) {
        return Some(spot);
    }
    for y in room.y..room.y + room.h {
        for x in room.x..room.x + room.w {
            if (x, y) == start || Level::is_solid_tile(tile_at(tiles, x, y)) {
                continue;
            }
            let rect = (x, y, 1, 1);
            if taken.iter().any(|&r| rects_overlap(r, rect)) {
                continue;
            }
            taken.push(rect);
            return Some((x, y));
        }
    }
    None
}

/// Edge indices on the tree path between two rooms. BFS over the recorded BSP
/// tree (not the carved floor) keeps this exact even after extra links exist.
fn tree_path(edges: &[(usize, usize)], from: usize, to: usize) -> Vec<usize> {
    let max_node = edges.iter().map(|&(a, b)| a.max(b)).max().unwrap_or(0);
    let n = max_node.max(from).max(to) + 1;
    let mut adj = vec![Vec::new(); n];
    for (i, &(a, b)) in edges.iter().enumerate() {
        adj[a].push((b, i));
        adj[b].push((a, i));
    }
    let mut prev: Vec<Option<(usize, usize)>> = vec![None; n];
    let mut queue = std::collections::VecDeque::new();
    prev[from] = Some((from, usize::MAX));
    queue.push_back(from);
    while let Some(node) = queue.pop_front() {
        if node == to {
            break;
        }
        for &(next, edge) in &adj[node] {
            if prev[next].is_none() {
                prev[next] = Some((node, edge));
                queue.push_back(next);
            }
        }
    }
    if prev[to].is_none() {
        return Vec::new();
    }
    let mut path = Vec::new();
    let mut node = to;
    while node != from {
        let (parent, edge) = prev[node].unwrap();
        path.push(edge);
        node = parent;
    }
    path.reverse();
    path
}

/// Round-robin over map quadrants, like DF scattering sites across a region
/// instead of filling one corner first.
fn interleave_quadrants(rooms: Vec<Room>, rng: &mut Rng, exclude: (i32, i32)) -> Vec<Room> {
    let mut buckets: [Vec<Room>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for room in rooms {
        if room.rect.center() == exclude {
            continue;
        }
        let (x, y) = room.rect.center();
        let q = if y < 32 { 0 } else { 2 } + if x < 32 { 0 } else { 1 };
        buckets[q].push(room);
    }
    for bucket in &mut buckets {
        rng.shuffle(bucket);
    }
    let mut out = Vec::new();
    loop {
        let mut added = false;
        for bucket in &mut buckets {
            if let Some(room) = bucket.pop() {
                out.push(room);
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    out
}

/// Turn some of the solid ring around a room into cracked, sometimes treasure-
/// hiding wall tiles. Because they stay solid, sight lines and routes do not
/// change; shooting them reveals a small DF-style cache.
fn add_cracked_caches(tiles: &mut [u8], rng: &mut Rng, room: Rect) -> usize {
    let mut count = 0;
    for y in (room.y - 1)..=(room.y + room.h) {
        for x in (room.x - 1)..=(room.x + room.w) {
            let ring =
                x == room.x - 1 || x == room.x + room.w || y == room.y - 1 || y == room.y + room.h;
            if !ring || x < 0 || y < 0 || x >= MAP_W as i32 || y >= MAP_H as i32 {
                continue;
            }
            let idx = y as usize * MAP_W + x as usize;
            if tiles[idx] == T_FLOOR || rng.below(100) >= 26 {
                continue;
            }
            tiles[idx] = match rng.below(100) {
                0..=24 => T_CRACKED_FIRST + 7,
                25..=44 => T_CRACKED_FIRST + 8,
                45..=54 => T_CRACKED_FIRST + 9,
                _ => T_CRACKED_FIRST + rng.below(7) as u8,
            };
            count += 1;
        }
    }
    count
}

/// Place a locked door across a straight section of a carved corridor. The
/// run orientation follows the travel axis: a horizontal corridor gets a
/// vertical stack of `T_DOOR_V`, and a vertical corridor gets a horizontal run
/// of `T_DOOR_H`, matching `clear_door_run` in the game.
fn place_corridor_door(
    tiles: &mut [u8],
    from: (i32, i32),
    to: (i32, i32),
    width: i32,
    bend: f32,
    rng: &mut Rng,
) -> bool {
    let (x0, y0) = from;
    let (x1, y1) = to;
    let bx = x0 + ((x1 - x0) as f32 * bend).round() as i32;
    let half = width / 2;

    let mut segments: Vec<(bool, i32, i32, i32)> = Vec::new();
    if bx != x0 {
        segments.push((true, x0.min(bx), x0.max(bx), y0));
    }
    if y0 != y1 {
        segments.push((false, y0.min(y1), y0.max(y1), bx));
    }
    if bx != x1 {
        segments.push((true, bx.min(x1), bx.max(x1), y1));
    }
    segments.sort_by_key(|&(_, lo, hi, _)| std::cmp::Reverse(hi - lo));

    for (horizontal, lo, hi, fixed) in segments {
        if hi - lo < 2 {
            continue;
        }
        let at = rng.range((lo + 1) as usize, (hi - 1) as usize) as i32;
        let coords: Vec<(i32, i32)> = if horizontal {
            (fixed - half..fixed + half).map(|y| (at, y)).collect()
        } else {
            (fixed - half..fixed + half).map(|x| (x, at)).collect()
        };
        if coords.iter().any(|&(x, y)| tile_at(tiles, x, y) != T_FLOOR) {
            continue;
        }
        let door = if horizontal { T_DOOR_V } else { T_DOOR_H };
        for (x, y) in coords {
            let idx = y as usize * MAP_W + x as usize;
            tiles[idx] = door;
        }
        return true;
    }
    false
}

/// Add built-structure details inside a room: pillars in halls, shelving in
/// stores, rubble clumps in dens and a pedestal in vaults. A clear cross
/// through the centre is always left open so corridors and 5x5 monsters can
/// still use the room. Corridors are carved after this step, so they reopen
/// whatever they need. Returns the number of new interior wall tiles.
fn decorate_room(tiles: &mut [u8], rng: &mut Rng, room: Room) -> usize {
    if matches!(room.kind, RoomKind::Cavern) {
        return 0;
    }
    let r = room.rect;
    let (cx, cy) = r.center();
    let lo_x = r.x;
    let hi_x = r.x + r.w - 1;
    let lo_y = r.y;
    let hi_y = r.y + r.h - 1;
    if lo_x >= hi_x || lo_y >= hi_y {
        return 0;
    }

    let mut added = 0;
    let mut paint = |x: i32, y: i32| {
        if x <= 0 || y <= 0 || x >= MAP_W as i32 - 1 || y >= MAP_H as i32 - 1 {
            return;
        }
        let idx = y as usize * MAP_W + x as usize;
        if tiles[idx] == T_FLOOR {
            tiles[idx] = T_WALL_FIRST;
            added += 1;
        }
    };
    // A 5x5 body needs one clear square near the centre; everything outside
    // that square can carry structure without shrinking the usable core.
    let reserved = |x: i32, y: i32| (x - cx).abs() <= 2 && (y - cy).abs() <= 2;

    match room.kind {
        RoomKind::Hall => {
            for _ in 0..(2 + rng.below(3)) {
                let x = rng.range(lo_x as usize, hi_x as usize) as i32;
                let y = rng.range(lo_y as usize, hi_y as usize) as i32;
                if reserved(x, y) {
                    continue;
                }
                let wide = x < hi_x
                    && y < hi_y
                    && !reserved(x + 1, y)
                    && !reserved(x, y + 1)
                    && !reserved(x + 1, y + 1)
                    && rng.below(2) == 0;
                let (w, h) = if wide { (2, 2) } else { (1, 1) };
                for yy in y..y + h {
                    for xx in x..x + w {
                        paint(xx, yy);
                    }
                }
            }
        }
        RoomKind::Store => {
            let vertical = rng.below(2) == 0;
            for lane in 0..(1 + rng.below(2)) {
                if vertical {
                    let x = r.x + 2 + lane as i32 * 3 + rng.below(2) as i32;
                    if x > hi_x || (x - cx).abs() <= 3 {
                        continue;
                    }
                    for y in lo_y..=hi_y {
                        if (y - cy).abs() <= 1 {
                            continue;
                        }
                        paint(x, y);
                        if y < hi_y {
                            paint(x, y + 1);
                        }
                    }
                } else {
                    let y = r.y + 2 + lane as i32 * 3 + rng.below(2) as i32;
                    if y > hi_y || (y - cy).abs() <= 3 {
                        continue;
                    }
                    for x in lo_x..=hi_x {
                        if (x - cx).abs() <= 1 {
                            continue;
                        }
                        paint(x, y);
                        if x < hi_x {
                            paint(x + 1, y);
                        }
                    }
                }
            }
        }
        RoomKind::Den => {
            for _ in 0..(2 + rng.below(3)) {
                let x = rng.range(lo_x as usize, hi_x as usize) as i32;
                let y = rng.range(lo_y as usize, hi_y as usize) as i32;
                if reserved(x, y) {
                    continue;
                }
                let (w, h) = if rng.below(2) == 0 { (3, 2) } else { (2, 3) };
                for yy in y..y + h {
                    for xx in x..x + w {
                        if !reserved(xx, yy) {
                            paint(xx, yy);
                        }
                    }
                }
            }
        }
        RoomKind::Vault => {
            let side = if rng.below(2) == 0 { -1 } else { 1 };
            let x = cx + side * 5;
            let y = cy + rng.below(3) as i32 - 1;
            if x > lo_x && x < hi_x - 1 && (x - cx).abs() > 3 && y > lo_y && y < hi_y - 1 {
                for yy in y..y + 2 {
                    for xx in x..x + 2 {
                        paint(xx, yy);
                    }
                }
                let stub_x = if side > 0 { x - 1 } else { x + 2 };
                for yy in y..y + 2 {
                    paint(stub_x, yy);
                }
            }
        }
        RoomKind::Cavern => {}
    }
    added
}

/// One generated layout plus the metadata the rejection pass scores.
struct Candidate {
    level: Level,
    rooms: usize,
    route_len: usize,
    caves: usize,
    features: usize,
    kinds: usize,
    doors: usize,
    size: DungeonSize,
}

fn build_candidate(seed: u64, level_index: usize, size: DungeonSize) -> Candidate {
    let mut rng = Rng::new(seed);
    let mut tiles = vec![T_WALL_FIRST; MAP_LEN];
    let bounds = size.bounds();

    let mut rooms: Vec<Room> = Vec::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    build_bsp(
        &mut tiles,
        &mut rng,
        Rect {
            x: bounds.0,
            y: bounds.1,
            w: bounds.2 - bounds.0 + 1,
            h: bounds.3 - bounds.1 + 1,
        },
        0,
        size,
        &mut rooms,
        &mut edges,
    );
    let bsp_edge_count = edges.len();
    let mut bends: Vec<f32> = (0..bsp_edge_count).map(|_| rng.unit()).collect();

    // Entrance and exit sit in the two most distant constructed rooms.
    let mut best = (0usize, 1usize, -1i32);
    for i in 0..rooms.len() {
        for j in (i + 1)..rooms.len() {
            let (ax, ay) = rooms[i].rect.center();
            let (bx, by) = rooms[j].rect.center();
            let d = (ax - bx).abs() + (ay - by).abs();
            if d > best.2 {
                best = (i, j, d);
            }
        }
    }
    let (start_idx, goal_idx) = (best.0, best.1);

    // The tree path gets a dragon-width artery; the rest of the BSP tree is
    // narrow, so side rooms feel like separate places rather than one arena.
    let route_edges = tree_path(&edges, start_idx, goal_idx);
    let mut wide = vec![false; rooms.len()];
    wide[start_idx] = true;
    wide[goal_idx] = true;
    for &edge in &route_edges {
        let (a, b) = edges[edge];
        wide[a] = true;
        wide[b] = true;
    }
    for (i, room) in rooms.iter_mut().enumerate() {
        room.wide = wide[i];
    }

    // Assign purpose before decorating: built sites get pillars, shelving,
    // rubble or a treasure pedestal according to their role. Corridors are
    // carved next, so they reopen the routes through these structures.
    rooms[start_idx].kind = RoomKind::Hall;
    rooms[goal_idx].kind = RoomKind::Vault;
    for (i, room) in rooms.iter_mut().enumerate() {
        if i == start_idx || i == goal_idx {
            continue;
        }
        room.kind = if room.wide {
            match rng.below(3) {
                0 => RoomKind::Den,
                1 => RoomKind::Store,
                _ => RoomKind::Hall,
            }
        } else if rng.below(2) == 0 {
            RoomKind::Store
        } else {
            RoomKind::Den
        };
    }
    let mut features = 0usize;
    for room in &rooms {
        features += decorate_room(&mut tiles, &mut rng, *room);
    }

    for (i, &(a, b)) in edges.iter().enumerate() {
        let width = if route_edges.contains(&i) { 5 } else { 2 };
        carve_corridor(
            &mut tiles,
            rooms[a].rect.center(),
            rooms[b].rect.center(),
            width,
            bends[i],
        );
    }

    // A few nearest-neighbour loops. They are narrow crawls, so they create
    // shortcuts and ambush routes for small monsters without flattening the
    // wide route into an open field.
    for _ in 0..size.extra_links() {
        let a = rng.below(rooms.len());
        let b = rng.below(rooms.len());
        if a == b
            || edges
                .iter()
                .any(|&(x, y)| (x == a && y == b) || (x == b && y == a))
        {
            continue;
        }
        let bend = rng.unit();
        edges.push((a, b));
        bends.push(bend);
        carve_corridor(
            &mut tiles,
            rooms[a].rect.center(),
            rooms[b].rect.center(),
            rng.range(1, 2) as i32,
            bend,
        );
    }

    // Natural caverns are independent sites that attach to the built dungeon
    // by a crawlway, the way DF generates cave layers beside constructed sites.
    let avoid = [
        rooms[start_idx].rect.center(),
        rooms[goal_idx].rect.center(),
    ];
    let mut caves = 0usize;
    for _ in 0..size.cave_count() {
        let core = carve_cave(&mut tiles, &mut rng, bounds, avoid);
        let mut nearest = 0usize;
        let mut best_distance = i32::MAX;
        for (i, room) in rooms.iter().enumerate() {
            let (ax, ay) = core.center();
            let (bx, by) = room.rect.center();
            let d = (ax - bx).abs() + (ay - by).abs();
            if d < best_distance {
                best_distance = d;
                nearest = i;
            }
        }
        let cave_index = rooms.len();
        let bend = rng.unit();
        edges.push((cave_index, nearest));
        bends.push(bend);
        rooms.push(Room {
            rect: core,
            kind: RoomKind::Cavern,
            wide: false,
        });
        carve_corridor(
            &mut tiles,
            core.center(),
            rooms[nearest].rect.center(),
            rng.range(1, 2) as i32,
            bend,
        );
        caves += 1;
    }

    // Two interpolated meshes give wall tiles coherent strata instead of
    // per-tile random noise.
    let stone = Field::new(&mut rng, 9);
    let strata = Field::new(&mut rng, 4);
    for y in 0..MAP_H {
        for x in 0..MAP_W {
            let idx = y * MAP_W + x;
            if tiles[idx] == T_FLOOR {
                continue;
            }
            let n =
                stone.sample(x as i32, y as i32) * 0.72 + strata.sample(x as i32, y as i32) * 0.28;
            tiles[idx] = T_WALL_FIRST + (n * 7.0).floor().min(6.0) as u8;
        }
    }
    for room in &rooms {
        if matches!(
            room.kind,
            RoomKind::Vault | RoomKind::Den | RoomKind::Cavern
        ) && rng.below(100) < 70
        {
            add_cracked_caches(&mut tiles, &mut rng, room.rect);
        }
    }

    // Lock some corridors. A key is always placed in the start room, so even a
    // door on the main route is openable before the player needs it. Prefer
    // side-room doors first, then route doors only if the layout has no side
    // branch suitable for a run.
    let desired_doors = 1 + level_index / 4;
    let mut door_edges: Vec<usize> = (0..bsp_edge_count).collect();
    door_edges.sort_by_key(|&i| {
        let (a, b) = edges[i];
        let priority = if route_edges.contains(&i) {
            2
        } else if wide[a] ^ wide[b] {
            0
        } else {
            1
        };
        (priority, i)
    });
    let mut doors = 0usize;
    for i in door_edges {
        if doors >= desired_doors {
            break;
        }
        let (a, b) = edges[i];
        let width = if route_edges.contains(&i) { 5 } else { 2 };
        if place_corridor_door(
            &mut tiles,
            rooms[a].rect.center(),
            rooms[b].rect.center(),
            width,
            bends[i],
            &mut rng,
        ) {
            doors += 1;
        }
    }

    let (px, py) = rooms[start_idx].rect.center();
    let (gx, gy) = rooms[goal_idx].rect.center();
    let mut taken = vec![(px - 1, py - 1, 3, 3), (gx - 1, gy - 1, 3, 3)];

    let mut item_rooms = rooms.clone();
    item_rooms.retain(|r| r.rect.center() != (px, py) && r.rect.center() != (gx, gy));
    if item_rooms.is_empty() {
        item_rooms = rooms.clone();
    }
    rng.shuffle(&mut item_rooms);

    // Keys go on the route, nearest first, so the first one is always in the
    // start room and opens any door before the player can reach it.
    let mut key_rooms: Vec<Room> = rooms
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < wide.len() && wide[*i])
        .map(|(_, r)| *r)
        .collect();
    key_rooms.sort_by_key(|r| {
        let (x, y) = r.rect.center();
        (x - px).abs() + (y - py).abs()
    });
    if key_rooms.is_empty() {
        key_rooms = rooms.clone();
    }

    for (tile, count) in [
        (T_POTION, 3 + rng.below(2)),
        (T_SCROLL, 2 + rng.below(2)),
        (T_KEY, doors),
        (T_CHEST, 2),
    ] {
        let list = if tile == T_KEY {
            &key_rooms
        } else {
            &item_rooms
        };
        let mut cursor = 0usize;
        for _ in 0..count {
            for offset in 0..list.len() {
                let idx = (cursor + offset) % list.len();
                if let Some((x, y)) =
                    find_spot_in_room(&tiles, &mut rng, list[idx].rect, 1, &mut taken, None)
                {
                    tiles[y as usize * MAP_W + x as usize] = tile;
                    cursor = (idx + 1) % list.len();
                    break;
                }
            }
        }
    }
    // Vaults hold the best loot, so the exit room is worth exploring rather
    // than just a doorway to the next level.
    for _ in 0..2 {
        if let Some((x, y)) =
            find_spot_in_room(&tiles, &mut rng, rooms[goal_idx].rect, 1, &mut taken, None)
        {
            tiles[y as usize * MAP_W + x as usize] = T_CHEST;
        }
    }

    let all_rooms = interleave_quadrants(rooms.clone(), &mut rng, (px, py));
    let wide_rooms: Vec<Room> = rooms
        .iter()
        .copied()
        .filter(|r| r.wide && r.kind != RoomKind::Cavern)
        .collect();
    let wide_rooms = interleave_quadrants(wide_rooms, &mut rng, (px, py));
    let fallback_rooms = if wide_rooms.is_empty() {
        &all_rooms
    } else {
        &wide_rooms
    };

    let mut monsters = Vec::new();
    let monster_count =
        size.base_monsters() + level_index * size.monsters_per_level() + rng.below(3);
    let mut kinds: Vec<u8> = (0..monster_count)
        .map(|_| procedural_monster_kind(&mut rng, level_index))
        .collect();
    kinds.sort_by_key(|&k| std::cmp::Reverse(MonsterSpawn::size(k)));

    for (i, wanted) in kinds.into_iter().enumerate() {
        let mut kind = Some(wanted);
        while let Some(k) = kind {
            let footprint = MonsterSpawn::size(k);
            let list = if footprint >= 4 && !wide_rooms.is_empty() {
                &wide_rooms
            } else if all_rooms.is_empty() {
                fallback_rooms
            } else {
                &all_rooms
            };
            let mut placed = false;
            for offset in 0..list.len() {
                let room = list[(i + offset) % list.len()];
                if let Some((x, y)) = find_spot_in_room(
                    &tiles,
                    &mut rng,
                    room.rect,
                    footprint,
                    &mut taken,
                    Some(((px, py), 6.0)),
                ) {
                    monsters.push(MonsterSpawn {
                        x,
                        y,
                        kind: k,
                        centered: false,
                        custom: None,
                    });
                    placed = true;
                    break;
                }
            }
            if placed {
                break;
            }
            kind = smaller_monster_kind(k);
        }
    }

    let (bx0, by0, bx1, by1) = size.bounds();
    let level = Level {
        tiles,
        player_start: (px, py),
        goals: vec![Goal {
            x: gx,
            y: gy,
            warp: None,
            secret: false,
        }],
        monsters,
        bounds: (bx0 - 1, by0 - 1, bx1 + 1, by1 + 1),
        cell_scale: 1,
    };
    let kinds = rooms
        .iter()
        .map(|r| r.kind)
        .collect::<std::collections::HashSet<_>>()
        .len();
    Candidate {
        level,
        rooms: rooms.len(),
        route_len: route_edges.len(),
        caves,
        features,
        kinds,
        doors,
        size,
    }
}

/// DF rejects worlds that miss their design criteria; here we generate a small
/// family of candidates from one seed and keep the most interesting one. This
/// fixes the old "first BSP tree wins" blandness without giving up determinism.
fn score_candidate(candidate: &Candidate) -> i32 {
    let level = &candidate.level;
    let goal = level.goals[0];
    let distance = (level.player_start.0 - goal.x).abs() + (level.player_start.1 - goal.y).abs();
    let floors = level.tiles.iter().filter(|&&t| t == T_FLOOR).count();
    let drift = (floors as isize - candidate.size.target_floors() as isize).abs() / 3;
    let quadrants = level
        .monsters
        .iter()
        .map(|m| ((m.x / 32).clamp(0, 1), (m.y / 32).clamp(0, 1)))
        .collect::<std::collections::HashSet<_>>()
        .len();
    candidate.rooms as i32 * 14
        + candidate.route_len as i32 * 9
        + candidate.caves as i32 * 28
        + candidate.doors as i32 * 12
        + candidate.kinds as i32 * 10
        + (candidate.features / 4) as i32
        + distance * 2
        + quadrants as i32 * 12
        - drift.min(600) as i32
}

/// How far along the start-to-exit route a room lies, in 0..=1. Rooms on the
/// BFS get their exact step; if no route was found, use straight-line progress
/// so a tight export still gets a sensible difficulty gradient.
fn route_progress(path: &[(i32, i32)], room: Rect, start: (i32, i32), goal: (i32, i32)) -> f32 {
    if path.len() > 1 {
        if let Some(step) = path.iter().position(|&(x, y)| {
            x >= room.x && x < room.x + room.w && y >= room.y && y < room.y + room.h
        }) {
            return step as f32 / (path.len() - 1) as f32;
        }
    }
    let span = ((goal.0 - start.0).abs() + (goal.1 - start.1).abs()).max(1) as f32;
    let (cx, cy) = room.center();
    let travelled = ((cx - start.0).abs() + (cy - start.1).abs()) as f32;
    (travelled / span).min(1.0)
}

/// A large creature should be both closer to the exit than to the start and
/// well into the final stretch of the direct start-to-exit span. A winding
/// route can otherwise mark a distant room as "late" even when it is nowhere
/// near the exit tile the player is heading for.
fn large_spawn_near_exit(x: i32, y: i32, kind: u8, start: (i32, i32), goal: (i32, i32)) -> bool {
    let half = MonsterSpawn::size(kind) as f32 * 0.5;
    let (mx, my) = (x as f32 + half, y as f32 + half);
    let (sx, sy) = (start.0 as f32 + 0.5, start.1 as f32 + 0.5);
    let start_dist = (mx - sx).hypot(my - sy);
    let goal_dist = (mx - goal.0 as f32).hypot(my - goal.1 as f32);
    let span = ((goal.0 - start.0).abs() + (goal.1 - start.1).abs()).max(1) as f32;
    let goal_manhattan = (mx - goal.0 as f32).abs() + (my - goal.1 as f32).abs();
    let progress = 1.0 - (goal_manhattan / span).min(1.0);
    progress >= 0.55 && goal_dist < start_dist
}

/// Watabou-specific creature mix. The original procedural table throws dragons
/// and turbo-ogres everywhere after a few levels; here the same pool is paced
/// by the room's position on the route instead of only by campaign index.
fn watabou_monster_kind(rng: &mut Rng, progress: f32, level_index: usize) -> u8 {
    let r = rng.below(100);
    if progress < 0.30 {
        if r < 65 { 0 } else { 1 }
    } else if progress < 0.68 {
        if r < 25 {
            0
        } else if r < 50 {
            1
        } else if r < 82 {
            2
        } else {
            3
        }
    } else {
        let dragon_chance = 10 + level_index.min(8) * 2;
        if progress >= 0.78 && r < dragon_chance {
            4
        } else if r < 55 {
            2
        } else if r < 85 {
            3
        } else if r < 92 {
            5
        } else {
            1
        }
    }
}

fn smaller_monster_kind(kind: u8) -> Option<u8> {
    match kind {
        4 => Some(3),     // dragon -> gargoyle
        3 | 5 => Some(2), // gargoyle/turbo-ogre -> ogre
        2 => Some(1),     // ogre -> skeleton
        1 => Some(0),     // skeleton -> goblin
        _ => None,
    }
}

fn procedural_monster_kind(rng: &mut Rng, level_index: usize) -> u8 {
    let r = rng.below(100);
    match level_index {
        0..=2 => {
            if r < 50 {
                0
            } else if r < 90 {
                1
            } else {
                2
            }
        }
        3..=6 => {
            if r < 25 {
                0
            } else if r < 45 {
                1
            } else if r < 70 {
                2
            } else if r < 92 {
                3
            } else {
                5
            }
        }
        _ => {
            if r < 12 {
                1
            } else if r < 32 {
                2
            } else if r < 55 {
                3
            } else if r < 78 {
                4
            } else {
                5
            }
        }
    }
}

/// Build a complete, connected level from a seed, campaign position and dungeon
/// size. The staged pipeline borrows three ideas from Dwarf Fortress:
/// seeded meshes instead of per-tile noise, rejection of bland candidates, and
/// separate natural caverns alongside purpose-built rooms. The BSP keeps rooms
/// non-overlapping, and the start-to-exit tree path stays wide enough for the
/// largest monster while side passages remain narrow and atmospheric.
pub fn generate_level(seed: u64, level_index: usize, size: DungeonSize) -> Level {
    let mixed = seed
        .wrapping_add((level_index as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add((size as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));

    let mut best: Option<(i32, Candidate)> = None;
    for attempt in 0..10u64 {
        let attempt_seed = mixed
            .wrapping_add(attempt.wrapping_mul(0xBF58_476D_1CE4_E5B9))
            .wrapping_add(attempt >> 3);
        let candidate = build_candidate(attempt_seed, level_index, size);
        let score = score_candidate(&candidate);
        if best.as_ref().map_or(true, |&(old, _)| score > old) {
            best = Some((score, candidate));
        }
    }
    best.unwrap().1.level
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The maps hide messages by replacing wall tiles with lowercase letters.
    /// Level 1 spells "abandon hope / all ye who enter" across tiles 47..62.
    #[test]
    fn level_one_wall_text_decodes() {
        let level = load_level(0).unwrap();
        let line = |y: i32| {
            let mut out = String::new();
            for x in 47..=62 {
                let t = level.tile(x, y);
                match Level::engraving(t) {
                    Some(c) => out.push(c as char),
                    None if t == T_WALL_FIRST => out.push(' '),
                    None => {}
                }
            }
            out.trim().to_string()
        };
        assert_eq!(line(37), "abandon hope");
        assert_eq!(line(38), "all ye who enter");
    }

    fn reachable(level: &Level, from: (i32, i32), to: (i32, i32)) -> bool {
        use std::collections::VecDeque;
        let idx = |x: i32, y: i32| y as usize * MAP_W + x as usize;
        let mut seen = vec![false; MAP_LEN];
        let mut queue = VecDeque::new();
        seen[idx(from.0, from.1)] = true;
        queue.push_back(from);
        while let Some((x, y)) = queue.pop_front() {
            if (x, y) == to {
                return true;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= MAP_W as i32 || ny >= MAP_H as i32 {
                    continue;
                }
                let i = idx(nx, ny);
                let tile = level.tile(nx, ny);
                if seen[i] || (Level::is_solid_tile(tile) && !Level::is_door(tile)) {
                    continue;
                }
                seen[i] = true;
                queue.push_back((nx, ny));
            }
        }
        false
    }

    /// Like `reachable`, but locked doors count as walls. This proves a key can
    /// be picked up before any door has to be opened.
    fn reachable_without_doors(level: &Level, from: (i32, i32), to: (i32, i32)) -> bool {
        use std::collections::VecDeque;
        let idx = |x: i32, y: i32| y as usize * MAP_W + x as usize;
        let mut seen = vec![false; MAP_LEN];
        let mut queue = VecDeque::new();
        seen[idx(from.0, from.1)] = true;
        queue.push_back(from);
        while let Some((x, y)) = queue.pop_front() {
            if (x, y) == to {
                return true;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= MAP_W as i32 || ny >= MAP_H as i32 {
                    continue;
                }
                let i = idx(nx, ny);
                if seen[i] || Level::is_solid_tile(level.tile(nx, ny)) {
                    continue;
                }
                seen[i] = true;
                queue.push_back((nx, ny));
            }
        }
        false
    }

    fn floor_count(level: &Level) -> usize {
        level.tiles.iter().filter(|&&t| t == T_FLOOR).count()
    }

    fn door_runs(level: &Level) -> usize {
        let mut seen = vec![false; MAP_LEN];
        let mut runs = 0;
        for y in 0..MAP_H {
            for x in 0..MAP_W {
                let idx = y * MAP_W + x;
                if seen[idx] {
                    continue;
                }
                let t = level.tile(x as i32, y as i32);
                if !Level::is_door(t) {
                    continue;
                }
                runs += 1;
                if t == T_DOOR_V {
                    let mut yy = y as i32;
                    while yy >= 0 && level.tile(x as i32, yy) == t {
                        seen[yy as usize * MAP_W + x] = true;
                        yy -= 1;
                    }
                    let mut yy = y as i32 + 1;
                    while yy < MAP_H as i32 && level.tile(x as i32, yy) == t {
                        seen[yy as usize * MAP_W + x] = true;
                        yy += 1;
                    }
                } else {
                    let mut xx = x as i32;
                    while xx >= 0 && level.tile(xx, y as i32) == t {
                        seen[y * MAP_W + xx as usize] = true;
                        xx -= 1;
                    }
                    let mut xx = x as i32 + 1;
                    while xx < MAP_W as i32 && level.tile(xx, y as i32) == t {
                        seen[y * MAP_W + xx as usize] = true;
                        xx += 1;
                    }
                }
            }
        }
        runs
    }

    fn occupied_quadrants(level: &Level) -> usize {
        level
            .monsters
            .iter()
            .map(|m| ((m.x / 32).clamp(0, 1), (m.y / 32).clamp(0, 1)))
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    #[test]
    fn generated_levels_are_reproducible() {
        for size in DungeonSize::ALL {
            let a = generate_level(0xC0FFEE, 4, size);
            let b = generate_level(0xC0FFEE, 4, size);
            assert_eq!(a.tiles, b.tiles, "size {size:?}");
            assert_eq!(a.player_start, b.player_start, "size {size:?}");
            assert_eq!(a.goals.len(), b.goals.len(), "size {size:?}");
            assert_eq!(a.monsters.len(), b.monsters.len(), "size {size:?}");
        }
    }

    #[test]
    fn generated_levels_are_connected_and_populated() {
        for seed in [0u64, 1, 0xDEAD_BEEF] {
            for index in [0usize, 3, 9] {
                for size in DungeonSize::ALL {
                    let level = generate_level(seed, index, size);
                    let label = format!("seed {seed} level {index} size {size:?}");
                    assert!(!level.monsters.is_empty(), "{label}");
                    assert_eq!(level.goals.len(), 1, "{label}");
                    let doors = door_runs(&level);
                    let keys = level.tiles.iter().filter(|&&t| t == T_KEY).count();
                    assert!(doors >= 1, "{label} has no locked doors");
                    assert!(keys >= doors, "{label} has {keys} keys for {doors} doors");
                    let goal = level.goals[0];
                    assert!(
                        reachable(&level, level.player_start, (goal.x, goal.y)),
                        "{label} has no route to the exit"
                    );
                    for m in &level.monsters {
                        assert!(
                            can_place(&level.tiles, m.x, m.y, MonsterSpawn::size(m.kind)),
                            "{label}: monster footprint is not on floor"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn dungeon_size_changes_the_layout() {
        let seed = 1234;
        let small = floor_count(&generate_level(seed, 5, DungeonSize::Small));
        let medium = floor_count(&generate_level(seed, 5, DungeonSize::Medium));
        let large = floor_count(&generate_level(seed, 5, DungeonSize::Large));
        assert!(
            small < medium && medium < large,
            "floor counts should grow with size: {small} / {medium} / {large}"
        );
    }

    #[test]
    fn watabou_pool_levels_are_playable() {
        let count = watabou_level_count();
        if count == 0 {
            eprintln!("no Watabou assets embedded; run `npm run fetch-dungeons` first");
            return;
        }
        assert!(
            count >= 500,
            "expected 500+ Watabou dungeons, found {count}"
        );

        let mut max_scale = 1;
        let mut seen_kinds = std::collections::HashSet::new();
        for index in 0..count {
            // Rotate the campaign position so the pool-wide check exercises all
            // ten original monster counts, including the 64-creature finale.
            let campaign_level = index % 10;
            let level = load_watabou_asset(index, campaign_level)
                .unwrap_or_else(|e| panic!("asset {index}: {e}"));
            let label = format!("watabou asset {index}");
            max_scale = max_scale.max(level.cell_scale);
            let (x0, y0, x1, y1) = level.bounds;
            assert!(x0 >= 0 && y0 >= 0, "{label}: bounds start outside map");
            assert!(
                x1 < MAP_W as i32 && y1 < MAP_H as i32,
                "{label}: bounds end outside map"
            );
            assert!(level.cell_scale >= 1, "{label}: invalid scale");
            assert_eq!(level.goals.len(), 1, "{label}");
            assert!(
                can_place(&level.tiles, level.player_start.0, level.player_start.1, 2),
                "{label}: bad start"
            );
            assert!(!level.monsters.is_empty(), "{label}");

            // Watabou imports stay sparse with locked doors: at most one, and
            // a single key is reachable from the start without opening it.
            let doors = door_runs(&level);
            assert!(doors <= 1, "{label} has {doors} locked door runs");
            let keys: Vec<(i32, i32)> = (0..MAP_H as i32)
                .flat_map(|y| (0..MAP_W as i32).map(move |x| (x, y)))
                .filter(|&(x, y)| level.tile(x, y) == T_KEY)
                .collect();
            if doors > 0 {
                assert_eq!(keys.len(), 1, "{label} has a door but {keys:?} keys");
                assert!(
                    reachable_without_doors(&level, level.player_start, keys[0]),
                    "{label} key is behind a locked door"
                );
            } else {
                assert!(keys.is_empty(), "{label} has keys but no locked door");
            }

            let goal = level.goals[0];
            assert!(
                reachable(&level, level.player_start, (goal.x, goal.y)),
                "{label} has no route to the exit"
            );

            // Watabou pacing: the original roster size, no creature at the
            // spawn, and large kinds reserved for rooms close to the exit.
            assert_eq!(
                level.monsters.len(),
                ORIGINAL_MONSTER_COUNTS[campaign_level],
                "{label} has {} monsters",
                level.monsters.len()
            );
            let span = ((goal.x - level.player_start.0).abs()
                + (goal.y - level.player_start.1).abs())
            .max(1) as f32;
            for m in &level.monsters {
                seen_kinds.insert(m.kind);
                let footprint = MonsterSpawn::size(m.kind);
                let (mx, my) = (
                    m.x as f32 + footprint as f32 * 0.5,
                    m.y as f32 + footprint as f32 * 0.5,
                );
                let (sx, sy) = (
                    level.player_start.0 as f32 + 0.5,
                    level.player_start.1 as f32 + 0.5,
                );
                let start_dist = (mx - sx).hypot(my - sy);
                assert!(
                    start_dist >= 10.0,
                    "{label}: monster {m:?} spawned {start_dist:.1} tiles from the start"
                );
                if footprint >= 4 {
                    let goal_dist = (mx - goal.x as f32).hypot(my - goal.y as f32);
                    let goal_manhattan = (mx - goal.x as f32).abs() + (my - goal.y as f32).abs();
                    let progress = 1.0 - (goal_manhattan / span).min(1.0);
                    assert!(
                        progress >= 0.55 && goal_dist < start_dist,
                        "{label}: large monster {m:?} is not near the exit"
                    );
                }
                assert!(
                    can_place(&level.tiles, m.x, m.y, footprint),
                    "{label}: monster footprint is not on floor"
                );
            }
        }
        assert!(
            max_scale >= 2,
            "Watabou layouts should be enlarged on the bigger map, got {max_scale}"
        );
        // Stationary guns stay exclusive to the original levels; every other
        // original kind should show up somewhere in the pool.
        for kind in 0..=5 {
            assert!(
                seen_kinds.contains(&kind),
                "Watabou pool never spawned monster kind {kind}"
            );
        }
    }

    #[test]
    fn watabou_campaign_selects_the_level_row_directly() {
        let count = watabou_level_count();
        if count == 0 {
            return;
        }
        for index in [0, count / 2, count - 1] {
            let direct =
                load_watabou_asset(index, index).unwrap_or_else(|e| panic!("asset {index}: {e}"));
            let campaign = watabou_campaign_level(index);
            assert_eq!(campaign.tiles, direct.tiles, "pool index {index}");
            assert_eq!(campaign.bounds, direct.bounds, "pool index {index}");
        }
    }

    #[test]
    fn watabou_campaign_level_is_deterministic() {
        let first = watabou_campaign_level(7);
        let again = watabou_campaign_level(7);
        assert_eq!(first.tiles, again.tiles);
        assert_eq!(first.player_start, again.player_start);
        assert_eq!(first.goals[0].x, again.goals[0].x);
        assert_eq!(first.goals[0].y, again.goals[0].y);

        if watabou_level_count() == 0 {
            // The offline fallback has no fetched geometry, so verify that it
            // still fills the Large region instead of a smaller one.
            let (x0, y0, x1, y1) = DungeonSize::Large.bounds();
            assert_eq!(first.bounds, (x0 - 1, y0 - 1, x1 + 1, y1 + 1));
        }
    }

    #[test]
    fn generated_levels_have_caverns_caches_and_a_main_route() {
        for size in DungeonSize::ALL {
            let candidate = build_candidate(0xC0FFEE, 6, size);
            assert_eq!(candidate.caves, size.cave_count(), "size {size:?}");
            assert!(candidate.route_len >= 1, "size {size:?} has no main artery");
            assert!(candidate.rooms >= 4, "size {size:?} has too few places");
            assert!(candidate.features > 0, "size {size:?} has bare rooms");
            assert!(candidate.kinds >= 3, "size {size:?} rooms all look alike");
            assert!(
                candidate
                    .level
                    .tiles
                    .iter()
                    .any(|&t| Level::is_breakable(t)),
                "size {size:?} has no shootable caches"
            );
            let wall_variants = candidate
                .level
                .tiles
                .iter()
                .filter(|&&t| (T_WALL_FIRST..=T_WALL_LAST).contains(&t))
                .collect::<std::collections::HashSet<_>>()
                .len();
            assert!(wall_variants >= 4, "size {size:?} walls look flat");
            let doors = door_runs(&candidate.level);
            let keys = candidate
                .level
                .tiles
                .iter()
                .filter(|&&t| t == T_KEY)
                .count();
            assert!(doors >= 1, "size {size:?} has no locked doors");
            assert!(
                keys >= doors,
                "size {size:?} has {keys} keys for {doors} doors"
            );
        }
    }

    #[test]
    fn monsters_are_spread_across_the_dungeon() {
        for seed in [0u64, 1, 0xDEAD_BEEF, 0xC0FFEE] {
            for index in [0usize, 5, 9] {
                for size in DungeonSize::ALL {
                    let level = generate_level(seed, index, size);
                    let min_quadrants = if size == DungeonSize::Small { 3 } else { 4 };
                    assert!(
                        occupied_quadrants(&level) >= min_quadrants,
                        "seed {seed} level {index} size {size:?} clustered monsters in \
                         {} quadrants",
                        occupied_quadrants(&level)
                    );
                }
            }
        }
    }

    #[test]
    fn editor_level_json_round_trips_objects_and_origin() {
        let mut level = Level::blank_level(32, 48).unwrap();
        level.set_tile(4, 6, T_KEY);
        level.player_start = (3, 4);
        level.goals.push(Goal {
            x: 10,
            y: 12,
            warp: Some(7),
            secret: true,
        });
        level.monsters.push(MonsterSpawn {
            x: 8,
            y: 9,
            kind: 4,
            centered: true,
            custom: None,
        });
        level.cell_scale = 3;

        let json = level.to_editor_json("ROUNDTRIP").unwrap();
        let back = Level::from_editor_json(json.as_bytes()).unwrap();
        assert_eq!(back.bounds, level.bounds);
        assert_eq!(back.tiles, level.tiles);
        assert_eq!(back.player_start, level.player_start);
        assert_eq!(back.cell_scale, level.cell_scale);
        assert!(
            back.goals
                .iter()
                .any(|g| g.x == 10 && g.y == 12 && g.warp == Some(7) && g.secret)
        );
        assert!(
            back.monsters
                .iter()
                .any(|m| m.x == 8 && m.y == 9 && m.kind == 4 && m.centered)
        );

        let mut shifted = level.to_editor_value("SHIFTED");
        shifted["origin"] = serde_json::json!([20, 30]);
        let shifted = Level::from_editor_value(&shifted).unwrap();
        assert_eq!(shifted.bounds, (20, 30, 51, 77));
        assert_eq!(shifted.tile(23, 33), level.tile(3, 3));
        assert_eq!(
            shifted.player_start,
            (level.player_start.0 + 20, level.player_start.1 + 30)
        );
    }

    #[test]
    fn custom_level_saves_never_overwrite() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = format!(
            "EDITOR_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let level = Level::blank_level(16, 16).unwrap();
        let first = save_custom_level(&base, &level).unwrap();
        let second = save_custom_level(&base, &level).unwrap();

        assert_ne!(first, second);
        assert!(first.exists());
        assert!(second.exists());
        assert_eq!(first.file_stem().unwrap().to_str().unwrap(), base);
        assert_eq!(
            second.file_stem().unwrap().to_str().unwrap(),
            format!("{base}_2")
        );

        let a = Level::from_editor_json(&std::fs::read(&first).unwrap()).unwrap();
        let b = Level::from_editor_json(&std::fs::read(&second).unwrap()).unwrap();
        assert_eq!(a.tiles, b.tiles);

        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }
}
