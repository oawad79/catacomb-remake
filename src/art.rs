//! Procedurally drawn EGA-style artwork.
//!
//! The original game shipped its tileset inside `CATACOMB.EXE`, so rather than
//! scraping bitplanes out of the executable we redraw the set in the same
//! spirit: 16x16 tiles, the 16 colour EGA palette, dithered stipple shading.

use font8x8::UnicodeFonts;

pub const CELL: u32 = 16;
/// Number of 16x16 cells per atlas row. The atlas is large enough that the
/// monster frames (which need up to 40x40 pixels) can live in a second region
/// of the same texture, so everything stays one bind and one draw call.
pub const ATLAS_CELLS: u32 = 64;
pub const ATLAS_SIZE: u32 = CELL * ATLAS_CELLS;

/// Monster frames are padded into uniform 40x40 cells: the dragon, the largest
/// creature, is 5x5 eight-pixel character tiles = 40 pixels on a side.
pub const MON_CELL: u32 = 40;
pub const MON_COLS: u32 = ATLAS_SIZE / MON_CELL;
/// The monster region starts below the ordinary 16x16 cells.
pub const MON_Y0: u32 = 512;

pub type Rgba = [u8; 4];

pub const BLACK: Rgba = [0, 0, 0, 255];
// The complete EGA palette is kept for reference even where the current
// painters only draw with a subset of it.
#[allow(dead_code)]
pub const BLUE: Rgba = [0, 0, 170, 255];
#[allow(dead_code)]
pub const GREEN: Rgba = [0, 170, 0, 255];
pub const CYAN: Rgba = [0, 170, 170, 255];
pub const RED: Rgba = [170, 0, 0, 255];
pub const MAGENTA: Rgba = [170, 0, 170, 255];
pub const BROWN: Rgba = [170, 85, 0, 255];
pub const LGRAY: Rgba = [170, 170, 170, 255];
pub const DGRAY: Rgba = [85, 85, 85, 255];
pub const LBLUE: Rgba = [85, 85, 255, 255];
#[allow(dead_code)]
pub const LGREEN: Rgba = [85, 255, 85, 255];
pub const LCYAN: Rgba = [85, 255, 255, 255];
pub const LRED: Rgba = [255, 85, 85, 255];
pub const LMAGENTA: Rgba = [255, 85, 255, 255];
pub const YELLOW: Rgba = [255, 255, 85, 255];
pub const WHITE: Rgba = [255, 255, 255, 255];

pub const TRANSPARENT: Rgba = [0, 0, 0, 0];

/// Source-over blend for canvas layers that may themselves be translucent.
/// The stone tiles are fully opaque, but forest walls are just the tree over a
/// transparent cell so the floor layer below can show through the gaps.
fn blend_pixel(dst: Rgba, src: Rgba) -> Rgba {
    let sa = src[3] as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let da = dst[3] as u32;
    let src_w = sa;
    let dst_w = da * (255 - sa) / 255;
    let total = src_w + dst_w;
    if total == 0 {
        return TRANSPARENT;
    }
    let mix =
        |s: u8, d: u8| -> u8 { ((s as u32 * src_w + d as u32 * dst_w + total / 2) / total) as u8 };
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        total as u8,
    ]
}

/// A single, centred spruce rebuilt from the palette and silhouette of the
/// supplied `spruce_1234_summer.png`. The raw downsample was asymmetric and,
/// once mirrored for wall variants, read as two trees side by side. This is one
/// clean tree with transparent gaps so the woodland floor shows through.
///
/// Palette:
/// `.` transparent, `s` soft shadow, `d` dark outline, `D` dark trunk,
/// `1/2/3/4/5` progressively lighter greens.
const SPRUCE_ROWS: [&str; 16] = [
    ".......dd.......",
    "......d55d......",
    ".....d5555d.....",
    ".....d4554d.....",
    "....d544455d....",
    "....d434345d....",
    "...d54433445d...",
    "...d43433445d...",
    "..d5443334445d..",
    "..d4343334445d..",
    ".d544333344445d.",
    ".d434333344445d.",
    ".d333333344445d.",
    "......dDDd......",
    "......dDDd......",
    ".....ssssss.....",
];

// ---------------------------------------------------------------------------
// Atlas cell allocation
// ---------------------------------------------------------------------------

/// Floor variants (4).
pub const CELL_FLOOR: u32 = 0;
/// Wall cells matching tiles `0x81..=0x87` (plus generic solid variants).
pub const CELL_WALL: u32 = 8;
/// A wall with an engraved lowercase letter, `a..z`.
pub const CELL_LETTER: u32 = 128;
/// Solid white, used for bars and fades.
pub const CELL_WHITE: u32 = 70;
/// Solid black.
pub const CELL_BLACK: u32 = 71;
/// Item sprites: potion, scroll, key, chest.
pub const CELL_ITEM: u32 = 32;
/// Player, one cell per (direction, stage): N/E/S/W x walk0/walk1/attack/hurt.
pub const CELL_PLAYER: u32 = 80;
/// Player small shot, one cell per (direction, stage): N/E/S/W x 2 stages.
pub const CELL_SHOT: u32 = 96;
/// Player big shot (charged shot / bolt), same 4x2 layout. Monster missiles
/// reuse both shot ranges so every projectile has the same fireball look.
pub const CELL_SUPER_SHOT: u32 = 104;
pub const CELL_SPARK: u32 = 75;
pub const CELL_BLOOD: u32 = 76;
pub const CELL_BOOM: u32 = 77;
pub const CELL_FLAME: u32 = 78;
/// Ten cracked-wall variants, `0x88..=0x91`. The last three hide items.
pub const CELL_CRACK: u32 = 160;
pub const CELL_DOOR_V: u32 = 170;
pub const CELL_DOOR_H: u32 = 171;
pub const CELL_TELEPORT: u32 = 172;
pub const CELL_SECRET: u32 = 173;
/// Forest theme floor variants (4).
pub const CELL_FOREST_FLOOR: u32 = 180;
/// Forest theme solid tiles, drawn as dense trees (16 variants).
pub const CELL_FOREST_WALL: u32 = 184;
/// Forest theme destructible underbrush (10 variants).
pub const CELL_FOREST_CRACK: u32 = 200;
/// Engraved letters carved into forest trees, `a..z`.
pub const CELL_FOREST_LETTER: u32 = 210;

pub fn cell_uv(cell: u32) -> ([f32; 2], [f32; 2]) {
    let cx = cell % ATLAS_CELLS;
    let cy = cell / ATLAS_CELLS;
    let step = CELL as f32 / ATLAS_SIZE as f32;
    (
        [cx as f32 * step, cy as f32 * step],
        [(cx + 1) as f32 * step, (cy + 1) as f32 * step],
    )
}

/// UV rectangle for one monster frame in the atlas's 40x40-pixel region.
/// `frame` is a linear index over every kind's (direction, stage) frames.
pub fn monster_cell_uv(frame: u32) -> ([f32; 2], [f32; 2]) {
    let cx = frame % MON_COLS;
    let cy = frame / MON_COLS;
    let px = cx * MON_CELL;
    let py = MON_Y0 + cy * MON_CELL;
    (
        [px as f32 / ATLAS_SIZE as f32, py as f32 / ATLAS_SIZE as f32],
        [
            (px as f32 + MON_CELL as f32) / ATLAS_SIZE as f32,
            (py as f32 + MON_CELL as f32) / ATLAS_SIZE as f32,
        ],
    )
}

// ---------------------------------------------------------------------------
// Tiny drawing canvas
// ---------------------------------------------------------------------------

pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            w,
            h,
            px: vec![0; (w * h * 4) as usize],
        }
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        self.px[i..i + 4].copy_from_slice(&c);
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return TRANSPARENT;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgba) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }

    pub fn frame(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgba) {
        for xx in x..x + w {
            self.set(xx, y, c);
            self.set(xx, y + h - 1, c);
        }
        for yy in y..y + h {
            self.set(x, yy, c);
            self.set(x + w - 1, yy, c);
        }
    }

    pub fn hline(&mut self, x: i32, y: i32, w: i32, c: Rgba) {
        for i in 0..w {
            self.set(x + i, y, c);
        }
    }

    pub fn vline(&mut self, x: i32, y: i32, h: i32, c: Rgba) {
        for i in 0..h {
            self.set(x, y + i, c);
        }
    }

    pub fn disc(&mut self, cx: i32, cy: i32, r: i32, c: Rgba) {
        for y in -r..=r {
            for x in -r..=r {
                if x * x + y * y <= r * r {
                    self.set(cx + x, cy + y, c);
                }
            }
        }
    }

    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, c: Rgba) {
        let mut x = r;
        let mut y = 0;
        let mut err = 1 - r;
        while x >= y {
            for (sx, sy) in [
                (x, y),
                (y, x),
                (-y, x),
                (-x, y),
                (-x, -y),
                (-y, -x),
                (y, -x),
                (x, -y),
            ] {
                self.set(cx + sx, cy + sy, c);
            }
            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x) + 1;
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgba) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let (mut x, mut y) = (x0, y0);
        loop {
            self.set(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Deterministic hash noise, so tiles look hand-placed but stay stable.
    pub fn hash(x: i32, y: i32, seed: u32) -> u32 {
        let mut h = (x as u32).wrapping_mul(0x27d4_eb2d)
            ^ (y as u32).wrapping_mul(0x1656_67b1)
            ^ seed.wrapping_mul(0x85eb_ca6b);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2545_f491);
        h ^= h >> 13;
        h
    }

    pub fn dither(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgba, density: u32, seed: u32) {
        for yy in y..y + h {
            for xx in x..x + w {
                if Self::hash(xx, yy, seed) % 100 < density {
                    self.set(xx, yy, c);
                }
            }
        }
    }

    /// Copy a sub-rectangle of another canvas into place.
    pub fn blit(&mut self, src: &Canvas, dx: i32, dy: i32) {
        for y in 0..src.h as i32 {
            for x in 0..src.w as i32 {
                let p = src.get(x, y);
                if p[3] != 0 {
                    self.set(dx + x, dy + y, p);
                }
            }
        }
    }

    /// Rotate around the centre by `deg` degrees clockwise, nearest neighbour.
    #[allow(dead_code)]
    pub fn rotated(&self, deg: f32) -> Canvas {
        let mut out = Canvas::new(self.w, self.h);
        let rad = deg.to_radians();
        let (s, c) = (rad.sin(), rad.cos());
        let cx = (self.w as f32 - 1.0) * 0.5;
        let cy = (self.h as f32 - 1.0) * 0.5;
        for y in 0..self.h as i32 {
            for x in 0..self.w as i32 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let sx = (dx * c + dy * s + cx).round() as i32;
                let sy = (-dx * s + dy * c + cy).round() as i32;
                let p = self.get(sx, sy);
                out.set(x, y, p);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Tile painters. Each paints a 16x16 standalone canvas.
// ---------------------------------------------------------------------------

fn draw_floor(variant: u32) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    // Only tile id 0x80 is a floor in the original data, so the four variants
    // are purely cosmetic. Keep them close in value so the map does not turn
    // into a patchwork quilt, and rely on the crack detail to break it up.
    let bases = [
        [78, 80, 92, 255],
        [72, 74, 86, 255],
        [84, 86, 98, 255],
        [70, 72, 84, 255],
    ];
    let base = bases[(variant as usize) % bases.len()];
    c.fill(0, 0, 16, 16, base);
    let dark = [
        (base[0] as u32 * 3 / 4) as u8,
        (base[1] as u32 * 3 / 4) as u8,
        (base[2] as u32 * 3 / 4) as u8,
        255,
    ];
    let light = [
        (base[0] as u32 * 5 / 4).min(255) as u8,
        (base[1] as u32 * 5 / 4).min(255) as u8,
        (base[2] as u32 * 5 / 4).min(255) as u8,
        255,
    ];
    c.dither(0, 0, 16, 16, dark, 14, variant * 7 + 1);
    c.dither(0, 0, 16, 16, light, 6, variant * 7 + 2);
    match variant % 4 {
        1 => {
            c.line(3, 2, 6, 6, dark);
            c.line(6, 6, 5, 10, dark);
        }
        2 => {
            c.disc(11, 4, 1, dark);
            c.disc(4, 12, 1, dark);
        }
        3 => {
            c.hline(4, 12, 8, dark);
            c.vline(9, 5, 7, dark);
        }
        _ => {
            c.hline(2, 3, 5, light);
        }
    }
    // A very faint grid seam keeps the perspective floor readable without
    // looking like graph paper.
    c.hline(0, 0, 16, dark);
    c.vline(0, 0, 16, dark);
    c
}

/// Woodland floor: dark earth with moss, leaf litter and a few grass tufts.
/// Like the stone floor, the four variants are purely cosmetic.
fn draw_forest_floor(variant: u32) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    let bases = [
        [29, 58, 44, 255],
        [38, 72, 52, 255],
        [23, 50, 38, 255],
        [43, 90, 64, 255],
    ];
    let base = bases[(variant as usize) % bases.len()];
    c.fill(0, 0, 16, 16, base);
    let dark = [
        (base[0] as u32 * 2 / 3) as u8,
        (base[1] as u32 * 2 / 3) as u8,
        (base[2] as u32 * 2 / 3) as u8,
        255,
    ];
    let light = [
        (base[0] as u32 * 5 / 4).min(255) as u8,
        (base[1] as u32 * 5 / 4).min(255) as u8,
        (base[2] as u32 * 3 / 2).min(255) as u8,
        255,
    ];
    let leaf = if variant & 1 == 0 {
        [116, 92, 42, 255]
    } else {
        [138, 110, 48, 255]
    };
    c.dither(0, 0, 16, 16, dark, 19, variant * 11 + 1);
    c.dither(0, 0, 16, 16, light, 9, variant * 11 + 2);
    match variant % 4 {
        0 => {
            c.hline(2, 4, 4, leaf);
            c.set(9, 11, leaf);
            c.disc(13, 6, 1, leaf);
        }
        1 => {
            c.line(3, 13, 4, 9, light);
            c.line(5, 13, 6, 8, light);
            c.set(11, 4, leaf);
        }
        2 => {
            c.disc(5, 5, 1, leaf);
            c.disc(12, 12, 1, leaf);
            c.hline(7, 2, 3, light);
        }
        _ => {
            c.line(2, 10, 3, 6, light);
            c.line(12, 14, 11, 9, light);
            c.set(8, 4, leaf);
        }
    }
    c
}

/// Map one pixel of the supplied spruce sprite into an RGBA colour. Every wall
/// id gets its own subtle brightness, but the silhouette is always the same
/// single tree. Variant 0 keeps the supplied palette exactly.
fn spruce_pixel(ch: u8, variant: u32) -> Rgba {
    const BASE: [Rgba; 9] = [
        TRANSPARENT,          // .
        [13, 20, 26, 77],     // s
        [10, 21, 18, 255],    // d
        [15, 32, 27, 255],    // D
        [29, 58, 44, 255],    // 1
        [43, 90, 64, 255],    // 2
        [63, 128, 88, 255],   // 3
        [98, 168, 119, 255],  // 4
        [155, 211, 160, 255], // 5
    ];
    let idx = match ch {
        b'.' => 0,
        b's' => 1,
        b'd' => 2,
        b'D' => 3,
        b'1' => 4,
        b'2' => 5,
        b'3' => 6,
        b'4' => 7,
        b'5' => 8,
        _ => 0,
    };
    let c = BASE[idx];
    if c[3] == 0 {
        return TRANSPARENT;
    }
    // Sixteen slightly different light levels replace the old bright/dark
    // mirroring, so no variant ever reads as a second tree.
    const LIGHT: [f32; 16] = [
        1.00, 0.94, 1.07, 0.98, 1.11, 0.91, 1.04, 0.96, 1.14, 0.89, 1.02, 0.93, 1.09, 0.86, 1.05,
        0.99,
    ];
    let k = LIGHT[(variant as usize) % LIGHT.len()];
    [
        (c[0] as f32 * k).min(255.0) as u8,
        (c[1] as f32 * k).min(255.0) as u8,
        (c[2] as f32 * k).min(255.0) as u8,
        if c[3] == 255 {
            255
        } else {
            ((c[3] as f32 * k).min(255.0) as u8).max(1)
        },
    ]
}

/// A solid tile is one supplied pixel-art spruce standing on the woodland
/// floor. The cell is transparent around the tree, so the floor layer already
/// drawn underneath shows through; there is no mirrored second tree and no
/// opaque black square behind the sprite.
fn draw_forest_wall(variant: u32) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);

    // A soft, translucent pool of shade under the trunk. It stays inside the
    // lower middle so the tile corners remain fully transparent.
    for y in 9..16 {
        for x in 1..15 {
            let dx = (x - 8) as f32 / 6.5;
            let dy = (y - 15) as f32 / 2.2;
            let d = dx * dx + dy * dy;
            if d <= 1.0 {
                let alpha = (70.0 * (1.0 - d * 0.45)) as u8;
                let old = c.get(x, y);
                c.set(x, y, blend_pixel(old, [10, 20, 14, alpha]));
            }
        }
    }

    for (y, row) in SPRUCE_ROWS.iter().enumerate() {
        for (x, &ch) in row.as_bytes().iter().enumerate() {
            let p = spruce_pixel(ch, variant);
            if p[3] == 0 {
                continue;
            }
            let old = c.get(x as i32, y as i32);
            c.set(x as i32, y as i32, blend_pixel(old, p));
        }
    }
    c
}

/// A destructible tree is scarred and splintered rather than cracked stone.
fn draw_forest_crack(variant: u32) -> Canvas {
    let mut c = draw_forest_wall(variant);
    let dark = [26, 16, 8, 255];
    let splinter = [170, 122, 56, 255];
    let seed = variant * 29 + 7;
    let mut x = 2 + (Canvas::hash(variant as i32, 0, seed) % 11) as i32;
    let mut dir = if Canvas::hash(0, variant as i32, seed) & 1 == 0 {
        1
    } else {
        -1
    };
    for y in 1..15 {
        c.set(x, y, dark);
        c.set(x + 1, y, splinter);
        if y % 3 == 0 {
            dir = -dir;
            c.line(x, y, x + dir * 2, y - 2, splinter);
        }
        x = (x + dir).clamp(1, 13);
    }
    if variant >= 7 {
        c.set(3, 3, YELLOW);
        c.set(12, 12, [255, 240, 160, 255]);
    }
    c
}

/// Ashlar wall blocks: big courses with a mortar line, a lit bevel and a hard
/// outline so a wall reads as a solid block against the floor.
fn draw_wall(variant: u32) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    // Palette rotation across the 16 wall ids gives each level a distinct feel.
    let schemes: [([u8; 3], [u8; 3], [u8; 3]); 6] = [
        ([132, 132, 146], [176, 176, 190], [74, 74, 88]), // grey granite
        ([146, 108, 72], [186, 146, 100], [86, 58, 36]),  // brown brick
        ([92, 104, 150], [134, 148, 196], [48, 56, 88]),  // blue stone
        ([90, 134, 90], [136, 190, 128], [44, 74, 44]),   // mossy
        ([148, 92, 92], [196, 136, 136], [84, 46, 46]),   // blood rock
        ([118, 118, 124], [162, 162, 170], [64, 64, 72]), // plain
    ];
    let (base, light, dark) = schemes[(variant as usize / 3) % schemes.len()];
    let base = [base[0], base[1], base[2], 255];
    let light = [light[0], light[1], light[2], 255];
    let dark = [dark[0], dark[1], dark[2], 255];

    c.fill(0, 0, 16, 16, base);

    // Four courses of four-pixel-high blocks, joints staggered every course.
    let offset = (variant % 4) as i32;
    for course in 0..4 {
        let y = course * 4;
        c.hline(0, y, 16, dark);
        if y + 1 < 16 {
            c.hline(0, y + 1, 16, light);
        }
        let stagger = ((course % 2) * 4 + offset) % 8;
        c.vline(stagger, y, 4, dark);
        c.vline((stagger + 8) % 16, y, 4, dark);
    }

    c.dither(0, 0, 16, 16, dark, 7, variant * 13 + 5);
    // Hard outline so a wall block has a crisp silhouette against the floor.
    c.frame(0, 0, 16, 16, [18, 18, 22, 255]);
    // Bevel: bright top/left, dark bottom/right, inside the outline.
    c.hline(1, 1, 14, light);
    c.vline(1, 1, 14, light);
    c.hline(1, 14, 14, dark);
    c.vline(14, 1, 14, dark);
    c
}

fn draw_letter(letter: u8, base: Canvas) -> Canvas {
    let mut c = base;
    // Darken first so the glyph pops. Transparent pixels stay transparent:
    // forest walls let the floor show through the gaps around the tree.
    for y in 0..16 {
        for x in 0..16 {
            let p = c.get(x, y);
            if p[3] == 0 {
                continue;
            }
            let d = [
                (p[0] as u32 * 2 / 3) as u8,
                (p[1] as u32 * 2 / 3) as u8,
                (p[2] as u32 * 2 / 3) as u8,
                p[3],
            ];
            c.set(x, y, d);
        }
    }
    let glyph = font8x8::BASIC_FONTS.get(letter as char);
    if let Some(g) = glyph {
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8u8 {
                if bits & (1u8 << col) != 0 {
                    c.set(4 + col as i32, 4 + row as i32, YELLOW);
                }
            }
        }
    }
    c
}

/// Engraved letters in forest levels are carved into a small dark plaque hung
/// on the single tree, rather than an opaque square covering the whole tile.
fn draw_forest_letter(letter: u8, variant: u32) -> Canvas {
    let mut c = draw_forest_wall(variant);
    for y in 4..13 {
        for x in 3..13 {
            let edge = x == 3 || x == 12 || y == 4 || y == 12;
            let plaque = if edge {
                [24, 52, 36, 230]
            } else {
                [10, 26, 18, 205]
            };
            let old = c.get(x, y);
            c.set(x, y, blend_pixel(old, plaque));
        }
    }
    draw_letter(letter, c)
}

/// A two-tile teleporter, drawn as a whirling stone arch. Rendered stretched
/// over 2x2 map tiles.
fn draw_teleporter(secret: bool) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    c.fill(0, 0, 16, 16, BLACK);
    let ring = if secret { LCYAN } else { LMAGENTA };
    let inner = if secret { CYAN } else { MAGENTA };
    // Stone frame.
    c.frame(0, 0, 16, 16, DGRAY);
    c.frame(1, 1, 14, 14, LGRAY);
    // Swirling portal.
    c.disc(8, 8, 6, [20, 10, 40, 255]);
    c.ring(8, 8, 5, inner);
    c.ring(8, 8, 4, ring);
    c.ring(8, 8, 2, LCYAN);
    c.set(8, 8, WHITE);
    c.line(3, 4, 7, 8, LCYAN);
    c.line(12, 12, 9, 9, ring);
    if secret {
        c.set(4, 3, YELLOW);
        c.set(12, 4, YELLOW);
        c.set(3, 11, YELLOW);
        c.set(13, 12, YELLOW);
    }
    c
}

fn draw_door(vertical: bool) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    c.fill(0, 0, 16, 16, [26, 18, 10, 255]);
    // Stone jambs.
    if vertical {
        c.vline(0, 0, 16, DGRAY);
        c.vline(15, 0, 16, DGRAY);
        c.fill(2, 1, 12, 14, [120, 74, 34, 255]);
        for x in [5, 8, 11] {
            c.vline(x, 1, 14, [86, 50, 22, 255]);
        }
    } else {
        c.hline(0, 0, 16, DGRAY);
        c.hline(0, 15, 16, DGRAY);
        c.fill(1, 2, 14, 12, [120, 74, 34, 255]);
        for y in [5, 8, 11] {
            c.hline(1, y, 14, [86, 50, 22, 255]);
        }
    }
    // Iron bands and a keyhole.
    if vertical {
        c.hline(2, 4, 12, [52, 52, 60, 255]);
        c.hline(2, 11, 12, [52, 52, 60, 255]);
        c.disc(8, 8, 2, YELLOW);
        c.fill(8, 8, 1, 3, BLACK);
    } else {
        c.vline(4, 2, 12, [52, 52, 60, 255]);
        c.vline(11, 2, 12, [52, 52, 60, 255]);
        c.disc(8, 8, 2, YELLOW);
        c.fill(8, 8, 1, 3, BLACK);
    }
    c
}

/// A cracked stone block. The last three ids (`0x8F..0x91`) hide a potion,
/// scroll or key, so they get a faint glint.
fn draw_cracked(variant: u32) -> Canvas {
    let mut c = draw_wall(0);
    let crack = [16, 14, 18, 255];
    let seed = variant * 37 + 3;
    let mut x = 2 + (Canvas::hash(variant as i32, 0, seed) % 10) as i32;
    let mut y = 1;
    while y < 15 {
        c.set(x, y, crack);
        if Canvas::hash(x, y, seed) % 3 == 0 {
            c.set(x + 1, y, crack);
        }
        if Canvas::hash(y, x, seed) % 2 == 0 {
            x += if Canvas::hash(y, y, seed) % 2 == 0 {
                1
            } else {
                -1
            };
        }
        x = x.clamp(1, 14);
        y += 1;
    }
    if variant >= 7 {
        c.set(3, 3, YELLOW);
        c.set(12, 12, [255, 240, 160, 255]);
    }
    c
}

fn draw_item(kind: u8) -> Canvas {
    let mut c = Canvas::new(CELL, CELL);
    match kind {
        0 => {
            // Healing potion.
            c.fill(6, 3, 4, 2, LGRAY); // cork
            c.fill(5, 5, 6, 8, [40, 40, 60, 255]);
            c.frame(5, 5, 6, 8, LGRAY);
            c.fill(6, 8, 4, 4, LRED);
            c.set(7, 9, WHITE);
        }
        1 => {
            // Scroll of spells: randomly bolts or nukes.
            c.fill(3, 4, 10, 9, [230, 220, 170, 255]);
            c.frame(3, 4, 10, 9, BROWN);
            c.hline(5, 6, 6, BROWN);
            c.hline(5, 9, 6, BROWN);
            // A little lightning bolt.
            c.line(8, 5, 6, 9, LBLUE);
            c.line(6, 9, 9, 9, LBLUE);
            c.line(9, 9, 7, 12, LCYAN);
        }
        2 => {
            // Key.
            c.disc(10, 6, 2, YELLOW);
            c.disc(10, 6, 1, BLACK);
            c.fill(4, 5, 7, 2, YELLOW);
            c.fill(4, 7, 2, 2, YELLOW);
            c.fill(7, 7, 2, 2, YELLOW);
        }
        _ => {
            // Treasure chest.
            c.fill(3, 6, 10, 7, BROWN);
            c.frame(3, 6, 10, 7, [90, 55, 25, 255]);
            c.fill(3, 6, 10, 3, [120, 75, 35, 255]);
            c.fill(7, 8, 2, 3, YELLOW);
            c.set(4, 7, YELLOW);
            c.set(11, 7, YELLOW);
        }
    }
    c
}

/// Standard 16-colour EGA/CGA palette, indexed by bitplane value.
pub fn ega_color(i: u8) -> Rgba {
    const PALETTE: [Rgba; 16] = [
        BLACK, BLUE, GREEN, CYAN, RED, MAGENTA, BROWN, LGRAY, DGRAY, LBLUE, LGREEN, LCYAN, LRED,
        LMAGENTA, YELLOW, WHITE,
    ];
    PALETTE[(i & 15) as usize]
}

/// The original game's 16x16 player frames, lifted straight from the EGA
/// character set embedded in `CATACOMB.EXE` (tiles 256..319).
fn draw_player_frame(dir: u32, stage: u32) -> Canvas {
    let src = crate::player_art::FRAMES[((dir & 3) * 4 + (stage & 3)) as usize];
    let mut c = Canvas::new(CELL, CELL);
    for (i, ch) in src.chars().enumerate() {
        if let Some(v) = ch.to_digit(16) {
            let x = (i % crate::player_art::FRAME_SIZE) as i32;
            let y = (i / crate::player_art::FRAME_SIZE) as i32;
            c.set(x, y, ega_color(v as u8));
        }
    }
    c
}

/// Global atlas-frame index for a monster kind and its (direction, stage)
/// frame. Kinds 0..5 each have 16 frames; the two guns have one frame each.
pub fn monster_frame_index(kind: u8, idx: usize) -> u32 {
    match kind {
        0..=5 => kind as u32 * 16 + idx as u32,
        6 => 96,
        7 => 97,
        _ => 0,
    }
}

/// Draw one original monster frame, centred in a padded 40x40 cell. The
/// frame tables come from `CATACOMB.EXE`'s EGA character set; the pixel grid
/// is `size * 8` on a side (16, 24, 32 or 40).
fn draw_monster_frame(kind: u8, idx: usize) -> Canvas {
    let (frames, size) = crate::monster_art::frames(kind);
    let src = frames[idx];
    let mut c = Canvas::new(MON_CELL, MON_CELL);
    let off = ((MON_CELL - size as u32) / 2) as i32;
    for (i, ch) in src.chars().enumerate() {
        if let Some(v) = ch.to_digit(16) {
            let x = (i % size) as i32 + off;
            let y = (i / size) as i32 + off;
            c.set(x, y, ega_color(v as u8));
        }
    }
    c
}

/// The original player missile: an 8x8 (small) or 16x16 (big) fireball,
/// lifted from the EGA character set in `CATACOMB.EXE`. `OBJECTS.C` gives the
/// shot `size=1`, `stages=2`, `dirmask=3` and the big shot `size=2`, `stages=2`,
/// `dirmask=3`; both are indexed `dir * 2 + stage`.
fn draw_player_shot(big: bool, dir: u32, stage: u32) -> Canvas {
    let frames = if big {
        crate::shot_art::BIG_FRAMES
    } else {
        crate::shot_art::SMALL_FRAMES
    };
    let size = if big {
        crate::shot_art::BIG_SIZE
    } else {
        crate::shot_art::SMALL_SIZE
    };
    let src = frames[((dir & 3) * 2 + (stage & 1)) as usize];
    let mut c = Canvas::new(CELL, CELL);
    for (i, ch) in src.chars().enumerate() {
        if let Some(v) = ch.to_digit(16) {
            let x = (i % size) as i32;
            let y = (i / size) as i32;
            c.set(x, y, ega_color(v as u8));
        }
    }
    c
}

pub struct Atlas {
    pub texture: Vec<u8>,
}

pub fn build_atlas() -> Atlas {
    let mut big = Canvas::new(ATLAS_SIZE, ATLAS_SIZE);
    let mut put = |cell: u32, canvas: &Canvas| {
        let cx = (cell % ATLAS_CELLS) as i32 * CELL as i32;
        let cy = (cell / ATLAS_CELLS) as i32 * CELL as i32;
        big.blit(canvas, cx, cy);
    };

    for v in 0..4 {
        put(CELL_FLOOR + v, &draw_floor(v));
    }
    for v in 0..16 {
        put(CELL_WALL + v, &draw_wall(v));
    }
    for v in 0..16 {
        // Deepen the bevel for the rarer "special" wall ids so they read
        // differently on the map.
        let mut base = draw_wall(v % 6);
        if v >= 10 {
            base.frame(0, 0, 16, 16, YELLOW);
        }
        put(CELL_WALL + v, &base);
    }
    for letter in b'a'..=b'z' {
        let base = draw_wall(0);
        put(
            CELL_LETTER + (letter - b'a') as u32,
            &draw_letter(letter, base),
        );
    }
    for k in 0..4u8 {
        put(CELL_ITEM + k as u32, &draw_item(k));
    }
    for v in 0..10u32 {
        put(CELL_CRACK + v, &draw_cracked(v));
    }
    put(CELL_DOOR_V, &draw_door(true));
    put(CELL_DOOR_H, &draw_door(false));
    put(CELL_TELEPORT, &draw_teleporter(false));
    put(CELL_SECRET, &draw_teleporter(true));

    // Forest paint uses the same tile ids, so switching themes never changes
    // collision or gameplay; it only picks a different atlas row here.
    for v in 0..4 {
        put(CELL_FOREST_FLOOR + v, &draw_forest_floor(v));
    }
    for v in 0..16 {
        put(CELL_FOREST_WALL + v, &draw_forest_wall(v));
    }
    for v in 0..10 {
        put(CELL_FOREST_CRACK + v, &draw_forest_crack(v));
    }
    for (i, letter) in (b'a'..=b'z').enumerate() {
        put(
            CELL_FOREST_LETTER + i as u32,
            &draw_forest_letter(letter, i as u32 % 16),
        );
    }

    for dir in 0..4u32 {
        for stage in 0..4u32 {
            put(
                CELL_PLAYER + dir * 4 + stage,
                &draw_player_frame(dir, stage),
            );
        }
    }
    for dir in 0..4u32 {
        for stage in 0..2u32 {
            put(
                CELL_SHOT + dir * 2 + stage,
                &draw_player_shot(false, dir, stage),
            );
            put(
                CELL_SUPER_SHOT + dir * 2 + stage,
                &draw_player_shot(true, dir, stage),
            );
        }
    }
    let mut spark = Canvas::new(CELL, CELL);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let x = (8.0 + a.cos() * 6.0).round() as i32;
        let y = (8.0 + a.sin() * 6.0).round() as i32;
        spark.set(x, y, YELLOW);
        spark.set(8, 8, WHITE);
    }
    put(CELL_SPARK, &spark);

    let mut blood = Canvas::new(CELL, CELL);
    blood.disc(8, 8, 4, [150, 20, 20, 220]);
    blood.disc(6, 6, 2, [200, 40, 40, 220]);
    blood.disc(11, 10, 2, [120, 10, 10, 220]);
    put(CELL_BLOOD, &blood);

    let mut boom = Canvas::new(CELL, CELL);
    boom.disc(8, 8, 7, [255, 170, 40, 90]);
    boom.disc(8, 8, 5, [255, 200, 60, 160]);
    boom.disc(8, 8, 3, [255, 240, 160, 220]);
    boom.disc(8, 8, 1, WHITE);
    put(CELL_BOOM, &boom);

    let mut flame = Canvas::new(CELL, CELL);
    flame.fill(6, 4, 4, 10, RED);
    flame.fill(7, 2, 2, 4, YELLOW);
    flame.set(8, 1, WHITE);
    put(CELL_FLAME, &flame);

    // Solid swatches for HUD panels.
    let mut white = Canvas::new(CELL, CELL);
    white.fill(0, 0, 16, 16, WHITE);
    put(CELL_WHITE, &white);
    let mut black = Canvas::new(CELL, CELL);
    black.fill(0, 0, 16, 16, BLACK);
    put(CELL_BLACK, &black);

    // Original monster sprites occupy a second region of the atlas with
    // 40x40 cells (the largest creature, the dragon, is 40 pixels wide).
    for kind in 0..8u8 {
        let count = crate::monster_art::frames(kind).0.len();
        for idx in 0..count {
            let cell = monster_frame_index(kind, idx);
            let cx = (cell % MON_COLS) * MON_CELL;
            let cy = MON_Y0 + (cell / MON_COLS) * MON_CELL;
            big.blit(&draw_monster_frame(kind, idx), cx as i32, cy as i32);
        }
    }
    Atlas { texture: big.px }
}

/// A small monochrome atlas for `font8x8` text.
pub struct FontAtlas {
    pub texture: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

pub const FONT_COLS: u32 = 16;
pub const FONT_ROWS: u32 = 6;

pub fn build_font() -> FontAtlas {
    let w = FONT_COLS * 8;
    let h = FONT_ROWS * 8;
    let mut px = vec![0u8; (w * h * 4) as usize];
    for code in 32u32..128 {
        let idx = code - 32;
        let cx = (idx % FONT_COLS) * 8;
        let cy = (idx / FONT_COLS) * 8;
        let ch = char::from_u32(code).unwrap();
        if let Some(glyph) = font8x8::BASIC_FONTS.get(ch) {
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8u32 {
                    if bits & (1u8 << col) != 0 {
                        let x = cx + col;
                        let y = cy + row as u32;
                        let i = ((y * w + x) * 4) as usize;
                        px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }
        }
    }
    FontAtlas {
        texture: px,
        width: w,
        height: h,
    }
}

pub fn font_uv(code: u32) -> ([f32; 2], [f32; 2]) {
    let idx = code.saturating_sub(32);
    let cx = idx % FONT_COLS;
    let cy = idx / FONT_COLS;
    let step = 1.0 / FONT_COLS as f32;
    let vstep = 1.0 / FONT_ROWS as f32;
    (
        [cx as f32 * step, cy as f32 * vstep],
        [(cx + 1) as f32 * step, (cy + 1) as f32 * vstep],
    )
}

/// Write an RGBA buffer as a P6 PPM (alpha composited over dark grey) for the
/// dev tools in `tools/`.
pub fn dump_ppm(path: &str, px: &[u8], w: u32, h: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for i in (0..px.len()).step_by(4) {
        let a = px[i + 3] as u32;
        for c in 0..3 {
            let v = (px[i + c] as u32 * a + 40 * (255 - a)) / 255;
            out.push(v as u8);
        }
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{} {}\n255\n", w, h)?;
    f.write_all(&out)?;
    f.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_frames_are_populated() {
        for dir in 0..4u32 {
            for stage in 0..4u32 {
                let frame = draw_player_frame(dir, stage);
                assert_eq!(frame.px.len(), (CELL * CELL * 4) as usize);
                let opaque = frame.px.chunks_exact(4).filter(|p| p[3] != 0).count();
                assert!(
                    opaque > 80,
                    "player frame dir {dir} stage {stage} only has {opaque} opaque pixels"
                );
                assert!(
                    opaque < 256,
                    "player frame dir {dir} stage {stage} has no cut-out"
                );
            }
        }
    }

    #[test]
    fn player_frames_are_all_distinct() {
        let mut seen = std::collections::HashSet::new();
        for dir in 0..4u32 {
            for stage in 0..4u32 {
                let frame = draw_player_frame(dir, stage);
                assert!(
                    seen.insert(frame.px),
                    "player frame dir {dir} stage {stage} duplicates an earlier one"
                );
            }
        }
    }

    #[test]
    fn forest_cells_stay_inside_the_atlas_without_overlap() {
        let ranges = [
            (CELL_FOREST_FLOOR, CELL_FOREST_FLOOR + 3),
            (CELL_FOREST_WALL, CELL_FOREST_WALL + 15),
            (CELL_FOREST_CRACK, CELL_FOREST_CRACK + 9),
            (CELL_FOREST_LETTER, CELL_FOREST_LETTER + 25),
        ];
        for (first, last) in ranges {
            assert!(last < ATLAS_CELLS * ATLAS_CELLS);
            assert!(
                last < (MON_Y0 / CELL) * ATLAS_CELLS,
                "forest range {first}..={last} would overlap the monster region"
            );
            for (other_first, other_last) in ranges {
                if other_first == first {
                    continue;
                }
                assert!(
                    last < other_first || other_last < first,
                    "forest range {first}..={last} overlaps {other_first}..={other_last}"
                );
            }
            for other in [
                CELL_FLOOR,
                CELL_WALL + 15,
                CELL_CRACK + 9,
                CELL_TELEPORT,
                CELL_SECRET,
                CELL_ITEM + 3,
                CELL_PLAYER + 15,
            ] {
                assert!(
                    other < first || other > last,
                    "cell {other} overlaps the forest range {first}..={last}"
                );
            }
        }
    }

    #[test]
    fn forest_tiles_are_green_distinct_woodland_art() {
        assert_ne!(draw_wall(0).px, draw_forest_wall(0).px);
        assert_ne!(draw_floor(0).px, draw_forest_floor(0).px);

        // Variant 0 uses the supplied spruce exactly. There is one centred
        // tree: a dark outline at the tip and pale-green crown above it, with
        // transparent corners so the forest floor remains visible.
        let spruce = draw_forest_wall(0);
        assert_eq!(spruce.get(0, 0), TRANSPARENT);
        assert_eq!(spruce.get(15, 0), TRANSPARENT);
        assert_eq!(spruce.get(7, 0), [10, 21, 18, 255]);
        assert_eq!(spruce.get(7, 1), [155, 211, 160, 255]);
        assert_eq!(draw_forest_letter(b'a', 0).get(0, 0), TRANSPARENT);

        for count in [4u32, 16, 10] {
            let mut seen = std::collections::HashSet::new();
            for v in 0..count {
                let art = match count {
                    4 => draw_forest_floor(v),
                    16 => draw_forest_wall(v),
                    _ => draw_forest_crack(v),
                };
                assert!(
                    seen.insert(art.px),
                    "forest variant {v} duplicates an earlier one"
                );
            }
        }

        // The atlas really contains the new painters, not empty cells.
        let atlas = build_atlas();
        let cell = CELL_FOREST_WALL + 5;
        let x = (cell % ATLAS_CELLS) * CELL;
        let y = (cell / ATLAS_CELLS) * CELL;
        let mut got = vec![0u8; (CELL * CELL * 4) as usize];
        for row in 0..CELL as usize {
            let src = ((y as usize + row) * ATLAS_SIZE as usize + x as usize) * 4;
            let dst = row * CELL as usize * 4;
            got[dst..dst + CELL as usize * 4]
                .copy_from_slice(&atlas.texture[src..src + CELL as usize * 4]);
        }
        assert_eq!(got, draw_forest_wall(5).px);
    }

    #[test]
    fn player_cells_stay_inside_the_atlas() {
        let last = CELL_PLAYER + 15;
        assert!(last < ATLAS_CELLS * ATLAS_CELLS);
        // The 16 player cells must not collide with the other allocations.
        for other in [
            CELL_FLOOR + 3,
            CELL_WALL + 15,
            CELL_ITEM + 3,
            CELL_WHITE,
            CELL_BLACK,
            CELL_SHOT,
            CELL_SUPER_SHOT,
            CELL_SPARK,
            CELL_BLOOD,
            CELL_BOOM,
            CELL_FLAME,
        ] {
            assert!(
                other < CELL_PLAYER || other > last,
                "cell {other} overlaps the player range {CELL_PLAYER}..={last}"
            );
        }
    }

    #[test]
    fn shot_frames_are_populated_and_distinct() {
        for big in [false, true] {
            let mut seen = std::collections::HashSet::new();
            for dir in 0..4u32 {
                for stage in 0..2u32 {
                    let frame = draw_player_shot(big, dir, stage);
                    let opaque = frame.px.chunks_exact(4).filter(|p| p[3] != 0).count();
                    assert!(
                        opaque > 15,
                        "shot frame big={big} dir={dir} stage={stage} only has {opaque} pixels"
                    );
                    assert!(
                        opaque < (CELL * CELL) as usize,
                        "shot frame big={big} dir={dir} stage={stage} has no cut-out"
                    );
                    assert!(
                        seen.insert(frame.px),
                        "shot frame big={big} dir={dir} stage={stage} duplicates an earlier one"
                    );
                }
            }
        }
    }

    #[test]
    fn shot_cells_stay_inside_the_atlas() {
        let ranges = [
            (CELL_SHOT, CELL_SHOT + 7),
            (CELL_SUPER_SHOT, CELL_SUPER_SHOT + 7),
        ];
        for (first, last) in ranges {
            assert!(last < ATLAS_CELLS * ATLAS_CELLS);
            for other in [
                CELL_FLOOR + 3,
                CELL_WALL + 15,
                CELL_ITEM + 3,
                CELL_PLAYER + 15,
                CELL_LETTER,
                CELL_CRACK + 9,
            ] {
                assert!(
                    other < first || other > last,
                    "cell {other} overlaps the shot range {first}..={last}"
                );
            }
        }
        assert!(CELL_SHOT + 7 < CELL_SUPER_SHOT);
    }

    #[test]
    fn monster_frames_are_populated_and_distinct() {
        for kind in 0..8u8 {
            let (frames, size) = crate::monster_art::frames(kind);
            let mut seen = std::collections::HashSet::new();
            for (idx, src) in frames.iter().enumerate() {
                assert_eq!(
                    src.chars().count(),
                    size * size,
                    "kind {kind} frame {idx} size"
                );
                let frame = draw_monster_frame(kind, idx);
                let opaque = frame.px.chunks_exact(4).filter(|p| p[3] != 0).count();
                assert!(
                    opaque > 20,
                    "monster {kind} frame {idx} only has {opaque} pixels"
                );
                assert!(
                    opaque < (MON_CELL * MON_CELL) as usize,
                    "monster {kind} frame {idx} has no cut-out"
                );
                assert!(
                    seen.insert(frame.px),
                    "monster {kind} frame {idx} duplicates an earlier frame"
                );
            }
        }
    }

    #[test]
    fn dragon_frame_is_assembled_head_up() {
        // The shareware dragon starts at tile 987. Using the later Catacomb II
        // tile 1143 loads a different frame: its silhouette is noisy and its
        // feet/head rows have almost the same width, giving the familiar
        // upside-down look. The real frame is broad across the shoulders at
        // the top and tapers to two legs at the bottom.
        let (frames, size) = crate::monster_art::frames(4);
        let row_opaque = |y: usize| {
            frames[0][y * size..(y + 1) * size]
                .chars()
                .filter(|c| *c != '.')
                .count()
        };
        assert!(
            row_opaque(1) > row_opaque(size - 2) * 2,
            "dragon head row is too narrow"
        );
        assert!(
            row_opaque(size - 1) < row_opaque(2) / 2,
            "dragon feet should taper"
        );
    }

    #[test]
    fn monster_cells_stay_inside_the_atlas() {
        let last = monster_frame_index(7, 0);
        let cx = last % MON_COLS;
        let cy = last / MON_COLS;
        assert!(cx * MON_CELL + MON_CELL <= ATLAS_SIZE);
        assert!(cy * MON_CELL + MON_Y0 + MON_CELL <= ATLAS_SIZE);
        // The monster region must not overlap the ordinary 16x16 cells.
        assert!(MON_Y0 >= CELL * 16);
    }

    #[test]
    fn monster_cell_uvs_point_into_the_monster_region() {
        let step = 1.0 / ATLAS_SIZE as f32;
        for (frame, expect_col, expect_row) in
            [(0u32, 0u32, 0u32), (24, 24, 0), (25, 0, 1), (97, 22, 3)]
        {
            let (uv0, uv1) = monster_cell_uv(frame);
            let expected_x = expect_col as f32 * MON_CELL as f32 * step;
            let expected_y = (MON_Y0 + expect_row * MON_CELL) as f32 * step;
            assert!((uv0[0] - expected_x).abs() < 1e-6, "frame {frame} u0");
            assert!((uv0[1] - expected_y).abs() < 1e-6, "frame {frame} v0");
            assert!(
                (uv1[0] - uv0[0] - MON_CELL as f32 * step).abs() < 1e-6,
                "frame {frame} u1"
            );
            assert!(
                (uv1[1] - uv0[1] - MON_CELL as f32 * step).abs() < 1e-6,
                "frame {frame} v1"
            );
        }
    }
}
