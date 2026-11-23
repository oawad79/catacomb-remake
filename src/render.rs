//! Builds the frame as a flat list of textured quads in virtual 640x400 space.

use bytemuck::{Pod, Zeroable};

use crate::art::*;
use crate::audio::{PIT_CLOCK, Sfx};
use crate::custom_monster::{
    BUILTIN_COUNT as BUILTIN_MONSTER_COUNT, CustomMonster, GRID as MONSTER_GRID,
    MAX_FRAMES as DESIGNER_MAX_FRAMES, MIN_SEVERITY, PALETTE as MONSTER_PALETTE,
    TRANSPARENT as MONSTER_TRANSPARENT, builtin_monsters,
};
use crate::game::{
    BODY_MAX, ConfigRow, DESIGNER_CANVAS_X, DESIGNER_CANVAS_Y, DESIGNER_CHECKBOX_STEP,
    DESIGNER_FRAME_ADD_X, DESIGNER_FRAME_BUTTON_W, DESIGNER_FRAME_CELL, DESIGNER_FRAME_DEL_X,
    DESIGNER_FRAME_GAP, DESIGNER_FRAME_X, DESIGNER_FRAME_Y, DESIGNER_OPTION_X, DESIGNER_OPTION_Y,
    DESIGNER_PALETTE_CELL, DESIGNER_PALETTE_COLS, DESIGNER_PALETTE_GAP, DESIGNER_PALETTE_X,
    DESIGNER_PALETTE_Y, DESIGNER_PANEL_W, DESIGNER_PANEL_X, DESIGNER_PIXEL,
    DESIGNER_SEVERITY_LESS_X, DESIGNER_SEVERITY_MORE_X, DESIGNER_SEVERITY_X, DESIGNER_SMALL_BUTTON,
    DESIGNER_SPEED_LESS_X, DESIGNER_SPEED_LESS_Y, DESIGNER_SPEED_MORE_X, DESIGNER_SPEED_X,
    DESIGNER_SPEED_Y, DESIGNER_TEMPLATE_CELL, DESIGNER_TEMPLATE_COLS, DESIGNER_TEMPLATE_ROWS,
    DESIGNER_TEMPLATE_X, DesignerAction, DesignerOption, EDITOR_BOTTOM, EDITOR_BUTTON_Y,
    EDITOR_PALETTE_CELL, EDITOR_PANEL_W, EDITOR_PANEL_X, EDITOR_ROW_STEP, EDITOR_ROW_Y, EDITOR_TOP,
    EditorBrush, EditorRow, EditorSource, EffectKind, Game, Mode, PaintTheme, SOUND_FIELD_X,
    SOUND_LIST_ROW_H, SOUND_LIST_X, SOUND_LIST_Y, SOUND_MARGIN, SOUND_NAME_Y, SOUND_PITCH_Y,
    SOUND_PRESET_Y, SOUND_PRIORITY_Y, SOUND_SAMPLES_Y, SOUND_SCORE_Y, SOUND_WAVE_H, SOUND_WAVE_W,
    SOUND_WAVE_X, SOUND_WAVE_Y, SoundAction, SoundField, TILE_PX, TitleRow, VIRTUAL_H, VIRTUAL_W,
    designer_action_rect, designer_template_cell, editor_brush_at, editor_palette_cell,
    monster_behavior_name, monster_footprint, sound_control_rect, sound_list_offset,
};
use crate::level::{Level, T_CRACKED_FIRST, T_DOOR_H, T_DOOR_V, T_WALL_FIRST, T_WALL_LAST};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

pub const ATTR_DESC: [ash::vk::VertexInputAttributeDescription; 3] = [
    ash::vk::VertexInputAttributeDescription {
        binding: 0,
        location: 0,
        format: ash::vk::Format::R32G32_SFLOAT,
        offset: 0,
    },
    ash::vk::VertexInputAttributeDescription {
        binding: 0,
        location: 1,
        format: ash::vk::Format::R32G32_SFLOAT,
        offset: 8,
    },
    ash::vk::VertexInputAttributeDescription {
        binding: 0,
        location: 2,
        format: ash::vk::Format::R32G32B32A32_SFLOAT,
        offset: 16,
    },
];

pub struct Batch {
    pub atlas: Vec<Vertex>,
    pub font: Vec<Vertex>,
}

impl Default for Batch {
    fn default() -> Self {
        Batch {
            atlas: Vec::with_capacity(8192),
            font: Vec::with_capacity(4096),
        }
    }
}

fn push_quad(
    dst: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    uv0: [f32; 2],
    uv1: [f32; 2],
    color: [f32; 4],
) {
    let v = [
        Vertex {
            pos: [x, y],
            uv: [uv0[0], uv0[1]],
            color,
        },
        Vertex {
            pos: [x + w, y],
            uv: [uv1[0], uv0[1]],
            color,
        },
        Vertex {
            pos: [x + w, y + h],
            uv: [uv1[0], uv1[1]],
            color,
        },
        Vertex {
            pos: [x, y],
            uv: [uv0[0], uv0[1]],
            color,
        },
        Vertex {
            pos: [x + w, y + h],
            uv: [uv1[0], uv1[1]],
            color,
        },
        Vertex {
            pos: [x, y + h],
            uv: [uv0[0], uv1[1]],
            color,
        },
    ];
    dst.extend_from_slice(&v);
}

impl Batch {
    pub fn clear(&mut self) {
        self.atlas.clear();
        self.font.clear();
    }

    pub fn cell(&mut self, x: f32, y: f32, w: f32, h: f32, cell: u32, color: [f32; 4]) {
        let (uv0, uv1) = cell_uv(cell);
        push_quad(&mut self.atlas, x, y, w, h, uv0, uv1, color);
    }

    /// Draw a monster frame from the atlas's 40x40 cell region. The padded cell
    /// is drawn at 2x scale (80 virtual pixels) centred on the creature; the
    /// sprite itself sits centred inside the cell at its native size.
    pub fn monster_cell(&mut self, x: f32, y: f32, frame: u32, color: [f32; 4]) {
        self.monster_cell_scaled(x, y, frame, MON_CELL as f32 * 2.0, color);
    }

    /// Draw the same padded monster cell at an arbitrary virtual size. The
    /// editor uses 40px thumbnails so a whole spawn footprint stays readable.
    pub fn monster_cell_scaled(&mut self, x: f32, y: f32, frame: u32, size: f32, color: [f32; 4]) {
        let (uv0, uv1) = monster_cell_uv(frame);
        push_quad(&mut self.atlas, x, y, size, size, uv0, uv1, color);
    }

    pub fn text(&mut self, x: f32, y: f32, size: f32, s: &str, color: [f32; 4]) {
        let mut cx = x;
        for ch in s.chars() {
            let code = (ch as u32).clamp(32, 127);
            if code != 32 {
                let (uv0, uv1) = font_uv(code);
                push_quad(
                    &mut self.font,
                    cx,
                    y,
                    8.0 * size,
                    8.0 * size,
                    uv0,
                    uv1,
                    color,
                );
            }
            cx += 8.0 * size;
        }
    }

    pub fn text_center(&mut self, cx: f32, y: f32, size: f32, s: &str, color: [f32; 4]) {
        let w = s.chars().count() as f32 * 8.0 * size;
        self.text(cx - w * 0.5, y, size, s, color);
    }

    /// Centred text with a drop shadow, for headlines over busy backdrops.
    pub fn text_center_shadow(&mut self, cx: f32, y: f32, size: f32, s: &str, color: [f32; 4]) {
        let w = s.chars().count() as f32 * 8.0 * size;
        let x = cx - w * 0.5;
        let off = (size * 0.75).max(1.0);
        self.text(x + off, y + off, size, s, [0.0, 0.0, 0.0, 0.8]);
        self.text(x, y, size, s, color);
    }
}

fn shade(v: f32) -> [f32; 4] {
    [v, v, v, 1.0]
}

pub fn build(game: &Game, b: &mut Batch) {
    b.clear();

    if game.splash {
        draw_splash(game, b);
        if game.confirm_quit {
            draw_confirm_quit(game, b);
        }
        return;
    }

    match game.mode {
        Mode::Title => draw_title(game, b),
        Mode::Config => {
            draw_config(game, b);
            return;
        }
        Mode::Editor => {
            draw_editor(game, b);
            return;
        }
        Mode::MonsterDesigner => {
            draw_designer(game, b);
            return;
        }
        Mode::SoundDesigner => {
            draw_sound_designer(game, b);
            return;
        }
        _ => draw_world(game, b),
    }

    match game.mode {
        Mode::LevelComplete => {
            b.font.clear();
            solid_panel(b, 110.0, 140.0, 420.0, 120.0);
            b.text_center(VIRTUAL_W * 0.5, 152.0, 2.0, "LEVEL COMPLETE", YELLOW_F);
            let s = format!("LEVEL {} CLEARED", game.level_index + 1);
            b.text_center(VIRTUAL_W * 0.5, 182.0, 1.0, &s, WHITE_F);
            if let Some(next) = game.next_level {
                if next != game.level_index + 1 && next < crate::level::LEVEL_COUNT {
                    let s = format!("WARP TO LEVEL {}", next + 1);
                    b.text_center(VIRTUAL_W * 0.5, 198.0, 1.0, &s, CYAN_F);
                    let s = format!("SCORE  {:06}", game.score);
                    b.text_center(VIRTUAL_W * 0.5, 210.0, 1.0, &s, WHITE_F);
                } else {
                    let s = format!("SCORE  {:06}", game.score);
                    b.text_center(VIRTUAL_W * 0.5, 198.0, 1.0, &s, WHITE_F);
                }
            } else {
                let s = format!("SCORE  {:06}", game.score);
                b.text_center(VIRTUAL_W * 0.5, 198.0, 1.0, &s, WHITE_F);
            }
            b.text_center(
                VIRTUAL_W * 0.5,
                228.0,
                1.0,
                "PRESS FIRE TO CONTINUE",
                LGRAY_F,
            );
        }
        Mode::Dead => {
            b.font.clear();
            solid_panel(b, 140.0, 140.0, 360.0, 120.0);
            b.text_center(VIRTUAL_W * 0.5, 152.0, 2.0, "YOU DIED", RED_F);
            let s = format!("SCORE  {:06}", game.score);
            b.text_center(VIRTUAL_W * 0.5, 184.0, 1.0, &s, WHITE_F);
            b.text_center(
                VIRTUAL_W * 0.5,
                200.0,
                1.0,
                "THE CATACOMBS CLAIM ANOTHER",
                LGRAY_F,
            );
            b.text_center(VIRTUAL_W * 0.5, 224.0, 1.0, "PRESS FIRE", LGRAY_F);
        }
        Mode::Victory => {
            b.font.clear();
            solid_panel(b, 90.0, 110.0, 460.0, 180.0);
            b.text_center(VIRTUAL_W * 0.5, 122.0, 3.0, "THE END", YELLOW_F);
            b.text_center(
                VIRTUAL_W * 0.5,
                168.0,
                1.0,
                "GLAD YOU COULD MAKE IT",
                LGRAY_F,
            );
            let s = format!("FINAL SCORE  {:06}", game.score);
            b.text_center(VIRTUAL_W * 0.5, 190.0, 1.0, &s, WHITE_F);
            let s = format!(
                "TIME  {:.1} MIN   KILLS  {}",
                game.total_time / 60.0,
                game.kills
            );
            b.text_center(VIRTUAL_W * 0.5, 206.0, 1.0, &s, LGRAY_F);
            b.text_center(VIRTUAL_W * 0.5, 254.0, 1.0, "PRESS FIRE", LGRAY_F);
        }
        _ => {}
    }

    if game.attract {
        // Match the original's "--- DEMO --- / SPACE TO START" caption.
        b.cell(
            0.0,
            VIRTUAL_H - 24.0,
            VIRTUAL_W,
            24.0,
            CELL_BLACK,
            [0.0, 0.0, 0.0, 0.85],
        );
        let a = 0.6 + (game.time * 3.0).sin() * 0.15;
        b.text_center(
            VIRTUAL_W * 0.5,
            VIRTUAL_H - 18.0,
            1.0,
            "DEMO  -  PRESS FIRE TO PLAY",
            [1.0, 1.0, 0.45, a],
        );
    }

    if game.flash > 0.01 {
        let a = game.flash.min(1.0) * 0.6;
        b.cell(
            0.0,
            0.0,
            VIRTUAL_W,
            VIRTUAL_H,
            CELL_WHITE,
            [1.0, 1.0, 1.0, a],
        );
    }

    if game.confirm_quit {
        draw_confirm_quit(game, b);
    }
}

/// Drawn last so the confirmation stays readable over every mode, including
/// the splash and the death/level-complete panels. The splash asks before
/// closing the window; other modes ask before abandoning the run.
fn draw_confirm_quit(game: &Game, b: &mut Batch) {
    let exit_game = game.splash || game.mode == Mode::Title;
    let heading = if exit_game {
        "EXIT THE GAME?"
    } else {
        "RETURN TO MAIN MENU?"
    };
    let detail = if exit_game {
        "THE CATACOMBS WILL BE CLOSED"
    } else {
        "CURRENT RUN PROGRESS WILL BE LOST"
    };
    // Text is drawn in a second pass after every atlas quad, so the menu
    // lettering underneath would otherwise render on top of this dialog.
    // Drop those quads and use an opaque fill for the modal panel itself.
    b.font.clear();
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 0.88],
    );
    solid_panel(b, 100.0, 150.0, VIRTUAL_W - 200.0, 112.0);
    b.text_center_shadow(VIRTUAL_W * 0.5, 166.0, 2.0, heading, YELLOW_F);
    b.text_center(VIRTUAL_W * 0.5, 202.0, 1.0, detail, [0.72, 0.72, 0.78, 1.0]);
    b.text_center(
        VIRTUAL_W * 0.5,
        228.0,
        1.0,
        "ENTER / FIRE - YES     ESC - NO",
        CYAN_F,
    );
}

// Friendly colour constants for the batch API.
const WHITE_F: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const LGRAY_F: [f32; 4] = [0.72, 0.72, 0.75, 1.0];
const YELLOW_F: [f32; 4] = [1.0, 1.0, 0.35, 1.0];
const RED_F: [f32; 4] = [0.9, 0.2, 0.2, 1.0];
const CYAN_F: [f32; 4] = [0.4, 1.0, 1.0, 1.0];

fn panel(b: &mut Batch, x: f32, y: f32, w: f32, h: f32) {
    b.cell(x, y, w, h, CELL_BLACK, [0.0, 0.0, 0.0, 0.86]);
    panel_border(b, x, y, w, h);
}

/// Like [`panel`], but with a fully opaque interior for modal dialogs.
fn solid_panel(b: &mut Batch, x: f32, y: f32, w: f32, h: f32) {
    b.cell(x, y, w, h, CELL_BLACK, [0.0, 0.0, 0.0, 1.0]);
    panel_border(b, x, y, w, h);
}

fn panel_border(b: &mut Batch, x: f32, y: f32, w: f32, h: f32) {
    b.cell(x, y, w, 2.0, CELL_WHITE, [0.45, 0.45, 0.5, 1.0]);
    b.cell(x, y + h - 2.0, w, 2.0, CELL_WHITE, [0.45, 0.45, 0.5, 1.0]);
    b.cell(x, y, 2.0, h, CELL_WHITE, [0.45, 0.45, 0.5, 1.0]);
    b.cell(x + w - 2.0, y, 2.0, h, CELL_WHITE, [0.45, 0.45, 0.5, 1.0]);
}

fn draw_world(game: &Game, b: &mut Batch) {
    let shake_x = if game.shake > 0.0 {
        (game.time * 91.0).sin() * game.shake * 5.0
    } else {
        0.0
    };
    let shake_y = if game.shake > 0.0 {
        (game.time * 113.0).cos() * game.shake * 5.0
    } else {
        0.0
    };
    let ox = -game.cam.0 + shake_x;
    let oy = -game.cam.1 + shake_y;
    let theme = game.theme;

    let x0 = (game.cam.0 / 16.0).floor() as i32 - 1;
    let y0 = (game.cam.1 / 16.0).floor() as i32 - 1;
    let x1 = x0 + (VIRTUAL_W / 16.0) as i32 + 3;
    let y1 = y0 + (VIRTUAL_H / 16.0) as i32 + 3;

    let (px, py) = (game.player.x, game.player.y);
    let (bx0, by0, bx1, by1) = game.level.bounds;

    // ---- floor layer ----
    for ty in y0..=y1 {
        for tx in x0..=x1 {
            if tx < bx0 || ty < by0 || tx > bx1 || ty > by1 {
                continue;
            }
            let t = game.level.tile(tx, ty);
            let sx = tx as f32 * 16.0 + ox;
            let sy = ty as f32 * 16.0 + oy;
            // Scatter the floor variants with a hash so they do not form a
            // visible diagonal lattice across the map.
            let variant = (Canvas::hash(tx, ty, 0x51ed) >> 4) & 3;
            let dist = ((tx as f32 + 0.5 - px).powi(2) + (ty as f32 + 0.5 - py).powi(2)).sqrt();
            let light = (1.02 - dist * 0.012).clamp(0.80, 1.0);
            let floor_cell = match theme {
                PaintTheme::Catacomb => CELL_FLOOR + variant,
                PaintTheme::Forest => CELL_FOREST_FLOOR + variant,
            };
            b.cell(sx, sy, 16.0, 16.0, floor_cell, shade(light));

            if let Some(kind) = Level::item_kind(t) {
                b.cell(
                    sx,
                    sy,
                    16.0,
                    16.0,
                    CELL_ITEM + kind as u32,
                    shade(light.max(0.85)),
                );
            }
        }
    }

    // ---- wall layer ----
    for ty in y0..=y1 {
        for tx in x0..=x1 {
            if tx < bx0 || ty < by0 || tx > bx1 || ty > by1 {
                continue;
            }
            let t = game.level.tile(tx, ty);
            if !Level::is_solid_tile(t) {
                continue;
            }
            let sx = tx as f32 * 16.0 + ox;
            let sy = ty as f32 * 16.0 + oy;
            let dist = ((tx as f32 + 0.5 - px).powi(2) + (ty as f32 + 0.5 - py).powi(2)).sqrt();
            let light = (1.04 - dist * 0.010).clamp(0.88, 1.0);
            let variant = (Canvas::hash(tx, ty, 0x9a11) >> 5) & 3;
            let cell = wall_cell(t, theme, variant);
            // Drop shadow toward the viewer for a hint of height.
            b.cell(
                sx,
                sy + 13.0,
                16.0,
                5.0,
                CELL_BLACK,
                [0.0, 0.0, 0.0, 0.34 * light],
            );
            b.cell(sx, sy, 16.0, 16.0, cell, shade(light));
        }
    }

    // ---- goals: 2x2 portals drawn above the walls so they never hide ----
    let pulse = 0.86 + (game.time * 3.0).sin() * 0.06;
    for g in &game.level.goals {
        if g.x < x0 - 2 || g.x > x1 || g.y < y0 - 2 || g.y > y1 {
            continue;
        }
        let sx = g.x as f32 * 16.0 + ox;
        let sy = g.y as f32 * 16.0 + oy;
        let cell = if g.secret { CELL_SECRET } else { CELL_TELEPORT };
        b.cell(sx - 8.0, sy - 8.0, 32.0, 32.0, cell, shade(pulse));
    }

    // ---- entities, sorted by depth ----
    let mut drawables: Vec<(f32, EntityRef)> = Vec::new();
    for (i, m) in game.monsters.iter().enumerate() {
        if m.hp <= 0 && m.dead_timer <= 0.0 {
            continue;
        }
        drawables.push((m.y, EntityRef::Monster(i)));
    }
    for (i, s) in game.shots.iter().enumerate() {
        drawables.push((s.y, EntityRef::Shot(i)));
    }
    for (i, e) in game.effects.iter().enumerate() {
        drawables.push((e.y, EntityRef::Effect(i)));
    }
    drawables.push((game.player.y, EntityRef::Player));
    drawables.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, ent) in drawables {
        match ent {
            EntityRef::Monster(i) => {
                let m = &game.monsters[i];
                // The original object tables give walking monsters four
                // directions and four stages, indexed `dir * 4 + stage`. The
                // guns have a single frame. The sprite art is lifted from the
                // shareware CATACOMB.EXE character set.
                let idx = if m.is_turret() {
                    0
                } else {
                    (m.dir & 3) * 4 + (m.stage & 3)
                } as usize;
                let cell = monster_frame_index(m.kind, idx);
                let base = if m.hp <= 0 { 0.35 } else { 1.0 };
                let tint = if m.hurt > 0.15 {
                    [1.0, 0.5, 0.5, 1.0]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                };
                let color = [tint[0] * base, tint[1] * base, tint[2] * base, 1.0];
                if let Some(custom) = m
                    .custom
                    .and_then(|index| game.custom_monsters.get(index as usize))
                {
                    // A custom monster's current 64x64 frame is scaled over the
                    // footprint tiles. Designer severity grows that footprint,
                    // and therefore the sprite, while frame_time picks the frame.
                    let size = monster_footprint(m.kind, m.severity) as f32 * TILE_PX;
                    let frame = custom.frame_index_at_time(m.frame_time);
                    draw_custom_sprite(
                        b,
                        custom,
                        frame,
                        m.x * TILE_PX - size * 0.5 + ox,
                        m.y * TILE_PX - size * 0.5 + oy,
                        size,
                        color,
                        m.dir == 3,
                    );
                } else {
                    // The padded 40x40 cell is drawn at 2x (80 virtual pixels)
                    // centred on the creature; the opaque sprite inside it keeps
                    // its native size (size * 8 pixels, doubled).
                    b.monster_cell(
                        m.x * 16.0 - MON_CELL as f32 + ox,
                        m.y * 16.0 - MON_CELL as f32 + oy,
                        cell,
                        color,
                    );
                }
                if m.hp > 0 && m.max_hp > 3 {
                    let frac = (m.hp as f32 / m.max_hp as f32).clamp(0.0, 1.0);
                    let size = m.size as f32 * 16.0;
                    let bx = m.x * 16.0 - size * 0.5 + ox;
                    let by = m.y * 16.0 - size * 0.5 - 4.0 + oy;
                    b.cell(bx, by, size, 2.0, CELL_BLACK, [0.0, 0.0, 0.0, 1.0]);
                    b.cell(bx, by, size * frac, 2.0, CELL_WHITE, [0.9, 0.2, 0.2, 1.0]);
                }
            }
            EntityRef::Shot(i) => {
                let s = &game.shots[i];
                // Every missile uses the original EGA fireballs: `shot` is one
                // 8x8 char and `bigshot` is 2x2. At our 2x scale that is a 16px
                // and a 32px quad, centred on (s.x, s.y). Monster projectiles
                // share the player's sprite, facing and two-frame animation;
                // only collision ownership differs.
                let frame = s.dir * 2 + (s.stage & 1);
                let (cell, size) = if s.big {
                    (CELL_SUPER_SHOT + frame, 32.0)
                } else {
                    (CELL_SHOT + frame, 16.0)
                };
                b.cell(
                    s.x * 16.0 - size * 0.5 + ox,
                    s.y * 16.0 - size * 0.5 + oy,
                    size,
                    size,
                    cell,
                    WHITE_F,
                );
            }
            EntityRef::Effect(i) => {
                let e = &game.effects[i];
                let frac = (e.life / e.max_life).clamp(0.0, 1.0);
                let cell = match e.kind {
                    EffectKind::Spark => CELL_SPARK,
                    EffectKind::Blood => CELL_BLOOD,
                    EffectKind::Boom => CELL_BOOM,
                    EffectKind::Flame => CELL_FLAME,
                };
                let size = 16.0 * e.size * (1.0 + (1.0 - frac) * 0.6);
                b.cell(
                    e.x * 16.0 - size * 0.5 + ox,
                    e.y * 16.0 - size * 0.5 + oy,
                    size,
                    size,
                    cell,
                    [1.0, 1.0, 1.0, frac],
                );
            }
            EntityRef::Player => {
                let p = &game.player;
                // Shared with shot spawning so a missile always leaves in the
                // same direction the wizard is drawn facing.
                let dir = p.facing_dir();
                let walk_frame = (p.walk as i32) & 1;
                let stage = if p.hurt > 0.0 {
                    3
                } else if p.attack > 0.0 {
                    2
                } else {
                    walk_frame as u32
                };
                let bob = (p.bob * 1.7).sin();
                let tint = if p.invuln > 0.0 && (game.time * 20.0) as i32 % 2 == 0 {
                    [1.0, 1.0, 1.0, 0.45]
                } else {
                    WHITE_F
                };
                b.cell(
                    p.x * 16.0 - 16.0 + ox,
                    p.y * 16.0 - 16.0 + oy + bob,
                    32.0,
                    32.0,
                    CELL_PLAYER + dir * 4 + stage,
                    tint,
                );
            }
        }
    }

    draw_hud(game, b);
}

enum EntityRef {
    Player,
    Monster(usize),
    Shot(usize),
    Effect(usize),
}

fn wall_cell(t: u8, theme: PaintTheme, variant: u32) -> u32 {
    if t < 0x80 {
        // Engraved letter. Forest letters are carved into tree trunks.
        if (b'a'..=b'z').contains(&t) {
            return match theme {
                PaintTheme::Catacomb => CELL_LETTER + (t - b'a') as u32,
                PaintTheme::Forest => CELL_FOREST_LETTER + (t - b'a') as u32,
            };
        }
        return match theme {
            PaintTheme::Catacomb => CELL_WALL,
            PaintTheme::Forest => CELL_FOREST_WALL + variant,
        };
    }
    if Level::is_breakable(t) {
        return match theme {
            PaintTheme::Catacomb => CELL_CRACK + (t - T_CRACKED_FIRST) as u32,
            PaintTheme::Forest => CELL_FOREST_CRACK + ((t - T_CRACKED_FIRST) as u32 + variant) % 10,
        };
    }
    if t == T_DOOR_V {
        return CELL_DOOR_V;
    }
    if t == T_DOOR_H {
        return CELL_DOOR_H;
    }
    if (T_WALL_FIRST..=T_WALL_LAST).contains(&t) {
        return match theme {
            PaintTheme::Catacomb => CELL_WALL + (t - T_WALL_FIRST) as u32,
            PaintTheme::Forest => CELL_FOREST_WALL + ((t - T_WALL_FIRST) as u32 * 2 + variant) % 16,
        };
    }
    match theme {
        PaintTheme::Catacomb => CELL_WALL + 5,
        PaintTheme::Forest => CELL_FOREST_WALL + 5 + variant,
    }
}

fn draw_hud(game: &Game, b: &mut Batch) {
    let p = &game.player;
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        crate::game::HUD_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 0.78],
    );
    b.cell(
        0.0,
        crate::game::HUD_H - 2.0,
        VIRTUAL_W,
        2.0,
        CELL_WHITE,
        [0.35, 0.35, 0.4, 1.0],
    );

    // Row one.
    b.text(
        6.0,
        3.0,
        1.0,
        &format!("LV {:02}", game.level_index + 1),
        CYAN_F,
    );
    b.text(70.0, 3.0, 1.0, &format!("SCORE {:06}", game.score), WHITE_F);
    b.text(
        200.0,
        3.0,
        1.0,
        &format!("TOP {:06}", game.best.max(game.score)),
        LGRAY_F,
    );
    b.text(
        340.0,
        3.0,
        1.0,
        &format!("K {} P {} B {} N {}", p.keys, p.potions, p.bolts, p.nukes),
        [0.9, 0.85, 0.6, 1.0],
    );
    b.text(
        560.0,
        3.0,
        1.0,
        &format!("T {}", p.treasure),
        [1.0, 0.9, 0.4, 1.0],
    );

    // Row two: meters.
    b.text(6.0, 15.0, 1.0, "BODY", LGRAY_F);
    meter(
        b,
        42.0,
        15.0,
        110.0,
        (p.body / BODY_MAX).clamp(0.0, 1.0),
        [0.25, 0.85, 0.3, 1.0],
    );

    b.text(170.0, 15.0, 1.0, "SHOT", LGRAY_F);
    let full = p.power >= 0.999;
    let col = if full {
        [1.0, 0.4, 1.0, 1.0]
    } else {
        [0.35, 0.75, 1.0, 1.0]
    };
    meter(b, 206.0, 15.0, 110.0, p.power, col);

    if game.mode == Mode::Playing {
        b.text(
            340.0,
            15.0,
            1.0,
            &format!("TIME {:5.1}", game.time),
            [0.6, 0.65, 0.7, 1.0],
        );
    }

    if game.message_t > 0.0 && !game.message.is_empty() {
        let a = (game.message_t / 0.6).clamp(0.0, 1.0);
        let w = game.message.chars().count() as f32 * 8.0;
        b.cell(
            VIRTUAL_W * 0.5 - w * 0.5 - 6.0,
            VIRTUAL_H - 46.0,
            w + 12.0,
            14.0,
            CELL_BLACK,
            [0.0, 0.0, 0.0, 0.6 * a],
        );
        b.text_center(
            VIRTUAL_W * 0.5,
            VIRTUAL_H - 43.0,
            1.0,
            &game.message,
            [1.0, 0.95, 0.6, a],
        );
    }
}

fn meter(b: &mut Batch, x: f32, y: f32, w: f32, frac: f32, color: [f32; 4]) {
    b.cell(x, y, w, 7.0, CELL_BLACK, [0.1, 0.1, 0.1, 1.0]);
    b.cell(x, y, w, 1.0, CELL_WHITE, [0.25, 0.25, 0.3, 1.0]);
    b.cell(x, y + 6.0, w, 1.0, CELL_WHITE, [0.25, 0.25, 0.3, 1.0]);
    let fill = (w - 2.0) * frac.clamp(0.0, 1.0);
    if fill > 0.0 {
        b.cell(x + 1.0, y + 1.0, fill, 5.0, CELL_WHITE, color);
    }
}

/// Opening splash, drawn exactly once until the first key or click. It uses the
/// same EGA stone and extracted sprites as the game so it reads as part of the
/// original, not as a separate launcher window.
fn draw_splash(game: &Game, b: &mut Batch) {
    draw_menu_backdrop(game, b, 0.55, true);

    // Carved double border around the whole splash.
    panel(b, 18.0, 16.0, VIRTUAL_W - 36.0, VIRTUAL_H - 32.0);
    b.cell(
        24.0,
        22.0,
        VIRTUAL_W - 48.0,
        1.0,
        CELL_WHITE,
        [0.32, 0.28, 0.2, 1.0],
    );
    b.cell(
        24.0,
        VIRTUAL_H - 23.0,
        VIRTUAL_W - 48.0,
        1.0,
        CELL_WHITE,
        [0.32, 0.28, 0.2, 1.0],
    );

    let pulse = 0.78 + (game.time * 2.2).sin() * 0.22;
    b.text_center(
        VIRTUAL_W * 0.5,
        48.0,
        1.0,
        "A VULKAN TRIBUTE TO THE 1989 CLASSIC",
        [0.72, 0.74, 0.8, 1.0],
    );
    b.text_center_shadow(
        VIRTUAL_W * 0.5,
        72.0,
        4.4,
        "CATACOMB",
        [1.0, 0.94 * pulse, 0.42 * pulse, 1.0],
    );
    b.cell(
        160.0,
        128.0,
        VIRTUAL_W - 320.0,
        2.0,
        CELL_WHITE,
        [0.55, 0.48, 0.3, 1.0],
    );

    // The adventurer and the creatures waiting below, all from the game atlas.
    b.cell(
        112.0,
        200.0,
        32.0,
        32.0,
        CELL_PLAYER + 8,
        [1.0, 1.0, 1.0, 1.0],
    );
    for (i, (kind, x)) in [(0u8, 152.0), (1, 240.0), (2, 328.0), (4, 416.0)]
        .into_iter()
        .enumerate()
    {
        let bob = (game.time * 1.6 + i as f32 * 0.8).sin() * 2.5;
        b.monster_cell(
            x,
            192.0 + bob,
            monster_frame_index(kind, 4),
            [1.0, 1.0, 1.0, 1.0],
        );
    }
    b.cell(
        160.0,
        264.0,
        VIRTUAL_W - 320.0,
        2.0,
        CELL_WHITE,
        [0.55, 0.48, 0.3, 1.0],
    );

    b.text_center(
        VIRTUAL_W * 0.5,
        296.0,
        1.0,
        "ORIGINAL LEVEL DATA, EGA ART AND PC SPEAKER SOUNDS",
        [0.52, 0.56, 0.62, 1.0],
    );
    b.text_center(
        VIRTUAL_W * 0.5,
        320.0,
        1.0,
        "SOFTSOURCE / PC ARCADE, 1989",
        [0.42, 0.45, 0.5, 1.0],
    );
}

/// Shared menu backdrop. The selected paint theme changes the scenery behind
/// the menus too, so switching it is visible before starting a level.
fn draw_menu_backdrop(game: &Game, b: &mut Batch, darken: f32, splash_pattern: bool) {
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.02, 0.02, 0.04, 1.0],
    );
    for ty in 0..(VIRTUAL_H / 16.0) as i32 {
        for tx in 0..(VIRTUAL_W / 16.0) as i32 {
            let center_y = if splash_pattern { 10.0 } else { 11.0 };
            let max_d = if splash_pattern { 0.5 } else { 0.55 };
            let d = (((tx as f32 - 20.0).powi(2) + (ty as f32 - center_y).powi(2)).sqrt() * 0.02)
                .min(max_d);
            let l = if splash_pattern {
                ((1.0 - d) * 0.8).clamp(0.2, 0.72)
            } else {
                ((1.0 - d) * 0.72).clamp(0.18, 0.66)
            };
            // Forest walls are just the tree sprite with transparent gaps, so
            // give the menu backdrop a floor layer for those gaps to reveal.
            if matches!(game.theme, PaintTheme::Forest) {
                let floor_variant = ((tx + ty * 2).rem_euclid(4)) as u32;
                b.cell(
                    tx as f32 * 16.0,
                    ty as f32 * 16.0,
                    16.0,
                    16.0,
                    CELL_FOREST_FLOOR + floor_variant,
                    [l * 0.38, l * 0.55, l * 0.36, 1.0],
                );
            }
            let (cell, color) = match game.theme {
                PaintTheme::Catacomb => {
                    let variant = if splash_pattern {
                        (tx * 3 + ty * 5) % 7
                    } else {
                        (tx + ty) % 7
                    } as u32;
                    let blue = if splash_pattern { l * 1.04 } else { l * 1.05 };
                    (CELL_WALL + variant, [l, l, blue, 1.0])
                }
                PaintTheme::Forest => (
                    CELL_FOREST_WALL + ((tx * 3 + ty * 5) % 16) as u32,
                    [l * 0.55, l * 0.82, l * 0.52, 1.0],
                ),
            };
            b.cell(tx as f32 * 16.0, ty as f32 * 16.0, 16.0, 16.0, cell, color);
        }
    }
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, darken],
    );
}

fn draw_title(game: &Game, b: &mut Batch) {
    draw_menu_backdrop(game, b, 0.38, false);

    // One compact, consistently aligned menu panel.
    let px = 90.0;
    let py = 122.0;
    let pw = VIRTUAL_W - 180.0;
    let ph = 212.0;
    panel(b, px, py, pw, ph);
    b.cell(
        px + 3.0,
        py + 3.0,
        pw - 6.0,
        ph - 6.0,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 0.46],
    );

    b.text_center_shadow(
        VIRTUAL_W * 0.5,
        py + 10.0,
        3.2,
        "CATACOMB",
        [1.0, 0.95, 0.55, 1.0],
    );
    b.text_center(
        VIRTUAL_W * 0.5,
        py + 40.0,
        1.0,
        "ASH VULKAN TRIBUTE",
        [0.68, 0.72, 0.8, 1.0],
    );
    b.cell(
        px + 24.0,
        py + 56.0,
        pw - 48.0,
        1.0,
        CELL_WHITE,
        [0.42, 0.38, 0.30, 1.0],
    );

    let rows = game.title_rows();
    for (i, &row) in rows.iter().enumerate() {
        let y = py + 68.0 + i as f32 * 16.0;
        let focused = i == game.title_focus;

        if focused {
            b.cell(
                px + 12.0,
                y - 4.0,
                pw - 24.0,
                17.0,
                CELL_WHITE,
                [0.14, 0.17, 0.24, 0.95],
            );
            b.text(px + 20.0, y, 1.0, ">", YELLOW_F);
        }

        let label = match row {
            TitleRow::Mode => "MODE",
            TitleRow::Level => "LEVEL",
            TitleRow::Config => "CONFIG",
            TitleRow::Editor => "EDITOR",
            TitleRow::Monster => "MONSTER",
            TitleRow::Sound => "SOUND",
            TitleRow::Start => "START",
        };
        let label_color = if focused { WHITE_F } else { LGRAY_F };
        b.text(px + 38.0, y, 1.0, label, label_color);

        let value = match row {
            TitleRow::Mode => {
                let mode = if game.watabou { "WATABOU" } else { "ORIGINAL" };
                format!("<  {mode}  >")
            }
            TitleRow::Level => {
                let digits = if game.level_count() > 99 { 3 } else { 2 };
                format!("<  {:0width$}  >", game.title_choice + 1, width = digits)
            }
            TitleRow::Config => "PAINT / LEVEL ART".to_string(),
            TitleRow::Editor => "DRAW / PLACE MONSTERS".to_string(),
            TitleRow::Monster => "DESIGN CUSTOM SPRITES".to_string(),
            TitleRow::Sound => "BUILD PC SPEAKER VOICES".to_string(),
            TitleRow::Start => "PRESS FIRE / ENTER".to_string(),
        };
        let value_color = if focused {
            CYAN_F
        } else {
            [0.66, 0.70, 0.78, 1.0]
        };
        b.text(px + 185.0, y, 1.0, &value, value_color);
    }

    let hint_y = py + ph - 30.0;
    b.text_center(
        VIRTUAL_W * 0.5,
        hint_y,
        1.0,
        "UP / DOWN SELECT     LEFT / RIGHT CHANGE",
        [0.72, 0.76, 0.82, 1.0],
    );
    let second_hint = if game.watabou {
        "LEVEL PICKS ONE OF THE 500+ WATABOU DUNGEONS"
    } else {
        "FIRE / ENTER STARTS THE SELECTED LEVEL"
    };
    b.text_center(
        VIRTUAL_W * 0.5,
        hint_y + 12.0,
        1.0,
        second_hint,
        [0.58, 0.63, 0.7, 1.0],
    );

    // Short, scannable in-game reminder instead of a wall of text.
    b.text_center(
        VIRTUAL_W * 0.5,
        344.0,
        1.0,
        "PLAY   ARROWS MOVE / FACE     ALT STRAFE     CTRL FIRE",
        [0.60, 0.64, 0.70, 1.0],
    );
    b.text_center(
        VIRTUAL_W * 0.5,
        358.0,
        1.0,
        "ITEMS  P POTION   B BOLT   N NUKE   ESC MENU",
        [0.60, 0.64, 0.70, 1.0],
    );

    if game.best > 0 {
        let s = format!("TOP SCORE  {:06}", game.best);
        b.text_center(VIRTUAL_W * 0.5, 372.0, 1.0, &s, YELLOW_F);
    }
    let footer = if game.watabou {
        "WATABOU DUNGEONS - LARGE - ORIGINAL CATACOMB GAMEPLAY"
    } else {
        "ORIGINAL LEVELS - 1989 SOFTSOURCE / PC ARCADE"
    };
    b.text_center(VIRTUAL_W * 0.5, 386.0, 1.0, footer, [0.42, 0.45, 0.5, 1.0]);
}

/// Configuration screen. Paint is purely visual; the level grid, collision,
/// spawning and every other gameplay rule stay exactly the same.
fn draw_config(game: &Game, b: &mut Batch) {
    draw_menu_backdrop(game, b, 0.42, false);

    let px = 130.0;
    let py = 126.0;
    let pw = VIRTUAL_W - 260.0;
    let ph = 148.0;
    panel(b, px, py, pw, ph);
    b.cell(
        px + 3.0,
        py + 3.0,
        pw - 6.0,
        ph - 6.0,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 0.48],
    );

    b.text_center_shadow(VIRTUAL_W * 0.5, py + 10.0, 2.4, "CONFIGURATION", YELLOW_F);
    b.cell(
        px + 24.0,
        py + 42.0,
        pw - 48.0,
        1.0,
        CELL_WHITE,
        [0.42, 0.38, 0.30, 1.0],
    );

    let rows = [ConfigRow::Paint, ConfigRow::Back];
    for (i, row) in rows.iter().enumerate() {
        let y = py + 56.0 + i as f32 * 22.0;
        let focused = *row == game.config_focus;
        if focused {
            b.cell(
                px + 12.0,
                y - 4.0,
                pw - 24.0,
                17.0,
                CELL_WHITE,
                [0.14, 0.17, 0.24, 0.95],
            );
            b.text(px + 20.0, y, 1.0, ">", YELLOW_F);
        }
        let label = match row {
            ConfigRow::Paint => "PAINT",
            ConfigRow::Back => "BACK",
        };
        let label_color = if focused { WHITE_F } else { LGRAY_F };
        b.text(px + 38.0, y, 1.0, label, label_color);
        let value = match row {
            ConfigRow::Paint => {
                let theme = match game.theme {
                    PaintTheme::Catacomb => "CATACOMB",
                    PaintTheme::Forest => "FOREST",
                };
                format!("<  {theme}  >")
            }
            ConfigRow::Back => "RETURN TO MENU".to_string(),
        };
        let value_color = if focused { CYAN_F } else { LGRAY_F };
        b.text(px + 170.0, y, 1.0, &value, value_color);
    }

    b.text_center(
        VIRTUAL_W * 0.5,
        py + ph - 30.0,
        1.0,
        "UP/DOWN SELECT    LEFT/RIGHT CHANGE",
        [0.64, 0.68, 0.76, 1.0],
    );
    b.text_center(
        VIRTUAL_W * 0.5,
        py + ph - 15.0,
        1.0,
        "FIRE TOGGLE    ESC BACK",
        [0.64, 0.68, 0.76, 1.0],
    );
}

/// Level editor: a flat, unlit tile canvas on the left and a vertical settings
/// panel on the right. The map is the editor's owned `Game::level` copy, never
/// the embedded asset bytes.
fn draw_editor(game: &Game, b: &mut Batch) {
    let cam_x = game.editor.cam.0;
    let cam_y = game.editor.cam.1;
    let view_w = EDITOR_PANEL_X;
    let view_h = VIRTUAL_H - EDITOR_TOP - EDITOR_BOTTOM;
    let (bx0, by0, bx1, by1) = game.level.bounds;

    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 1.0],
    );

    let tx0 = (cam_x / TILE_PX).floor() as i32 - 1;
    let ty0 = (cam_y / TILE_PX).floor() as i32 - 1;
    let tx1 = tx0 + (view_w / TILE_PX).ceil() as i32 + 2;
    let ty1 = ty0 + (view_h / TILE_PX).ceil() as i32 + 2;

    // ---- tiles ----
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            if tx < bx0 || ty < by0 || tx > bx1 || ty > by1 {
                continue;
            }
            let sx = tx as f32 * TILE_PX - cam_x;
            let sy = ty as f32 * TILE_PX - cam_y + EDITOR_TOP;
            let t = game.level.tile(tx, ty);
            let variant = (Canvas::hash(tx, ty, 0x51ed) >> 4) & 3;
            let floor = match game.theme {
                PaintTheme::Catacomb => CELL_FLOOR + variant,
                PaintTheme::Forest => CELL_FOREST_FLOOR + variant,
            };
            b.cell(sx, sy, TILE_PX, TILE_PX, floor, shade(0.92));
            if let Some(kind) = Level::item_kind(t) {
                b.cell(sx, sy, TILE_PX, TILE_PX, CELL_ITEM + kind as u32, WHITE_F);
            }
            if Level::is_solid_tile(t) {
                b.cell(
                    sx,
                    sy,
                    TILE_PX,
                    TILE_PX,
                    wall_cell(t, game.theme, variant),
                    WHITE_F,
                );
            }
        }
    }

    // ---- grid and map outline ----
    let grid = [0.62, 0.68, 0.78, 0.18];
    for tx in tx0..=tx1 {
        let sx = tx as f32 * TILE_PX - cam_x;
        if sx <= view_w {
            b.cell(sx, EDITOR_TOP, 1.0, view_h, CELL_WHITE, grid);
        }
    }
    for ty in ty0..=ty1 {
        let sy = ty as f32 * TILE_PX - cam_y + EDITOR_TOP;
        if sy >= EDITOR_TOP && sy <= VIRTUAL_H - EDITOR_BOTTOM {
            b.cell(0.0, sy, view_w, 1.0, CELL_WHITE, grid);
        }
    }
    let map_x = bx0 as f32 * TILE_PX - cam_x;
    let map_y = by0 as f32 * TILE_PX - cam_y + EDITOR_TOP;
    let map_w = (bx1 - bx0 + 1) as f32 * TILE_PX;
    let map_h = (by1 - by0 + 1) as f32 * TILE_PX;
    let edge = [0.35, 0.95, 1.0, 0.85];
    b.cell(map_x, map_y, map_w, 1.0, CELL_WHITE, edge);
    b.cell(map_x, map_y + map_h - 1.0, map_w, 1.0, CELL_WHITE, edge);
    b.cell(map_x, map_y, 1.0, map_h, CELL_WHITE, edge);
    b.cell(map_x + map_w - 1.0, map_y, 1.0, map_h, CELL_WHITE, edge);

    // ---- goals and player start ----
    for g in &game.level.goals {
        let sx = g.x as f32 * TILE_PX - cam_x - 8.0;
        let sy = g.y as f32 * TILE_PX - cam_y + EDITOR_TOP - 8.0;
        if sx < -32.0 || sx > view_w || sy < EDITOR_TOP - 32.0 || sy > VIRTUAL_H {
            continue;
        }
        let cell = if g.secret { CELL_SECRET } else { CELL_TELEPORT };
        b.cell(sx, sy, 32.0, 32.0, cell, WHITE_F);
    }
    let (px, py) = game.level.player_start;
    b.cell(
        px as f32 * TILE_PX - cam_x - 8.0,
        py as f32 * TILE_PX - cam_y + EDITOR_TOP - 8.0,
        32.0,
        32.0,
        CELL_PLAYER,
        CYAN_F,
    );

    // ---- monster spawn markers ----
    for m in &game.level.monsters {
        let (mx, my) = m.center();
        let cx = mx * TILE_PX - cam_x;
        let cy = my * TILE_PX - cam_y + EDITOR_TOP;
        if cx < -24.0 || cx > view_w + 24.0 || cy < EDITOR_TOP - 24.0 || cy > VIRTUAL_H {
            continue;
        }
        let severity = m
            .custom
            .and_then(|index| game.custom_monsters.get(index as usize))
            .map(|custom| custom.severity)
            .unwrap_or(MIN_SEVERITY);
        let footprint_scale = monster_footprint(m.kind, severity) as f32
            / crate::level::MonsterSpawn::size(m.kind) as f32;
        let size = 28.0 * footprint_scale;
        if let Some(custom) = m
            .custom
            .and_then(|index| game.custom_monsters.get(index as usize))
        {
            let frame = custom.frame_index_at_time(game.time);
            draw_custom_sprite(
                b,
                custom,
                frame,
                cx - size * 0.5,
                cy - size * 0.5,
                size,
                WHITE_F,
                false,
            );
        } else {
            b.monster_cell_scaled(
                cx - size * 0.5,
                cy - size * 0.5,
                monster_frame_index(m.kind, 0),
                size,
                WHITE_F,
            );
        }
    }

    // ---- hovered tile ----
    if let Some((tx, ty)) = game.editor.hover {
        let sx = tx as f32 * TILE_PX - cam_x;
        let sy = ty as f32 * TILE_PX - cam_y + EDITOR_TOP;
        let glow = [1.0, 1.0, 0.25, 0.22];
        b.cell(sx, sy, TILE_PX, TILE_PX, CELL_WHITE, glow);
        let border = [1.0, 1.0, 0.25, 0.95];
        b.cell(sx, sy, TILE_PX, 1.0, CELL_WHITE, border);
        b.cell(sx, sy + TILE_PX - 1.0, TILE_PX, 1.0, CELL_WHITE, border);
        b.cell(sx, sy, 1.0, TILE_PX, CELL_WHITE, border);
        b.cell(sx + TILE_PX - 1.0, sy, 1.0, TILE_PX, CELL_WHITE, border);
    }

    draw_editor_header(game, b);
    draw_editor_panel(game, b);

    // ---- bottom status strip ----
    let sy = VIRTUAL_H - EDITOR_BOTTOM;
    b.cell(
        0.0,
        sy,
        VIRTUAL_W,
        EDITOR_BOTTOM,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 1.0],
    );
    panel_border(b, 0.0, sy, VIRTUAL_W, EDITOR_BOTTOM);
    let status = if game.message_t > 0.0 && !game.message.is_empty() {
        game.message.clone()
    } else {
        "UP / DOWN SELECT   LEFT / RIGHT CHANGE   ENTER ACTIVATE".to_string()
    };
    b.text(6.0, sy + 3.0, 0.85, &status, LGRAY_F);
    b.text(
        6.0,
        sy + 15.0,
        0.85,
        "LMB PAINT   RMB ERASE   WASD PAN   ESC MENU",
        [0.58, 0.63, 0.7, 1.0],
    );
    if let Some((tx, ty)) = game.editor.hover {
        let s = format!("X {:03} Y {:03}", tx - bx0, ty - by0);
        b.text(VIRTUAL_W - 96.0, sy + 15.0, 0.85, &s, CYAN_F);
    }
}

fn editor_source_label(source: EditorSource) -> &'static str {
    match source {
        EditorSource::New => "NEW",
        EditorSource::Original => "ORIGINAL",
        EditorSource::Watabou => "WATABOU",
        EditorSource::Custom => "CUSTOM",
    }
}

fn draw_editor_header(game: &Game, b: &mut Batch) {
    b.cell(
        0.0,
        0.0,
        EDITOR_PANEL_X,
        EDITOR_TOP,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 1.0],
    );
    panel_border(b, 0.0, 0.0, EDITOR_PANEL_X, EDITOR_TOP);
    let (width, height) = game.editor_dimensions();
    let header = format!(
        "{} {}x{}",
        editor_source_label(game.editor.source),
        width,
        height
    );
    b.text(6.0, 6.0, 1.4, "LEVEL EDITOR", YELLOW_F);
    b.text(160.0, 7.0, 0.9, &header, LGRAY_F);
}

/// Compact settings panel. Each row puts its label above its value, and the
/// brush grid is clickable instead of being cycled with arrow keys.
fn draw_editor_panel(game: &Game, b: &mut Batch) {
    let x = EDITOR_PANEL_X;
    let w = EDITOR_PANEL_W;
    let h = VIRTUAL_H - EDITOR_BOTTOM;
    b.cell(x, 0.0, w, h, CELL_BLACK, [0.0, 0.0, 0.0, 1.0]);
    panel_border(b, x, 0.0, w, h);

    b.text_center(x + w * 0.5, 3.0, 1.1, "SETTINGS", YELLOW_F);
    b.cell(
        x + 8.0,
        14.0,
        w - 16.0,
        1.0,
        CELL_WHITE,
        [0.42, 0.38, 0.30, 1.0],
    );
    let name = if game.editor.dirty {
        format!("{}*", game.editor.current_name)
    } else {
        game.editor.current_name.clone()
    };
    b.text_center(x + w * 0.5, 18.0, 0.8, &name, LGRAY_F);

    let count = game.editor.source_count();
    let level_value = if count == 0 {
        "--".to_string()
    } else {
        format!("{:03}/{:03}", game.editor.source_index + 1, count)
    };
    let is_new = game.editor.source == EditorSource::New;
    let width_value = if is_new {
        format!("< {:3} >", game.editor.new_width)
    } else {
        format!("{:3} FIXED", game.editor_dimensions().0)
    };
    let height_value = if is_new {
        format!("< {:3} >", game.editor.new_height)
    } else {
        format!("{:3} FIXED", game.editor_dimensions().1)
    };

    editor_panel_row(
        b,
        x,
        EDITOR_ROW_Y,
        w,
        "SOURCE",
        &format!("< {} >", editor_source_label(game.editor.source)),
        game.editor.focused_row() == EditorRow::Source,
    );
    editor_panel_row(
        b,
        x,
        EDITOR_ROW_Y + EDITOR_ROW_STEP,
        w,
        "LEVEL",
        &format!("< {level_value} >"),
        game.editor.focused_row() == EditorRow::Level,
    );
    editor_panel_row(
        b,
        x,
        EDITOR_ROW_Y + EDITOR_ROW_STEP * 2.0,
        w,
        "WIDTH",
        &width_value,
        game.editor.focused_row() == EditorRow::Width,
    );
    editor_panel_row(
        b,
        x,
        EDITOR_ROW_Y + EDITOR_ROW_STEP * 3.0,
        w,
        "HEIGHT",
        &height_value,
        game.editor.focused_row() == EditorRow::Height,
    );

    // Clickable brush palette: built-ins first, then saved custom monsters.
    let brush_count = game.brush_count();
    b.text_center(x + w * 0.5, 120.0, 0.9, "BRUSH PALETTE", YELLOW_F);
    for index in 0..brush_count {
        let Some(brush) = editor_brush_at(&game.custom_monsters, index) else {
            break;
        };
        let (ix, iy) = editor_palette_cell(index);
        if index == game.editor.brush_index {
            b.cell(
                ix - 2.0,
                iy - 2.0,
                EDITOR_PALETTE_CELL + 4.0,
                EDITOR_PALETTE_CELL + 4.0,
                CELL_WHITE,
                [1.0, 0.9, 0.2, 0.85],
            );
        } else {
            b.cell(
                ix - 1.0,
                iy - 1.0,
                EDITOR_PALETTE_CELL + 2.0,
                EDITOR_PALETTE_CELL + 2.0,
                CELL_WHITE,
                [0.25, 0.28, 0.32, 0.9],
            );
        }
        b.cell(
            ix,
            iy,
            EDITOR_PALETTE_CELL,
            EDITOR_PALETTE_CELL,
            CELL_BLACK,
            [0.95, 0.95, 0.95, 1.0],
        );
        draw_editor_brush_icon(b, brush, &game.custom_monsters, ix, iy, EDITOR_PALETTE_CELL);
    }
    let selected = format!(
        "{:02}/{:02} {}",
        game.editor.brush_index + 1,
        brush_count,
        game.brush_label()
    );
    b.text_center(x + w * 0.5, 228.0, 0.9, &selected, CYAN_F);

    editor_panel_row(
        b,
        x,
        EDITOR_BUTTON_Y,
        w,
        "SAVE",
        "SAVE CUSTOM COPY",
        game.editor.focused_row() == EditorRow::Save,
    );
    editor_panel_row(
        b,
        x,
        EDITOR_BUTTON_Y + EDITOR_ROW_STEP,
        w,
        "PLAY",
        "TEST PLAY",
        game.editor.focused_row() == EditorRow::Play,
    );
    editor_panel_row(
        b,
        x,
        EDITOR_BUTTON_Y + EDITOR_ROW_STEP * 2.0,
        w,
        "BACK",
        "MAIN MENU",
        game.editor.focused_row() == EditorRow::Back,
    );

    b.text(x + 8.0, h - 42.0, 0.8, "CLICK: SETTINGS / BRUSH", LGRAY_F);
    b.text(x + 8.0, h - 30.0, 0.8, "UP/DOWN  SELECT ROW", LGRAY_F);
    b.text(
        x + 8.0,
        h - 18.0,
        0.8,
        "LEFT/RIGHT CHANGE   ENTER OK",
        [0.58, 0.63, 0.7, 1.0],
    );
}

fn editor_panel_row(
    b: &mut Batch,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value: &str,
    focused: bool,
) {
    if focused {
        b.cell(
            x + 4.0,
            y - 4.0,
            w - 8.0,
            24.0,
            CELL_WHITE,
            [0.14, 0.17, 0.24, 0.95],
        );
        b.text(x + 8.0, y, 0.9, ">", YELLOW_F);
    }
    let text_x = x + if focused { 18.0 } else { 8.0 };
    b.text(
        text_x,
        y,
        0.9,
        label,
        if focused { WHITE_F } else { LGRAY_F },
    );
    b.text(
        x + 18.0,
        y + 9.0,
        0.9,
        value,
        if focused { CYAN_F } else { WHITE_F },
    );
}

fn draw_editor_brush_icon(
    b: &mut Batch,
    brush: EditorBrush,
    custom: &[CustomMonster],
    x: f32,
    y: f32,
    size: f32,
) {
    if let Some(kind) = brush.monster_kind() {
        if let EditorBrush::Custom { index, .. } = brush {
            if let Some(monster) = custom.get(index as usize) {
                draw_custom_sprite(b, monster, 0, x, y, size, WHITE_F, false);
                return;
            }
        }
        b.monster_cell_scaled(x, y, monster_frame_index(kind, 0), size, WHITE_F);
        return;
    }
    let cell = match brush {
        EditorBrush::Floor => CELL_FLOOR,
        EditorBrush::Wall => CELL_WALL,
        EditorBrush::Crack => CELL_CRACK,
        EditorBrush::DoorV => CELL_DOOR_V,
        EditorBrush::DoorH => CELL_DOOR_H,
        EditorBrush::Teleporter => CELL_TELEPORT,
        EditorBrush::SecretGate => CELL_SECRET,
        EditorBrush::Potion => CELL_ITEM,
        EditorBrush::Scroll => CELL_ITEM + 1,
        EditorBrush::Key => CELL_ITEM + 2,
        EditorBrush::Chest => CELL_ITEM + 3,
        EditorBrush::Player => CELL_PLAYER,
        _ => CELL_FLOOR,
    };
    b.cell(x, y, size, size, cell, WHITE_F);
}

fn ega_tint(rgba: [u8; 4], tint: [f32; 4]) -> [f32; 4] {
    [
        rgba[0] as f32 / 255.0 * tint[0],
        rgba[1] as f32 / 255.0 * tint[1],
        rgba[2] as f32 / 255.0 * tint[2],
        rgba[3] as f32 / 255.0 * tint[3],
    ]
}

/// Draw one frame of a player-designed sprite scaled into a square of `size`.
/// Transparent cells are skipped, and horizontal runs share a quad so the
/// larger 64x64 grids stay cheap even with many monsters on screen. Custom art
/// is drawn facing right; `flip_x` mirrors it so west-moving monsters face
/// left.
fn draw_custom_sprite(
    b: &mut Batch,
    monster: &CustomMonster,
    frame: usize,
    x: f32,
    y: f32,
    size: f32,
    tint: [f32; 4],
    flip_x: bool,
) {
    let px = size / MONSTER_GRID as f32;
    let pixels = monster.frame_data(frame);
    for gy in 0..MONSTER_GRID {
        let mut run_start = 0usize;
        let mut run_color = MONSTER_TRANSPARENT;
        for gx in 0..=MONSTER_GRID {
            let color = if gx < MONSTER_GRID {
                let source_x = if flip_x { MONSTER_GRID - 1 - gx } else { gx };
                pixels[gy * MONSTER_GRID + source_x]
            } else {
                MONSTER_TRANSPARENT
            };
            if color == run_color {
                continue;
            }
            let valid = MONSTER_PALETTE
                .get(run_color as usize)
                .map(|(_, rgba)| *rgba);
            if let Some(rgba) = valid {
                b.cell(
                    x + run_start as f32 * px,
                    y + gy as f32 * px,
                    (gx - run_start) as f32 * px,
                    px,
                    CELL_WHITE,
                    ega_tint(rgba, tint),
                );
            }
            run_start = gx;
            run_color = color;
        }
    }
}

/// The designer title is centred over the canvas, not the whole window, so it
/// never runs underneath the settings panel on the right.
const DESIGNER_TITLE_SIZE: f32 = 2.0;

fn designer_title_center_x() -> f32 {
    DESIGNER_CANVAS_X + MONSTER_GRID as f32 * DESIGNER_PIXEL * 0.5
}

/// The palette heading belongs over the swatch grid, not over the whole panel;
/// centring it on the panel would draw it on top of the preview heading.
const DESIGNER_PREVIEW_LABEL_X: f32 = 480.0;
const DESIGNER_PREVIEW_X: f32 = 532.0;
const DESIGNER_PREVIEW_Y: f32 = 104.0;
const DESIGNER_PREVIEW_SIZE: f32 = 72.0;
const DESIGNER_TEMPLATE_LABEL_Y: f32 = 210.0;

fn designer_palette_center_x() -> f32 {
    let grid_width = DESIGNER_PALETTE_COLS as f32 * DESIGNER_PALETTE_CELL
        + (DESIGNER_PALETTE_COLS - 1) as f32 * DESIGNER_PALETTE_GAP;
    DESIGNER_PALETTE_X + grid_width * 0.5
}

fn draw_option_checkbox(b: &mut Batch, x: f32, y: f32, checked: bool) {
    b.cell(
        x,
        y,
        14.0,
        14.0,
        CELL_WHITE,
        if checked {
            YELLOW_F
        } else {
            [0.28, 0.31, 0.36, 1.0]
        },
    );
    b.cell(
        x + 2.0,
        y + 2.0,
        10.0,
        10.0,
        CELL_BLACK,
        [0.07, 0.08, 0.11, 1.0],
    );
    if checked {
        b.text(x + 3.0, y + 1.0, 0.85, "X", YELLOW_F);
    }
}

/// Flat terminal-style control. The hit rectangles in `game.rs` are the only
/// geometry; this draws just text and a thin rule, with no raised face or frame.
fn flat_control(
    b: &mut Batch,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: &str,
    hovered: bool,
    active: bool,
    enabled: bool,
    danger: bool,
    centered: bool,
) {
    let color = if !enabled {
        [0.42, 0.44, 0.48, 1.0]
    } else if hovered {
        YELLOW_F
    } else if danger {
        RED_F
    } else {
        WHITE_F
    };
    let ty = y + ((h - 8.0) * 0.5).max(0.0);
    if centered {
        b.text_center(x + w * 0.5, ty, 0.85, text, color);
    } else {
        b.text(x + 2.0, ty, 0.85, text, color);
    }
    if enabled && (hovered || active) {
        let rule_w = if active && !centered { w.min(14.0) } else { w };
        b.cell(x, y + h - 2.0, rule_w, 1.0, CELL_WHITE, color);
    }
}

fn draw_designer(game: &Game, b: &mut Batch) {
    let canvas_size = MONSTER_GRID as f32 * DESIGNER_PIXEL;
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 1.0],
    );
    b.text_center_shadow(
        designer_title_center_x(),
        8.0,
        DESIGNER_TITLE_SIZE,
        "MONSTER DESIGNER",
        [1.0, 0.9, 0.4, 1.0],
    );

    b.text(
        DESIGNER_CANVAS_X,
        30.0,
        1.0,
        &format!("{} x {} PIXEL CANVAS", MONSTER_GRID, MONSTER_GRID),
        YELLOW_F,
    );
    for gy in 0..MONSTER_GRID {
        for gx in 0..MONSTER_GRID {
            let checker = if (gx + gy) % 2 == 0 { 0.10 } else { 0.14 };
            b.cell(
                DESIGNER_CANVAS_X + gx as f32 * DESIGNER_PIXEL,
                DESIGNER_CANVAS_Y + gy as f32 * DESIGNER_PIXEL,
                DESIGNER_PIXEL,
                DESIGNER_PIXEL,
                CELL_WHITE,
                [checker, checker, checker + 0.02, 1.0],
            );
        }
    }
    draw_custom_sprite(
        b,
        &game.designer.monster,
        game.designer.frame_index,
        DESIGNER_CANVAS_X,
        DESIGNER_CANVAS_Y,
        canvas_size,
        WHITE_F,
        false,
    );
    for step in (0..=MONSTER_GRID).step_by(8) {
        let p = step as f32 * DESIGNER_PIXEL;
        let grid = [0.45, 0.5, 0.58, 0.35];
        b.cell(
            DESIGNER_CANVAS_X + p,
            DESIGNER_CANVAS_Y,
            1.0,
            canvas_size,
            CELL_WHITE,
            grid,
        );
        b.cell(
            DESIGNER_CANVAS_X,
            DESIGNER_CANVAS_Y + p,
            canvas_size,
            1.0,
            CELL_WHITE,
            grid,
        );
    }
    panel_border(
        b,
        DESIGNER_CANVAS_X,
        DESIGNER_CANVAS_Y,
        canvas_size,
        canvas_size,
    );
    if let Some((px, py)) = game.designer.hover {
        let edge = [1.0, 1.0, 0.3, 0.95];
        let hx = DESIGNER_CANVAS_X + px as f32 * DESIGNER_PIXEL;
        let hy = DESIGNER_CANVAS_Y + py as f32 * DESIGNER_PIXEL;
        b.cell(hx, hy, DESIGNER_PIXEL, 1.0, CELL_WHITE, edge);
        b.cell(
            hx,
            hy + DESIGNER_PIXEL - 1.0,
            DESIGNER_PIXEL,
            1.0,
            CELL_WHITE,
            edge,
        );
        b.cell(hx, hy, 1.0, DESIGNER_PIXEL, CELL_WHITE, edge);
        b.cell(
            hx + DESIGNER_PIXEL - 1.0,
            hy,
            1.0,
            DESIGNER_PIXEL,
            CELL_WHITE,
            edge,
        );
    }

    // Animation frames: click a thumbnail to edit it, +/x to add/remove.
    b.text(
        DESIGNER_FRAME_X,
        DESIGNER_FRAME_Y - 10.0,
        0.75,
        "FRAMES",
        YELLOW_F,
    );
    let frame_count = game.designer.monster.frame_count();
    let stride = DESIGNER_FRAME_CELL + DESIGNER_FRAME_GAP;
    for index in 0..frame_count.min(DESIGNER_MAX_FRAMES) {
        let fx = DESIGNER_FRAME_X + index as f32 * stride;
        let selected = index == game.designer.frame_index;
        b.cell(
            fx - 2.0,
            DESIGNER_FRAME_Y - 2.0,
            DESIGNER_FRAME_CELL + 4.0,
            DESIGNER_FRAME_CELL + 4.0,
            CELL_WHITE,
            if selected {
                [1.0, 0.9, 0.2, 0.95]
            } else {
                [0.22, 0.25, 0.3, 0.9]
            },
        );
        b.cell(
            fx,
            DESIGNER_FRAME_Y,
            DESIGNER_FRAME_CELL,
            DESIGNER_FRAME_CELL,
            CELL_BLACK,
            [0.1, 0.11, 0.14, 1.0],
        );
        draw_custom_sprite(
            b,
            &game.designer.monster,
            index,
            fx,
            DESIGNER_FRAME_Y,
            DESIGNER_FRAME_CELL,
            WHITE_F,
            false,
        );
    }
    flat_control(
        b,
        DESIGNER_FRAME_ADD_X,
        DESIGNER_FRAME_Y,
        DESIGNER_FRAME_BUTTON_W,
        DESIGNER_FRAME_CELL,
        "+",
        game.designer.button_hover == Some(DesignerAction::FrameAdd),
        false,
        true,
        false,
        true,
    );
    flat_control(
        b,
        DESIGNER_FRAME_DEL_X,
        DESIGNER_FRAME_Y,
        DESIGNER_FRAME_BUTTON_W,
        DESIGNER_FRAME_CELL,
        "x",
        game.designer.button_hover == Some(DesignerAction::FrameDel),
        false,
        true,
        true,
        true,
    );

    let oy = DESIGNER_OPTION_Y;
    draw_option_checkbox(b, DESIGNER_OPTION_X, oy, game.designer.monster.original);
    b.text(
        DESIGNER_OPTION_X + 18.0,
        oy + 2.0,
        0.8,
        "ORIGINAL",
        YELLOW_F,
    );
    let watabou_x = DESIGNER_OPTION_X + DESIGNER_CHECKBOX_STEP;
    draw_option_checkbox(b, watabou_x, oy, game.designer.monster.watabou);
    b.text(watabou_x + 18.0, oy + 2.0, 0.8, "WATABOU", YELLOW_F);
    b.text(DESIGNER_SEVERITY_X, oy + 2.0, 0.8, "SEVERITY", YELLOW_F);
    flat_control(
        b,
        DESIGNER_SEVERITY_LESS_X,
        oy,
        DESIGNER_SMALL_BUTTON,
        DESIGNER_SMALL_BUTTON,
        "<",
        game.designer.option_hover == Some(DesignerOption::SeverityLess),
        false,
        true,
        false,
        true,
    );
    b.text(
        DESIGNER_SEVERITY_LESS_X + DESIGNER_SMALL_BUTTON + 4.0,
        oy + 3.0,
        0.9,
        &game.designer.monster.severity.to_string(),
        WHITE_F,
    );
    flat_control(
        b,
        DESIGNER_SEVERITY_MORE_X,
        oy,
        DESIGNER_SMALL_BUTTON,
        DESIGNER_SMALL_BUTTON,
        ">",
        game.designer.option_hover == Some(DesignerOption::SeverityMore),
        false,
        true,
        false,
        true,
    );

    let x = DESIGNER_PANEL_X;
    let w = DESIGNER_PANEL_W;
    solid_panel(b, x, 8.0, w, 384.0);
    b.text_center(x + w * 0.5, 12.0, 0.9, "MONSTER SETTINGS", YELLOW_F);

    let name = if game.designer.name_focus {
        format!("{}_", game.designer.monster.name)
    } else {
        game.designer.monster.name.clone()
    };
    let (nx, ny, nw, nh) = designer_action_rect(DesignerAction::Name);
    flat_control(
        b,
        nx,
        ny,
        nw,
        nh,
        &name,
        game.designer.button_hover == Some(DesignerAction::Name),
        game.designer.name_focus,
        true,
        false,
        false,
    );
    let (bx, by, bw, bh) = designer_action_rect(DesignerAction::Base);
    flat_control(
        b,
        bx,
        by,
        bw,
        bh,
        &format!(
            "< {} >",
            monster_behavior_name(game.designer.monster.base_kind)
        ),
        game.designer.button_hover == Some(DesignerAction::Base),
        false,
        true,
        false,
        false,
    );
    let (dx, dy, dw, dh) = designer_action_rect(DesignerAction::Delete);
    let delete_enabled = game.designer.selected_path.is_some()
        && game.designer.template_index >= BUILTIN_MONSTER_COUNT;
    flat_control(
        b,
        dx,
        dy,
        dw,
        dh,
        "DELETE",
        game.designer.button_hover == Some(DesignerAction::Delete),
        delete_enabled,
        delete_enabled,
        true,
        false,
    );
    let (sx, sy, sw, sh) = designer_action_rect(DesignerAction::Sound);
    let m = &game.designer.monster;
    let sound_label = if m.detect_custom_sound.is_some()
        || m.detect_sound.is_some()
        || m.chase_custom_sound.is_some()
        || m.chase_sound.is_some()
        || m.hit_custom_sound.is_some()
        || m.hit_sound.is_some()
    {
        "< SOUND STATES >".to_string()
    } else {
        match m.custom_sound.as_deref() {
            Some(id) => format!("< SOUND {id} >"),
            None => format!("< SOUND {} >", Sfx::from_index(m.sound).name()),
        }
    };
    flat_control(
        b,
        sx,
        sy,
        sw,
        sh,
        &sound_label,
        game.designer.button_hover == Some(DesignerAction::Sound),
        false,
        true,
        false,
        false,
    );

    b.text(DESIGNER_SPEED_X, DESIGNER_SPEED_Y, 0.8, "SPEED", YELLOW_F);
    flat_control(
        b,
        DESIGNER_SPEED_LESS_X,
        DESIGNER_SPEED_LESS_Y,
        DESIGNER_SMALL_BUTTON,
        DESIGNER_SMALL_BUTTON,
        "<",
        game.designer.option_hover == Some(DesignerOption::SpeedLess),
        false,
        true,
        false,
        true,
    );
    b.text(
        DESIGNER_SPEED_LESS_X + DESIGNER_SMALL_BUTTON + 4.0,
        DESIGNER_SPEED_LESS_Y + 3.0,
        0.9,
        &game.designer.monster.frame_speed.to_string(),
        WHITE_F,
    );
    flat_control(
        b,
        DESIGNER_SPEED_MORE_X,
        DESIGNER_SPEED_LESS_Y,
        DESIGNER_SMALL_BUTTON,
        DESIGNER_SMALL_BUTTON,
        ">",
        game.designer.option_hover == Some(DesignerOption::SpeedMore),
        false,
        true,
        false,
        true,
    );

    b.text_center(
        designer_palette_center_x(),
        96.0,
        0.9,
        "COLOR PALETTE",
        YELLOW_F,
    );
    let stride = DESIGNER_PALETTE_CELL + DESIGNER_PALETTE_GAP;
    for index in 0..=16usize {
        let swatch = index as i8 - 1;
        let col = index % DESIGNER_PALETTE_COLS;
        let row = index / DESIGNER_PALETTE_COLS;
        let sx = DESIGNER_PALETTE_X + col as f32 * stride;
        let sy = DESIGNER_PALETTE_Y + row as f32 * stride;
        let selected = swatch == game.designer.color;
        b.cell(
            sx - 2.0,
            sy - 2.0,
            DESIGNER_PALETTE_CELL + 4.0,
            DESIGNER_PALETTE_CELL + 4.0,
            CELL_WHITE,
            if selected {
                [1.0, 0.9, 0.2, 0.95]
            } else {
                [0.25, 0.28, 0.32, 0.9]
            },
        );
        if swatch == MONSTER_TRANSPARENT {
            b.cell(
                sx,
                sy,
                DESIGNER_PALETTE_CELL,
                DESIGNER_PALETTE_CELL,
                CELL_BLACK,
                [1.0, 1.0, 1.0, 1.0],
            );
            b.text(sx + 3.0, sy + 3.0, 0.8, "X", RED_F);
        } else {
            let rgba = MONSTER_PALETTE[swatch as usize].1;
            b.cell(
                sx,
                sy,
                DESIGNER_PALETTE_CELL,
                DESIGNER_PALETTE_CELL,
                CELL_WHITE,
                rgba.map(|v| v as f32 / 255.0),
            );
        }
    }

    b.text_center(
        DESIGNER_PREVIEW_X + DESIGNER_PREVIEW_SIZE * 0.5,
        DESIGNER_PREVIEW_Y - 10.0,
        0.9,
        "PREVIEW",
        YELLOW_F,
    );
    let preview_frame = game
        .designer
        .monster
        .frame_index_at_time(game.designer.preview_time);
    draw_custom_sprite(
        b,
        &game.designer.monster,
        preview_frame,
        DESIGNER_PREVIEW_X,
        DESIGNER_PREVIEW_Y,
        DESIGNER_PREVIEW_SIZE,
        WHITE_F,
        false,
    );
    panel_border(
        b,
        DESIGNER_PREVIEW_X,
        DESIGNER_PREVIEW_Y,
        DESIGNER_PREVIEW_SIZE,
        DESIGNER_PREVIEW_SIZE,
    );
    b.text(
        DESIGNER_SPEED_X,
        156.0,
        0.75,
        &format!(
            "{}/{}",
            preview_frame + 1,
            game.designer.monster.frame_count()
        ),
        LGRAY_F,
    );
    b.text(
        DESIGNER_PREVIEW_LABEL_X,
        188.0,
        0.85,
        &format!(
            "BEHAVIOR: {}",
            monster_behavior_name(game.designer.monster.base_kind)
        ),
        CYAN_F,
    );
    b.text(
        DESIGNER_PREVIEW_LABEL_X,
        202.0,
        0.8,
        &format!("SAVED: {}", game.custom_monsters.len()),
        LGRAY_F,
    );

    b.text(
        DESIGNER_TEMPLATE_X,
        DESIGNER_TEMPLATE_LABEL_Y,
        0.75,
        "TEMPLATES: GAME + SAVED",
        YELLOW_F,
    );
    let slots = DESIGNER_TEMPLATE_COLS * DESIGNER_TEMPLATE_ROWS;
    for index in 0..slots {
        let source = if index < BUILTIN_MONSTER_COUNT {
            builtin_monsters().get(index)
        } else {
            game.custom_monsters.get(index - BUILTIN_MONSTER_COUNT)
        };
        let Some(monster) = source else {
            continue;
        };
        let (tx, ty) = designer_template_cell(index);
        let selected = index == game.designer.template_index;
        b.cell(
            tx - 2.0,
            ty - 2.0,
            DESIGNER_TEMPLATE_CELL + 4.0,
            DESIGNER_TEMPLATE_CELL + 4.0,
            CELL_WHITE,
            if selected {
                [1.0, 0.9, 0.2, 0.95]
            } else {
                [0.22, 0.25, 0.3, 0.9]
            },
        );
        b.cell(
            tx,
            ty,
            DESIGNER_TEMPLATE_CELL,
            DESIGNER_TEMPLATE_CELL,
            CELL_BLACK,
            [0.08, 0.09, 0.12, 1.0],
        );
        draw_custom_sprite(
            b,
            monster,
            0,
            tx,
            ty,
            DESIGNER_TEMPLATE_CELL,
            WHITE_F,
            false,
        );
    }

    let message = if game.designer.message.is_empty() {
        "CLICK A TEMPLATE OR PIXEL".to_string()
    } else {
        game.designer.message.clone()
    };
    b.text(x + 8.0, 262.0, 0.85, &message, CYAN_F);

    const COMMANDS: [(DesignerAction, &str, bool); 5] = [
        (DesignerAction::Save, "SAVE", false),
        (DesignerAction::Clear, "CLEAR", true),
        (DesignerAction::Load, "LOAD", false),
        (DesignerAction::Image, "IMAGE", false),
        (DesignerAction::Back, "BACK", false),
    ];
    for (action, text, danger) in COMMANDS {
        let (bx, by, bw, bh) = designer_action_rect(action);
        flat_control(
            b,
            bx,
            by,
            bw,
            bh,
            text,
            game.designer.button_hover == Some(action),
            false,
            true,
            danger,
            true,
        );
    }
    b.text(
        x + 8.0,
        384.0,
        0.7,
        "LMB DRAW  RMB ERASE  ENTER SAVE  DRAG IMAGE",
        [0.58, 0.63, 0.7, 1.0],
    );
    b.text_center(
        designer_title_center_x(),
        374.0,
        0.8,
        "CLICK X TO ERASE",
        [0.72, 0.76, 0.82, 1.0],
    );
}

fn fit_text(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    s.push('~');
    s
}

fn wave_color(divisor: u16) -> [f32; 4] {
    if divisor == 0 {
        return [0.28, 0.31, 0.36, 1.0];
    }
    let hz = PIT_CLOCK / divisor as f32;
    if hz < 180.0 {
        RED_F
    } else if hz < 700.0 {
        YELLOW_F
    } else {
        CYAN_F
    }
}

fn draw_sound_wave(b: &mut Batch, sound: &crate::custom_sound::CustomSoundFile) {
    let mid = SOUND_WAVE_Y + SOUND_WAVE_H * 0.5;
    b.cell(
        SOUND_WAVE_X,
        mid,
        SOUND_WAVE_W,
        1.0,
        CELL_WHITE,
        [0.30, 0.36, 0.44, 1.0],
    );
    for x in (0..=SOUND_WAVE_W as u32).step_by(32) {
        b.cell(
            SOUND_WAVE_X + x as f32,
            SOUND_WAVE_Y,
            1.0,
            SOUND_WAVE_H,
            CELL_WHITE,
            [0.16, 0.20, 0.26, 1.0],
        );
    }
    let steps = sound
        .data
        .iter()
        .take_while(|&&value| value != u16::MAX)
        .count();
    if steps == 0 {
        b.text(SOUND_WAVE_X + 8.0, mid - 12.0, 1.0, "EMPTY SCORE", RED_F);
        return;
    }
    for column in 0..SOUND_WAVE_W as usize {
        let index = column * steps / SOUND_WAVE_W as usize;
        let divisor = sound.data.get(index).copied().unwrap_or(0);
        let height = if divisor == 0 {
            2.0
        } else {
            let hz = PIT_CLOCK / divisor as f32;
            let norm =
                ((hz.ln() - 20.0f32.ln()) / (4_000.0f32.ln() - 20.0f32.ln())).clamp(0.0, 1.0);
            3.0 + norm * (SOUND_WAVE_H - 8.0)
        };
        b.cell(
            SOUND_WAVE_X + column as f32,
            mid - height * 0.5,
            1.0,
            height,
            CELL_WHITE,
            wave_color(divisor),
        );
    }
}

fn draw_sound_designer(game: &Game, b: &mut Batch) {
    b.cell(
        0.0,
        0.0,
        VIRTUAL_W,
        VIRTUAL_H,
        CELL_BLACK,
        [0.0, 0.0, 0.0, 1.0],
    );
    b.text_center_shadow(
        VIRTUAL_W * 0.5,
        8.0,
        2.0,
        "PC SPEAKER SOUND GENERATOR",
        [1.0, 0.9, 0.4, 1.0],
    );

    let draft = &game.sound_designer.draft;
    b.text(SOUND_WAVE_X, 30.0, 0.8, "DIVISOR WAVE", YELLOW_F);
    draw_sound_wave(b, draft);
    b.text(
        SOUND_WAVE_X,
        SOUND_WAVE_Y + SOUND_WAVE_H + 4.0,
        0.7,
        &format!(
            "{} STEPS  PRIORITY {}  TICK {}",
            draft
                .data
                .iter()
                .take_while(|&&value| value != u16::MAX)
                .count(),
            draft.priority,
            draft.samples
        ),
        LGRAY_F,
    );

    let hover = game.sound_designer.hover;
    b.text(SOUND_FIELD_X, SOUND_NAME_Y - 8.0, 0.75, "NAME", YELLOW_F);
    flat_control(
        b,
        SOUND_FIELD_X,
        SOUND_NAME_Y,
        sound_control_rect(SoundAction::Name).2,
        sound_control_rect(SoundAction::Name).3,
        if draft.title.is_empty() {
            "<NAME>"
        } else {
            &draft.title
        },
        hover == Some(SoundAction::Name),
        game.sound_designer.field == SoundField::Name,
        true,
        false,
        false,
    );

    let preset = crate::custom_sound::PRESETS[game
        .sound_designer
        .preset
        .min(crate::custom_sound::PRESETS.len().saturating_sub(1))];
    b.text(
        SOUND_FIELD_X,
        SOUND_PRESET_Y - 8.0,
        0.75,
        "EASY PRESET",
        YELLOW_F,
    );
    for (action, text) in [
        (SoundAction::PresetLess, "<"),
        (SoundAction::PresetMore, ">"),
    ] {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            text,
            hover == Some(action),
            false,
            true,
            false,
            true,
        );
    }
    b.text(
        SOUND_FIELD_X + 72.0,
        SOUND_PRESET_Y + 2.0,
        0.8,
        &fit_text(preset.name, 20),
        WHITE_F,
    );
    let (ax, ay, aw, ah) = sound_control_rect(SoundAction::ApplyPreset);
    flat_control(
        b,
        ax,
        ay,
        aw,
        ah,
        "APPLY",
        hover == Some(SoundAction::ApplyPreset),
        false,
        true,
        false,
        true,
    );
    b.text(
        SOUND_FIELD_X,
        SOUND_PRESET_Y + 12.0,
        0.65,
        &fit_text(preset.hint, 44),
        LGRAY_F,
    );

    b.text(SOUND_FIELD_X, SOUND_PITCH_Y - 8.0, 0.75, "PITCH", YELLOW_F);
    for (action, text) in [(SoundAction::PitchLess, "<"), (SoundAction::PitchMore, ">")] {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            text,
            hover == Some(action),
            false,
            true,
            false,
            true,
        );
    }
    b.text(
        SOUND_FIELD_X + 72.0,
        SOUND_PITCH_Y + 2.0,
        0.8,
        &format!("{:+}", game.sound_designer.pitch),
        WHITE_F,
    );
    b.text(
        SOUND_FIELD_X + 140.0,
        SOUND_PITCH_Y - 8.0,
        0.75,
        "LENGTH",
        YELLOW_F,
    );
    for (action, text) in [
        (SoundAction::LengthLess, "<"),
        (SoundAction::LengthMore, ">"),
    ] {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            text,
            hover == Some(action),
            false,
            true,
            false,
            true,
        );
    }
    b.text(
        SOUND_FIELD_X + 214.0,
        SOUND_PITCH_Y + 2.0,
        0.8,
        &game.sound_designer.length.to_string(),
        WHITE_F,
    );

    b.text(
        SOUND_FIELD_X,
        SOUND_SCORE_Y - 8.0,
        0.75,
        "ADVANCED SCORE  A4:4, -:2, C#5:8",
        YELLOW_F,
    );
    flat_control(
        b,
        SOUND_FIELD_X,
        SOUND_SCORE_Y,
        sound_control_rect(SoundAction::Score).2,
        sound_control_rect(SoundAction::Score).3,
        &fit_text(&draft.score, 48),
        hover == Some(SoundAction::Score),
        game.sound_designer.field == SoundField::Score,
        true,
        false,
        false,
    );

    b.text(
        SOUND_FIELD_X,
        SOUND_PRIORITY_Y - 8.0,
        0.75,
        "PRIORITY (HIGH INTERRUPTS LOW)",
        YELLOW_F,
    );
    for (action, text) in [
        (SoundAction::PriorityLess, "<"),
        (SoundAction::PriorityMore, ">"),
    ] {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            text,
            hover == Some(action),
            false,
            true,
            false,
            true,
        );
    }
    b.text(
        SOUND_FIELD_X + 132.0,
        SOUND_PRIORITY_Y + 2.0,
        0.9,
        &draft.priority.to_string(),
        if game.sound_designer.field == SoundField::Priority {
            YELLOW_F
        } else {
            WHITE_F
        },
    );

    b.text(
        SOUND_FIELD_X,
        SOUND_SAMPLES_Y - 8.0,
        0.75,
        "TICKS PER DIVISOR",
        YELLOW_F,
    );
    for (action, text) in [
        (SoundAction::SamplesLess, "<"),
        (SoundAction::SamplesMore, ">"),
    ] {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            text,
            hover == Some(action),
            false,
            true,
            false,
            true,
        );
    }
    b.text(
        SOUND_FIELD_X + 132.0,
        SOUND_SAMPLES_Y + 2.0,
        0.9,
        &draft.samples.to_string(),
        if game.sound_designer.field == SoundField::Samples {
            YELLOW_F
        } else {
            WHITE_F
        },
    );

    let count = game.sound_entry_count();
    let offset = sound_list_offset(game.sound_designer.selection, count);
    b.text(
        SOUND_LIST_X,
        30.0,
        0.8,
        &format!("SOUNDS  {}/{}", offset + 1, count),
        YELLOW_F,
    );
    for row in 0..crate::game::SOUND_LIST_ROWS {
        let index = offset + row;
        if index >= count {
            break;
        }
        let y = SOUND_LIST_Y + row as f32 * SOUND_LIST_ROW_H;
        let selected = index == game.sound_designer.selection;
        let hovered = game.sound_designer.hover_row == Some(index);
        let color = if selected {
            YELLOW_F
        } else if hovered {
            CYAN_F
        } else {
            LGRAY_F
        };
        let label = fit_text(&game.sound_entry_label(index), 29);
        b.text(
            SOUND_LIST_X,
            y,
            0.8,
            &format!("{} {}", if selected { ">" } else { " " }, label),
            color,
        );
        if selected || hovered {
            b.cell(
                SOUND_LIST_X,
                y + SOUND_LIST_ROW_H - 3.0,
                VIRTUAL_W - SOUND_MARGIN - SOUND_LIST_X,
                1.0,
                CELL_WHITE,
                color,
            );
        }
    }

    let message = if game.sound_designer.message.is_empty() {
        "TYPE A SCORE, PREVIEW, SAVE, THEN ASSIGN IT TO A MONSTER"
    } else {
        &game.sound_designer.message
    };
    b.text(SOUND_FIELD_X, 300.0, 0.85, &fit_text(message, 76), CYAN_F);

    let target_text = format!("TGT {}", game.sound_designer.target.name());
    let actions: [(SoundAction, String, bool, bool); 7] = [
        (SoundAction::Target, target_text, false, true),
        (SoundAction::Preview, "PREVIEW".to_string(), false, true),
        (SoundAction::Import, "IMPORT".to_string(), false, true),
        (SoundAction::Save, "SAVE".to_string(), false, true),
        (
            SoundAction::Assign,
            "ASSIGN".to_string(),
            false,
            game.sound_designer.return_to_designer,
        ),
        (
            SoundAction::Delete,
            "DELETE".to_string(),
            true,
            game.sound_designer.selection
                >= crate::audio::SOUND_COUNT + crate::custom_sound::PRESETS.len(),
        ),
        (SoundAction::Back, "BACK".to_string(), false, true),
    ];
    for (action, text, danger, enabled) in actions {
        let (x, y, w, h) = sound_control_rect(action);
        flat_control(
            b,
            x,
            y,
            w,
            h,
            &text,
            hover == Some(action),
            action == SoundAction::Target,
            enabled,
            danger,
            true,
        );
    }
    b.text(
        SOUND_MARGIN,
        VIRTUAL_H - 16.0,
        0.7,
        "TYPE NOTE NAMES OR RAW DIVISORS   LEFT/RIGHT ADJUST   ENTER SAVES   ESC BACK",
        [0.58, 0.63, 0.7, 1.0],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{
        DESIGNER_OPTION_H, DESIGNER_TEMPLATE_GAP, DESIGNER_TEMPLATE_Y, SOUND_ACTION_H,
    };

    #[test]
    fn editor_builds_a_canvas_and_toolbar() {
        let mut game = Game::new();
        game.open_editor();
        let mut batch = Batch::default();
        build(&game, &mut batch);
        assert!(!batch.atlas.is_empty(), "editor drew no tiles");
        assert!(!batch.font.is_empty(), "editor drew no labels");
    }

    #[test]
    fn designer_builds_a_canvas_palette_and_controls() {
        let mut game = Game::new();
        game.open_designer();
        game.designer.monster.set(0, 0, 14);
        game.designer
            .monster
            .set(MONSTER_GRID - 1, MONSTER_GRID - 1, 15);
        game.designer.monster.add_frame();
        game.designer.preview_time = 0.2;
        let mut batch = Batch::default();
        build(&game, &mut batch);
        assert!(!batch.atlas.is_empty(), "designer drew no pixels");
        assert!(!batch.font.is_empty(), "designer drew no labels");
    }

    #[test]
    fn designer_template_grid_and_actions_fit_the_panel() {
        let stride = DESIGNER_TEMPLATE_CELL + DESIGNER_TEMPLATE_GAP;
        let grid_right = DESIGNER_TEMPLATE_X
            + DESIGNER_TEMPLATE_COLS as f32 * DESIGNER_TEMPLATE_CELL
            + (DESIGNER_TEMPLATE_COLS - 1) as f32 * DESIGNER_TEMPLATE_GAP;
        let grid_bottom = DESIGNER_TEMPLATE_Y
            + DESIGNER_TEMPLATE_ROWS as f32 * DESIGNER_TEMPLATE_CELL
            + (DESIGNER_TEMPLATE_ROWS - 1) as f32 * DESIGNER_TEMPLATE_GAP;
        assert!(grid_right <= VIRTUAL_W - 16.0, "templates run off screen");
        assert!(grid_bottom <= 262.0, "templates overlap the status line");
        assert!(stride > DESIGNER_TEMPLATE_CELL);

        let (_, action_y, _, action_h) = designer_action_rect(DesignerAction::Save);
        assert_eq!(action_y, crate::game::DESIGNER_ACTION_ROW_Y);
        assert!(
            grid_bottom < action_y,
            "templates overlap the compact control row"
        );

        let (base_x, base_y, base_w, _) = designer_action_rect(DesignerAction::Base);
        let (delete_x, delete_y, _, _) = designer_action_rect(DesignerAction::Delete);
        assert_eq!(base_y, delete_y);
        assert!(base_x + base_w < delete_x, "behavior and DELETE overlap");

        const ACTIONS: [DesignerAction; 9] = [
            DesignerAction::Name,
            DesignerAction::Base,
            DesignerAction::Sound,
            DesignerAction::Delete,
            DesignerAction::Save,
            DesignerAction::Clear,
            DesignerAction::Load,
            DesignerAction::Image,
            DesignerAction::Back,
        ];
        for action in ACTIONS {
            let (x, y, w, h) = designer_action_rect(action);
            assert!(
                x >= DESIGNER_PANEL_X && x + w <= VIRTUAL_W,
                "{action:?} runs outside the panel"
            );
            assert!(
                y >= 20.0 && y + h <= 376.0,
                "{action:?} runs outside the usable designer area"
            );
        }
        assert!(action_y + action_h <= 376.0, "action row overlaps the hint");
    }

    #[test]
    fn designer_option_row_fits_under_canvas_and_above_footer() {
        let canvas_bottom = DESIGNER_CANVAS_Y + MONSTER_GRID as f32 * DESIGNER_PIXEL;
        let frame_bottom = DESIGNER_FRAME_Y + DESIGNER_FRAME_CELL;
        assert!(
            DESIGNER_FRAME_Y >= canvas_bottom,
            "frame thumbnails overlap the drawing canvas"
        );
        assert!(
            DESIGNER_OPTION_Y >= frame_bottom,
            "source options overlap the frame thumbnails"
        );
        assert!(
            DESIGNER_FRAME_DEL_X + DESIGNER_FRAME_BUTTON_W <= DESIGNER_PANEL_X,
            "frame buttons run into the settings panel"
        );
        assert!(
            DESIGNER_OPTION_Y + DESIGNER_OPTION_H <= 374.0,
            "source options overlap the bottom hint"
        );
        assert!(
            DESIGNER_SEVERITY_MORE_X + 18.0 <= DESIGNER_PANEL_X,
            "severity arrows run into the settings panel"
        );
    }

    #[test]
    fn designer_title_stays_left_of_the_settings_panel() {
        let title_width = "MONSTER DESIGNER".chars().count() as f32 * 8.0 * DESIGNER_TITLE_SIZE;
        let right = designer_title_center_x() + title_width * 0.5;
        assert!(
            right <= DESIGNER_PANEL_X - 8.0,
            "title would overlap the settings panel: {right}"
        );
    }

    #[test]
    fn designer_palette_heading_does_not_overlap_preview_heading() {
        let palette_width = "COLOR PALETTE".chars().count() as f32 * 8.0 * 0.9;
        let palette_right = designer_palette_center_x() + palette_width * 0.5;
        assert!(
            palette_right < DESIGNER_PREVIEW_LABEL_X,
            "palette heading would overlap preview: {palette_right}"
        );
    }

    #[test]
    fn designer_headings_have_a_small_gap_above_their_content() {
        let preview_label_bottom = DESIGNER_PREVIEW_Y - 10.0 + 8.0 * 0.9;
        assert!(preview_label_bottom < DESIGNER_PREVIEW_Y);
        assert_eq!(
            DESIGNER_PREVIEW_X + DESIGNER_PREVIEW_SIZE * 0.5,
            568.0,
            "preview heading should be centred over its box"
        );

        let template_label_bottom = DESIGNER_TEMPLATE_LABEL_Y + 8.0 * 0.75;
        assert!(
            template_label_bottom + 2.0 <= DESIGNER_TEMPLATE_Y - 2.0,
            "template heading should clear the selected-cell border"
        );
    }

    #[test]
    fn sound_rows_keep_values_below_labels_without_overlap() {
        let label_h = 8.0 * 0.75;
        let value_h = 8.0 * 0.85;
        let value_y = |row: f32| row + (SOUND_ACTION_H - 8.0) * 0.5;
        for (row, _next, next_label_y) in [
            (SOUND_NAME_Y, SOUND_PRESET_Y, SOUND_PRESET_Y - 8.0),
            (SOUND_PRESET_Y, SOUND_PITCH_Y, SOUND_PITCH_Y - 8.0),
            (SOUND_PITCH_Y, SOUND_SCORE_Y, SOUND_SCORE_Y - 8.0),
            (SOUND_SCORE_Y, SOUND_PRIORITY_Y, SOUND_PRIORITY_Y - 8.0),
            (SOUND_PRIORITY_Y, SOUND_SAMPLES_Y, SOUND_SAMPLES_Y - 8.0),
        ] {
            let label_bottom = row - 8.0 + label_h;
            let value_top = value_y(row);
            assert!(label_bottom < value_top, "{row} value crowds its label");
            if row == SOUND_PRESET_Y {
                let hint_bottom = SOUND_PRESET_Y + 12.0 + 8.0 * 0.65;
                assert!(
                    hint_bottom <= next_label_y,
                    "{row} preset hint overlaps the next label"
                );
            }
            assert!(
                value_top + value_h <= next_label_y,
                "{row} value overlaps the next label"
            );
        }
    }

    #[test]
    fn sound_generator_builds_a_wave_list_and_controls() {
        let mut game = Game::new();
        game.open_sound_designer(false);
        let mut batch = Batch::default();
        build(&game, &mut batch);
        assert!(!batch.atlas.is_empty(), "generator drew no waveform");
        assert!(!batch.font.is_empty(), "generator drew no labels");
    }

    #[test]
    fn sound_controls_follow_the_shared_hit_regions() {
        let actions = [
            SoundAction::Name,
            SoundAction::PresetLess,
            SoundAction::PresetMore,
            SoundAction::ApplyPreset,
            SoundAction::PitchLess,
            SoundAction::PitchMore,
            SoundAction::LengthLess,
            SoundAction::LengthMore,
            SoundAction::Score,
            SoundAction::PriorityLess,
            SoundAction::PriorityMore,
            SoundAction::SamplesLess,
            SoundAction::SamplesMore,
            SoundAction::Target,
            SoundAction::Preview,
            SoundAction::Import,
            SoundAction::Save,
            SoundAction::Assign,
            SoundAction::Delete,
            SoundAction::Back,
        ];
        for action in actions {
            let (x, y, w, h) = sound_control_rect(action);
            assert!(x >= 0.0 && y >= 0.0, "{action:?} starts off screen");
            assert!(
                x + w <= VIRTUAL_W && y + h <= VIRTUAL_H,
                "{action:?} runs off screen"
            );
            assert_eq!(
                crate::game::sound_control_at(x + w * 0.5, y + h * 0.5),
                Some(action),
                "{action:?} renders outside its hit region"
            );
        }

        let field_right = SOUND_FIELD_X + sound_control_rect(SoundAction::Name).2;
        assert!(
            SOUND_LIST_X >= field_right,
            "sound list overlaps the editable fields"
        );
        let list_bottom = SOUND_LIST_Y + crate::game::SOUND_LIST_ROWS as f32 * SOUND_LIST_ROW_H;
        assert!(
            list_bottom < crate::game::SOUND_ACTION_Y,
            "sound list overlaps the action row"
        );
    }

    #[test]
    fn custom_sprite_mirrors_for_westward_motion() {
        let mut monster = CustomMonster::blank("SIDE");
        // Asymmetric edge pixels make the horizontal flip observable.
        monster.set(0, 10, 14);
        monster.set(MONSTER_GRID - 1, 10, 4);

        let mut right = Batch::default();
        draw_custom_sprite(
            &mut right,
            &monster,
            0,
            0.0,
            0.0,
            MONSTER_GRID as f32,
            WHITE_F,
            false,
        );
        let mut left = Batch::default();
        draw_custom_sprite(
            &mut left,
            &monster,
            0,
            0.0,
            0.0,
            MONSTER_GRID as f32,
            WHITE_F,
            true,
        );

        fn color_at(batch: &Batch, x: f32, y: f32) -> [f32; 4] {
            batch
                .atlas
                .iter()
                .find(|v| v.pos[0] == x && v.pos[1] == y)
                .expect("no quad at the requested pixel")
                .color
        }

        let yellow = ega_tint(MONSTER_PALETTE[14].1, WHITE_F);
        let red = ega_tint(MONSTER_PALETTE[4].1, WHITE_F);
        assert_eq!(color_at(&right, 0.0, 10.0), yellow);
        assert_eq!(color_at(&right, 63.0, 10.0), red);
        assert_eq!(color_at(&left, 0.0, 10.0), red);
        assert_eq!(color_at(&left, 63.0, 10.0), yellow);
    }
}
