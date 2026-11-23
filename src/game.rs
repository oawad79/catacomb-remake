//! Core simulation: player, monsters, projectiles, pickups and progression.
//!
//! The numbers here come from the released Catacomb source (`OBJECTS.C`,
//! `CAT_PLAY.C`). The original is tile based and acts on a probability out of
//! 256 every logic frame; we keep those probabilities and convert them to
//! continuous units with [`SOURCE_HZ`] so movement stays frame-rate
//! independent. The original runs roughly 30 logic frames per second (its
//! refresh waits for two vertical retraces).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::audio::{PlaySound, SOUND_COUNT, Sfx, original_sound_for_editor};
use crate::custom_monster::{
    self, BUILTIN_COUNT as BUILTIN_MONSTER_COUNT, BUILTIN_NAMES as BUILTIN_MONSTER_NAMES,
    CustomMonster, GRID as MONSTER_GRID, TRANSPARENT,
};
use crate::custom_sound::{self, CustomSoundFile};
use crate::level::{
    self, Goal, Level, MAP_H, MAP_W, MonsterSpawn, T_DOOR_H, T_DOOR_V, T_FLOOR, T_KEY, T_POTION,
    T_SCROLL, T_SECRET_GATE, T_TELEPORTER,
};
#[cfg(test)]
use crate::level::{CAT_H, CAT_W, T_CHEST};

pub const VIRTUAL_W: f32 = 640.0;
pub const VIRTUAL_H: f32 = 400.0;
pub const TILE_PX: f32 = 16.0;
pub const HUD_H: f32 = 26.0;

/// The original body meter has 13 pips (`playsetup` sets hp to 13).
pub const BODY_MAX: f32 = 13.0;
/// Small radius used for wall collision. The original tests a single tile at
/// the object's centre; keeping this small lets the player navigate the
/// original's narrow one-tile gaps and still reach doors/pickups.
pub const PLAYER_RADIUS: f32 = 0.30;
/// Half-width of the wizard's two-tile sprite footprint. Object collisions use
/// this instead of `PLAYER_RADIUS` so a monster (or its shot) hits the player
/// when it touches *any part* of the sprite, not just its centre tile.
pub const PLAYER_HALF: f32 = 0.9;

const PLAYER_SPEED: f32 = 7.0;
const CHARGE_TIME: f32 = 0.75;

/// Source logic rate, used to turn `speed / 256` probabilities into tiles per
/// second. `MOVE_SCALE` trims the original 30 Hz pace slightly for our wider
/// 40-tile view, but keeps monsters fast enough to press the player.
const SOURCE_HZ: f32 = 30.0;
const MOVE_SCALE: f32 = 0.85;
/// Dormant monsters still patrol, but at a fraction of the alerted cadence so
/// a whole level does not stampede the player at once.
const ROAM_SPEED_SCALE: f32 = 0.38;
/// Chance that a searching monster follows the distance field instead of
/// making a random turn. Enough to sweep the dungeon without feeling robotic.
const SEARCH_BIAS: f32 = 0.55;

const SHOT_SPEED: f32 = 20.0;
const BIG_SHOT_SPEED: f32 = 19.0;
/// A charged `bigshot` carries this much monster-hit budget. A goblin or
/// skeleton costs 1, an ogre/gargoyle/turbogre costs 2.5, so it kills five
/// small enemies or two larger ones before disappearing.
const BIG_SHOT_PIERCE: f32 = 5.0;
const BOLT_INTERVAL: f32 = 0.08;
/// At most this many custom monsters are injected into one source level, and
/// at most this many distinct designs contribute to it.
const MAX_AUTO_MONSTERS: usize = 8;
const MAX_AUTO_KINDS: usize = 4;

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
pub struct Input {
    /// Direct 8-way movement, matching the original's arrow-key controls:
    /// each key moves (and turns) the player in that direction.
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// Hold to move without changing which way the player faces (the
    /// original's "button 2" strafe).
    pub strafe: bool,
    pub fire: bool,
    pub potion: bool,
    pub bolt: bool,
    pub nuke: bool,
    pub fire_pressed: bool,
    pub start_pressed: bool,
    pub menu_up: bool,
    pub menu_down: bool,
    /// Left/right edge on the title screen: changes the focused row.
    /// Kept alongside `menu_delta` so simple callers only need one boolean.
    pub menu_toggle: bool,
    /// -1 for left, +1 for right. Lets the level/size rows move backwards.
    pub menu_delta: i32,
    /// Escape edge. During play it opens/cancels the return-to-menu dialog;
    /// on the title it opens/cancels the exit-the-game dialog.
    pub escape_pressed: bool,
    /// Cursor position in virtual 640x400 screen coordinates. `None` when the
    /// pointer left the window. The editor uses this to pick tiles.
    pub mouse_pos: Option<(f32, f32)>,
    /// Mouse buttons held this frame. Left paints, right erases in the editor;
    /// both still work as Fire everywhere else.
    pub mouse_left: bool,
    pub mouse_right: bool,
    /// Any mouse-button press edge, used to dismiss the splash/demo.
    pub mouse_pressed: bool,
    /// Printable character typed in the monster designer's name field.
    pub typed: Option<char>,
    /// Backspace edge for the monster designer's name field.
    pub backspace: bool,
    /// Image file chosen with the designer's IMPORT button or dropped onto the
    /// window. Converted into an editable sprite during the next update.
    pub dropped_file: Option<PathBuf>,
    /// WASD camera movement in the editor, in virtual pixels per frame.
    pub editor_pan_x: f32,
    pub editor_pan_y: f32,
}

impl Input {
    /// Any real input. The splash uses this to show the menu on the first key
    /// or click, and the front end uses it to reset the attract-mode timer.
    pub fn any_pressed(&self) -> bool {
        self.up
            || self.down
            || self.left
            || self.right
            || self.strafe
            || self.fire
            || self.potion
            || self.bolt
            || self.nuke
            || self.fire_pressed
            || self.start_pressed
            || self.menu_up
            || self.menu_down
            || self.menu_toggle
            || self.menu_delta != 0
            || self.escape_pressed
            || self.mouse_left
            || self.mouse_right
            || self.mouse_pressed
            || self.typed.is_some()
            || self.backspace
            || self.dropped_file.is_some()
            || self.editor_pan_x != 0.0
            || self.editor_pan_y != 0.0
    }
}

// ---------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Title,
    Config,
    Editor,
    MonsterDesigner,
    SoundDesigner,
    Playing,
    LevelComplete,
    Dead,
    Victory,
}

/// Rows shown on the title screen. Only the rows for the active level source
/// are present, so the menu never shows controls that do nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleRow {
    Mode,
    Level,
    Config,
    Editor,
    Monster,
    Sound,
    Start,
}

/// Selectable rows on the configuration screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfigRow {
    Paint,
    Back,
}

/// Cosmetic level rendering theme. Gameplay collision and layouts are identical.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintTheme {
    Catacomb,
    Forest,
}

// ---------------------------------------------------------------------------
// Level editor
// ---------------------------------------------------------------------------

/// Top strip used by the editor toolbar. Tiles are drawn below it, with a
/// status strip at the bottom of the virtual screen.
/// Slim title strip above the editor canvas.
pub const EDITOR_TOP: f32 = 24.0;
pub const EDITOR_BOTTOM: f32 = 28.0;
/// Vertical settings panel on the right, leaving the rest for the map.
pub const EDITOR_PANEL_W: f32 = 176.0;
pub const EDITOR_PANEL_X: f32 = VIRTUAL_W - EDITOR_PANEL_W;
pub const EDITOR_STEP: usize = 16;

/// Compact settings rows and clickable brush palette. These live here so the
/// renderer and the hit-test use the exact same geometry.
pub const EDITOR_ROW_Y: f32 = 30.0;
pub const EDITOR_ROW_STEP: f32 = 24.0;
pub const EDITOR_PALETTE_X: f32 = 12.0;
pub const EDITOR_PALETTE_Y: f32 = 132.0;
pub const EDITOR_PALETTE_CELL: f32 = 14.0;
pub const EDITOR_PALETTE_GAP: f32 = 2.0;
pub const EDITOR_PALETTE_COLS: usize = 6;
pub const EDITOR_BUTTON_Y: f32 = 244.0;
pub const EDITOR_BUTTON_STEP: f32 = 24.0;

/// Monster designer layout. Shared by rendering and click hit-tests. The 64x64
/// canvas uses 4px cells, so it keeps the old 256px footprint at four times the
/// detail of the original 16x16 designer.
pub const DESIGNER_CANVAS_X: f32 = 32.0;
pub const DESIGNER_CANVAS_Y: f32 = 44.0;
pub const DESIGNER_PIXEL: f32 = 4.0;
pub const DESIGNER_PANEL_X: f32 = 320.0;
pub const DESIGNER_PANEL_W: f32 = 304.0;
pub const DESIGNER_PALETTE_X: f32 = 336.0;
pub const DESIGNER_PALETTE_Y: f32 = 108.0;
pub const DESIGNER_PALETTE_CELL: f32 = 18.0;
pub const DESIGNER_PALETTE_GAP: f32 = 4.0;
pub const DESIGNER_PALETTE_COLS: usize = 6;
/// Original-monster and saved-monster thumbnails. Clicking one copies it into
/// a new work-in-progress monster, so the template itself is never edited.
pub const DESIGNER_TEMPLATE_X: f32 = 478.0;
pub const DESIGNER_TEMPLATE_Y: f32 = 220.0;
pub const DESIGNER_TEMPLATE_CELL: f32 = 12.0;
pub const DESIGNER_TEMPLATE_GAP: f32 = 2.0;
pub const DESIGNER_TEMPLATE_COLS: usize = 8;
pub const DESIGNER_TEMPLATE_ROWS: usize = 3;
/// Flat terminal-style controls. These are hit regions only: the designer
/// renders text (and a thin caret/underline), never raised boxes or frames.
pub const DESIGNER_ACTION_MARGIN: f32 = 8.0;
pub const DESIGNER_ACTION_H: f32 = 18.0;
pub const DESIGNER_ACTION_GAP: f32 = 8.0;
pub const DESIGNER_ACTION_ROW_Y: f32 = 280.0;
pub const DESIGNER_FIELD_Y: f32 = 28.0;
pub const DESIGNER_SELECTOR_Y: f32 = 50.0;
pub const DESIGNER_SELECTOR_W: f32 = 190.0;
/// Signature-sound row opens the generator from between behavior and palette.
pub const DESIGNER_SOUND_Y: f32 = 70.0;
pub const DESIGNER_DELETE_W: f32 = 56.0;
pub const DESIGNER_SMALL_BUTTON: f32 = 18.0;
/// Animation thumbnails and add/remove buttons sit between canvas and options.
pub const DESIGNER_FRAME_X: f32 = 32.0;
pub const DESIGNER_FRAME_Y: f32 = 312.0;
pub const DESIGNER_FRAME_CELL: f32 = 24.0;
pub const DESIGNER_FRAME_GAP: f32 = 4.0;
pub const DESIGNER_FRAME_ADD_X: f32 = 260.0;
pub const DESIGNER_FRAME_DEL_X: f32 = 280.0;
pub const DESIGNER_FRAME_BUTTON_W: f32 = 20.0;
/// Animation speed arrows sit in the narrow strip before the live preview.
pub const DESIGNER_SPEED_X: f32 = 480.0;
pub const DESIGNER_SPEED_Y: f32 = 118.0;
pub const DESIGNER_SPEED_LESS_Y: f32 = 134.0;
pub const DESIGNER_SPEED_LESS_X: f32 = 480.0;
pub const DESIGNER_SPEED_MORE_X: f32 = 512.0;
/// Source/severity controls sit in the free strip under the canvas.
pub const DESIGNER_OPTION_X: f32 = 16.0;
pub const DESIGNER_OPTION_Y: f32 = 348.0;
pub const DESIGNER_OPTION_H: f32 = 18.0;
pub const DESIGNER_CHECKBOX_STEP: f32 = 80.0;
pub const DESIGNER_SEVERITY_X: f32 = 176.0;
pub const DESIGNER_SEVERITY_LESS_X: f32 = 232.0;
pub const DESIGNER_SEVERITY_MORE_X: f32 = 272.0;

/// Sound generator layout, shared by text hit-tests and the flat renderer.
pub const SOUND_WAVE_X: f32 = 16.0;
pub const SOUND_WAVE_Y: f32 = 42.0;
pub const SOUND_WAVE_W: f32 = 356.0;
pub const SOUND_WAVE_H: f32 = 112.0;
pub const SOUND_LIST_X: f32 = 388.0;
pub const SOUND_LIST_Y: f32 = 52.0;
pub const SOUND_LIST_ROW_H: f32 = 16.0;
pub const SOUND_LIST_ROWS: usize = 13;
pub const SOUND_FIELD_X: f32 = 16.0;
pub const SOUND_NAME_Y: f32 = 172.0;
pub const SOUND_PRESET_Y: f32 = 192.0;
pub const SOUND_PITCH_Y: f32 = 220.0;
pub const SOUND_LENGTH_Y: f32 = 220.0;
pub const SOUND_SCORE_Y: f32 = 244.0;
pub const SOUND_PRIORITY_Y: f32 = 268.0;
pub const SOUND_SAMPLES_Y: f32 = 288.0;
pub const SOUND_FIELD_W: f32 = 356.0;
pub const SOUND_ACTION_Y: f32 = 340.0;
pub const SOUND_ACTION_H: f32 = 12.0;
pub const SOUND_MARGIN: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorSource {
    New,
    Original,
    Watabou,
    Custom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorRow {
    Source,
    Level,
    Width,
    Height,
    Save,
    Play,
    Back,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DesignerAction {
    Name,
    Base,
    Sound,
    Delete,
    FrameAdd,
    FrameDel,
    Save,
    Clear,
    Load,
    Image,
    Back,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DesignerOption {
    Original,
    Watabou,
    SeverityLess,
    SeverityMore,
    SpeedLess,
    SpeedMore,
}

/// Flat controls in the sound generator. Each one is text-only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SoundAction {
    Name,
    PresetLess,
    PresetMore,
    ApplyPreset,
    PitchLess,
    PitchMore,
    LengthLess,
    LengthMore,
    Score,
    PriorityLess,
    PriorityMore,
    SamplesLess,
    SamplesMore,
    Target,
    Preview,
    Import,
    Save,
    Assign,
    Delete,
    Back,
}

/// Which text/numeric row receives keyboard input in the generator.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SoundField {
    Name,
    Score,
    Priority,
    Samples,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditorBrush {
    Floor,
    Wall,
    Crack,
    DoorV,
    DoorH,
    Teleporter,
    SecretGate,
    Potion,
    Scroll,
    Key,
    Chest,
    Player,
    Goblin,
    Skeleton,
    Ogre,
    Gargoyle,
    Dragon,
    Turbogre,
    GunNorth,
    GunWest,
    /// A player-drawn monster: palette index and original behaviour kind.
    Custom {
        index: u8,
        base: u8,
    },
}

/// Built-in editor brushes. Custom monsters follow these in the palette.
pub const EDITOR_BRUSHES: &[EditorBrush] = &[
    EditorBrush::Floor,
    EditorBrush::Wall,
    EditorBrush::Crack,
    EditorBrush::DoorV,
    EditorBrush::DoorH,
    EditorBrush::Teleporter,
    EditorBrush::SecretGate,
    EditorBrush::Potion,
    EditorBrush::Scroll,
    EditorBrush::Key,
    EditorBrush::Chest,
    EditorBrush::Player,
    EditorBrush::Goblin,
    EditorBrush::Skeleton,
    EditorBrush::Ogre,
    EditorBrush::Gargoyle,
    EditorBrush::Dragon,
    EditorBrush::Turbogre,
    EditorBrush::GunNorth,
    EditorBrush::GunWest,
];

/// Top-left virtual position of one brush palette icon.
pub fn editor_palette_cell(index: usize) -> (f32, f32) {
    let stride = EDITOR_PALETTE_CELL + EDITOR_PALETTE_GAP;
    let col = index % EDITOR_PALETTE_COLS;
    let row = index / EDITOR_PALETTE_COLS;
    (
        EDITOR_PANEL_X + EDITOR_PALETTE_X + col as f32 * stride,
        EDITOR_PALETTE_Y + row as f32 * stride,
    )
}

/// Hit-test the clickable brush grid. Returns the brush index under a virtual
/// screen position, or `None` outside the palette.
pub fn editor_palette_index_at(x: f32, y: f32, count: usize) -> Option<usize> {
    if x < EDITOR_PANEL_X || x >= VIRTUAL_W {
        return None;
    }
    let stride = EDITOR_PALETTE_CELL + EDITOR_PALETTE_GAP;
    let local_x = x - EDITOR_PANEL_X - EDITOR_PALETTE_X;
    let local_y = y - EDITOR_PALETTE_Y;
    if local_x < 0.0 || local_y < 0.0 {
        return None;
    }
    let col = (local_x / stride) as usize;
    let row = (local_y / stride) as usize;
    if col >= EDITOR_PALETTE_COLS || row * EDITOR_PALETTE_COLS + col >= count {
        return None;
    }
    // Ignore the three-pixel gutter between icons.
    if local_x % stride > EDITOR_PALETTE_CELL || local_y % stride > EDITOR_PALETTE_CELL {
        return None;
    }
    Some(row * EDITOR_PALETTE_COLS + col)
}

/// Hit-test a settings/action row in the right panel.
pub fn editor_panel_row_at(x: f32, y: f32) -> Option<EditorRow> {
    if x < EDITOR_PANEL_X || x >= VIRTUAL_W {
        return None;
    }
    const SETTINGS: [EditorRow; 4] = [
        EditorRow::Source,
        EditorRow::Level,
        EditorRow::Width,
        EditorRow::Height,
    ];
    for (i, row) in SETTINGS.iter().enumerate() {
        let ry = EDITOR_ROW_Y + i as f32 * EDITOR_ROW_STEP;
        if y >= ry - 4.0 && y <= ry + EDITOR_ROW_STEP - 4.0 {
            return Some(*row);
        }
    }
    const ACTIONS: [EditorRow; 3] = [EditorRow::Save, EditorRow::Play, EditorRow::Back];
    for (i, row) in ACTIONS.iter().enumerate() {
        let ry = EDITOR_BUTTON_Y + i as f32 * EDITOR_BUTTON_STEP;
        if y >= ry - 4.0 && y <= ry + EDITOR_BUTTON_STEP - 4.0 {
            return Some(*row);
        }
    }
    None
}

/// Short behaviour label shown in the monster designer.
pub fn monster_behavior_name(kind: u8) -> &'static str {
    BUILTIN_MONSTER_NAMES
        .get(kind as usize)
        .copied()
        .unwrap_or("GOBLIN")
}

/// Built-in brushes plus every loaded custom monster.
pub fn editor_brush_count(custom_count: usize) -> usize {
    EDITOR_BRUSHES.len() + custom_count.min(custom_monster::MAX)
}

/// Resolve a palette slot to a brush. Slots beyond the built-ins are custom
/// monsters, with their original behaviour kind copied into the brush.
pub fn editor_brush_at(custom: &[CustomMonster], index: usize) -> Option<EditorBrush> {
    if index < EDITOR_BRUSHES.len() {
        return Some(EDITOR_BRUSHES[index]);
    }
    let custom_index = index - EDITOR_BRUSHES.len();
    custom.get(custom_index).map(|m| EditorBrush::Custom {
        index: custom_index as u8,
        base: m.base_kind,
    })
}

/// Designer canvas pixel under a virtual position.
pub fn designer_canvas_at(x: f32, y: f32) -> Option<(usize, usize)> {
    let local_x = x - DESIGNER_CANVAS_X;
    let local_y = y - DESIGNER_CANVAS_Y;
    if local_x < 0.0 || local_y < 0.0 {
        return None;
    }
    let px = (local_x / DESIGNER_PIXEL) as usize;
    let py = (local_y / DESIGNER_PIXEL) as usize;
    if px >= MONSTER_GRID || py >= MONSTER_GRID {
        return None;
    }
    Some((px, py))
}

/// Animation thumbnail under a virtual position.
pub fn designer_frame_thumb_at(x: f32, y: f32, count: usize) -> Option<usize> {
    let stride = DESIGNER_FRAME_CELL + DESIGNER_FRAME_GAP;
    let local_x = x - DESIGNER_FRAME_X;
    let local_y = y - DESIGNER_FRAME_Y;
    if local_x < 0.0 || local_y < 0.0 || local_y > DESIGNER_FRAME_CELL {
        return None;
    }
    let index = (local_x / stride) as usize;
    if index >= count || index >= custom_monster::MAX_FRAMES {
        return None;
    }
    (local_x % stride <= DESIGNER_FRAME_CELL).then_some(index)
}

/// Add/remove-frame buttons beneath the drawing canvas.
pub fn designer_frame_action_at(x: f32, y: f32) -> Option<DesignerAction> {
    if y < DESIGNER_FRAME_Y || y > DESIGNER_FRAME_Y + DESIGNER_FRAME_CELL {
        return None;
    }
    if x >= DESIGNER_FRAME_ADD_X && x < DESIGNER_FRAME_ADD_X + DESIGNER_FRAME_BUTTON_W {
        return Some(DesignerAction::FrameAdd);
    }
    if x >= DESIGNER_FRAME_DEL_X && x < DESIGNER_FRAME_DEL_X + DESIGNER_FRAME_BUTTON_W {
        return Some(DesignerAction::FrameDel);
    }
    None
}

/// Designer palette swatch under a virtual position. `-1` is the eraser.
pub fn designer_palette_at(x: f32, y: f32) -> Option<i8> {
    let stride = DESIGNER_PALETTE_CELL + DESIGNER_PALETTE_GAP;
    let local_x = x - DESIGNER_PALETTE_X;
    let local_y = y - DESIGNER_PALETTE_Y;
    if local_x < 0.0 || local_y < 0.0 {
        return None;
    }
    let col = (local_x / stride) as usize;
    let row = (local_y / stride) as usize;
    let index = row * DESIGNER_PALETTE_COLS + col;
    // Slot 0 is the eraser, then the 16 EGA colours.
    if index > 16 || col >= DESIGNER_PALETTE_COLS {
        return None;
    }
    if local_x % stride > DESIGNER_PALETTE_CELL || local_y % stride > DESIGNER_PALETTE_CELL {
        return None;
    }
    Some(index as i8 - 1)
}

/// Top-left virtual position of a monster thumbnail.
pub fn designer_template_cell(index: usize) -> (f32, f32) {
    let stride = DESIGNER_TEMPLATE_CELL + DESIGNER_TEMPLATE_GAP;
    (
        DESIGNER_TEMPLATE_X + (index % DESIGNER_TEMPLATE_COLS) as f32 * stride,
        DESIGNER_TEMPLATE_Y + (index / DESIGNER_TEMPLATE_COLS) as f32 * stride,
    )
}

/// Rectangle of one compact designer control, shared by rendering and clicks.
pub fn designer_action_rect(action: DesignerAction) -> (f32, f32, f32, f32) {
    let x = DESIGNER_PANEL_X + DESIGNER_ACTION_MARGIN;
    match action {
        DesignerAction::Name => (
            x,
            DESIGNER_FIELD_Y,
            DESIGNER_PANEL_W - DESIGNER_ACTION_MARGIN * 2.0,
            DESIGNER_ACTION_H,
        ),
        DesignerAction::Base => (
            x,
            DESIGNER_SELECTOR_Y,
            DESIGNER_SELECTOR_W,
            DESIGNER_ACTION_H,
        ),
        DesignerAction::Sound => (
            x,
            DESIGNER_SOUND_Y,
            DESIGNER_PANEL_W - DESIGNER_ACTION_MARGIN * 2.0,
            DESIGNER_ACTION_H,
        ),
        DesignerAction::Delete => (
            x + DESIGNER_SELECTOR_W + DESIGNER_ACTION_GAP,
            DESIGNER_SELECTOR_Y,
            DESIGNER_DELETE_W,
            DESIGNER_ACTION_H,
        ),
        DesignerAction::FrameAdd => (
            DESIGNER_FRAME_ADD_X,
            DESIGNER_FRAME_Y,
            DESIGNER_FRAME_BUTTON_W,
            DESIGNER_FRAME_CELL,
        ),
        DesignerAction::FrameDel => (
            DESIGNER_FRAME_DEL_X,
            DESIGNER_FRAME_Y,
            DESIGNER_FRAME_BUTTON_W,
            DESIGNER_FRAME_CELL,
        ),
        DesignerAction::Save
        | DesignerAction::Clear
        | DesignerAction::Load
        | DesignerAction::Image
        | DesignerAction::Back => {
            let (offset, width) = match action {
                DesignerAction::Save => (0.0, 44.0),
                DesignerAction::Clear => (52.0, 48.0),
                DesignerAction::Load => (108.0, 44.0),
                DesignerAction::Image => (160.0, 48.0),
                DesignerAction::Back => (216.0, 44.0),
                _ => unreachable!(),
            };
            (x + offset, DESIGNER_ACTION_ROW_Y, width, DESIGNER_ACTION_H)
        }
    }
}

/// Number of designer thumbnails: originals first, then saved monsters.
pub fn designer_template_count(custom_count: usize) -> usize {
    BUILTIN_MONSTER_COUNT + custom_count.min(custom_monster::MAX)
}

/// Monster thumbnail under a virtual position.
pub fn designer_template_at(x: f32, y: f32, count: usize) -> Option<usize> {
    let stride = DESIGNER_TEMPLATE_CELL + DESIGNER_TEMPLATE_GAP;
    let local_x = x - DESIGNER_TEMPLATE_X;
    let local_y = y - DESIGNER_TEMPLATE_Y;
    if local_x < 0.0 || local_y < 0.0 {
        return None;
    }
    let col = (local_x / stride) as usize;
    let row = (local_y / stride) as usize;
    if col >= DESIGNER_TEMPLATE_COLS || row >= DESIGNER_TEMPLATE_ROWS {
        return None;
    }
    if local_x % stride > DESIGNER_TEMPLATE_CELL || local_y % stride > DESIGNER_TEMPLATE_CELL {
        return None;
    }
    let index = row * DESIGNER_TEMPLATE_COLS + col;
    (index < count).then_some(index)
}

/// Designer action button under a virtual position.
pub fn designer_action_at(x: f32, y: f32) -> Option<DesignerAction> {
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
    ACTIONS.into_iter().find(|action| {
        let (bx, by, w, h) = designer_action_rect(*action);
        x >= bx && x < bx + w && y >= by && y < by + h
    })
}

/// Rectangle of one flat sound-generator text control.
pub fn sound_control_rect(action: SoundAction) -> (f32, f32, f32, f32) {
    match action {
        SoundAction::Name => (SOUND_FIELD_X, SOUND_NAME_Y, SOUND_FIELD_W, SOUND_ACTION_H),
        SoundAction::PresetLess => (SOUND_FIELD_X + 54.0, SOUND_PRESET_Y, 12.0, SOUND_ACTION_H),
        SoundAction::PresetMore => (SOUND_FIELD_X + 250.0, SOUND_PRESET_Y, 12.0, SOUND_ACTION_H),
        SoundAction::ApplyPreset => (SOUND_FIELD_X + 270.0, SOUND_PRESET_Y, 56.0, SOUND_ACTION_H),
        SoundAction::PitchLess => (SOUND_FIELD_X + 54.0, SOUND_PITCH_Y, 12.0, SOUND_ACTION_H),
        SoundAction::PitchMore => (SOUND_FIELD_X + 96.0, SOUND_PITCH_Y, 12.0, SOUND_ACTION_H),
        SoundAction::LengthLess => (SOUND_FIELD_X + 196.0, SOUND_LENGTH_Y, 12.0, SOUND_ACTION_H),
        SoundAction::LengthMore => (SOUND_FIELD_X + 238.0, SOUND_LENGTH_Y, 12.0, SOUND_ACTION_H),
        SoundAction::Score => (SOUND_FIELD_X, SOUND_SCORE_Y, SOUND_FIELD_W, SOUND_ACTION_H),
        SoundAction::PriorityLess => (
            SOUND_FIELD_X + 92.0,
            SOUND_PRIORITY_Y,
            SOUND_ACTION_H,
            SOUND_ACTION_H,
        ),
        SoundAction::PriorityMore => (
            SOUND_FIELD_X + 180.0,
            SOUND_PRIORITY_Y,
            SOUND_ACTION_H,
            SOUND_ACTION_H,
        ),
        SoundAction::SamplesLess => (
            SOUND_FIELD_X + 92.0,
            SOUND_SAMPLES_Y,
            SOUND_ACTION_H,
            SOUND_ACTION_H,
        ),
        SoundAction::SamplesMore => (
            SOUND_FIELD_X + 180.0,
            SOUND_SAMPLES_Y,
            SOUND_ACTION_H,
            SOUND_ACTION_H,
        ),
        SoundAction::Target
        | SoundAction::Preview
        | SoundAction::Import
        | SoundAction::Save
        | SoundAction::Assign
        | SoundAction::Delete
        | SoundAction::Back => {
            let (offset, width) = match action {
                SoundAction::Target => (0.0, 88.0),
                SoundAction::Preview => (92.0, 60.0),
                SoundAction::Import => (156.0, 60.0),
                SoundAction::Save => (220.0, 52.0),
                SoundAction::Assign => (276.0, 60.0),
                SoundAction::Delete => (340.0, 60.0),
                SoundAction::Back => (404.0, 44.0),
                _ => unreachable!(),
            };
            (SOUND_MARGIN + offset, SOUND_ACTION_Y, width, SOUND_ACTION_H)
        }
    }
}

/// Sound-generator control under a virtual position.
pub fn sound_control_at(x: f32, y: f32) -> Option<SoundAction> {
    const ACTIONS: [SoundAction; 20] = [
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
    ACTIONS.into_iter().find(|action| {
        let (ax, ay, w, h) = sound_control_rect(*action);
        x >= ax && x < ax + w && y >= ay && y < ay + h
    })
}

/// Top row of the sound list for a selection that may be scrolled out of view.
pub fn sound_list_offset(selection: usize, count: usize) -> usize {
    if count <= SOUND_LIST_ROWS {
        return 0;
    }
    selection
        .saturating_sub(SOUND_LIST_ROWS - 1)
        .min(count - SOUND_LIST_ROWS)
}

/// Absolute sound-list entry under a virtual position, if any.
pub fn sound_row_at(x: f32, y: f32, selection: usize, count: usize) -> Option<usize> {
    if x < SOUND_LIST_X || x >= VIRTUAL_W - SOUND_MARGIN || count == 0 {
        return None;
    }
    let local = y - SOUND_LIST_Y;
    if local < 0.0 {
        return None;
    }
    let row = (local / SOUND_LIST_ROW_H) as usize;
    let index = sound_list_offset(selection, count) + row;
    (row < SOUND_LIST_ROWS && index < count).then_some(index)
}

/// Source checkboxes, severity arrows and animation-speed arrows.
pub fn designer_option_at(x: f32, y: f32) -> Option<DesignerOption> {
    if y >= DESIGNER_SPEED_LESS_Y && y < DESIGNER_SPEED_LESS_Y + DESIGNER_OPTION_H {
        if x >= DESIGNER_SPEED_LESS_X && x < DESIGNER_SPEED_LESS_X + DESIGNER_SMALL_BUTTON {
            return Some(DesignerOption::SpeedLess);
        }
        if x >= DESIGNER_SPEED_MORE_X && x < DESIGNER_SPEED_MORE_X + DESIGNER_SMALL_BUTTON {
            return Some(DesignerOption::SpeedMore);
        }
        return None;
    }
    if y < DESIGNER_OPTION_Y || y >= DESIGNER_OPTION_Y + DESIGNER_OPTION_H {
        return None;
    }
    let original = DESIGNER_OPTION_X;
    let watabou = original + DESIGNER_CHECKBOX_STEP;
    if x >= original && x < original + 72.0 {
        return Some(DesignerOption::Original);
    }
    if x >= watabou && x < watabou + 72.0 {
        return Some(DesignerOption::Watabou);
    }
    if x >= DESIGNER_SEVERITY_LESS_X && x < DESIGNER_SEVERITY_LESS_X + DESIGNER_SMALL_BUTTON {
        return Some(DesignerOption::SeverityLess);
    }
    if x >= DESIGNER_SEVERITY_MORE_X && x < DESIGNER_SEVERITY_MORE_X + DESIGNER_SMALL_BUTTON {
        return Some(DesignerOption::SeverityMore);
    }
    None
}

impl EditorBrush {
    pub fn label(self) -> &'static str {
        match self {
            EditorBrush::Floor => "FLOOR",
            EditorBrush::Wall => "WALL",
            EditorBrush::Crack => "CRACK",
            EditorBrush::DoorV => "DOOR V",
            EditorBrush::DoorH => "DOOR H",
            EditorBrush::Teleporter => "TELEPORTER",
            EditorBrush::SecretGate => "SECRET GATE",
            EditorBrush::Potion => "POTION",
            EditorBrush::Scroll => "SCROLL",
            EditorBrush::Key => "KEY",
            EditorBrush::Chest => "CHEST",
            EditorBrush::Player => "PLAYER START",
            EditorBrush::Goblin => "GOBLIN",
            EditorBrush::Skeleton => "SKELETON",
            EditorBrush::Ogre => "OGRE",
            EditorBrush::Gargoyle => "GARGOYLE",
            EditorBrush::Dragon => "DRAGON",
            EditorBrush::Turbogre => "TURBOGRE",
            EditorBrush::GunNorth => "GUN N",
            EditorBrush::GunWest => "GUN W",
            EditorBrush::Custom { .. } => "CUSTOM",
        }
    }

    /// Monster brushes carry a behaviour kind; terrain brushes do not.
    pub fn monster_kind(self) -> Option<u8> {
        match self {
            EditorBrush::Goblin => Some(0),
            EditorBrush::Skeleton => Some(1),
            EditorBrush::Ogre => Some(2),
            EditorBrush::Gargoyle => Some(3),
            EditorBrush::Dragon => Some(4),
            EditorBrush::Turbogre => Some(5),
            EditorBrush::GunNorth => Some(6),
            EditorBrush::GunWest => Some(7),
            EditorBrush::Custom { base, .. } => Some(base),
            _ => None,
        }
    }

    /// Runtime custom-monster index, if this is a player-drawn brush.
    pub fn custom_index(self) -> Option<u8> {
        match self {
            EditorBrush::Custom { index, .. } => Some(index),
            _ => None,
        }
    }

    fn tile(self) -> u8 {
        match self {
            EditorBrush::Floor => level::T_FLOOR,
            EditorBrush::Wall => level::T_WALL_FIRST,
            EditorBrush::Crack => level::T_CRACKED_FIRST,
            EditorBrush::DoorV => level::T_DOOR_V,
            EditorBrush::DoorH => level::T_DOOR_H,
            EditorBrush::Teleporter => level::T_TELEPORTER,
            EditorBrush::SecretGate => level::T_SECRET_GATE,
            EditorBrush::Potion => level::T_POTION,
            EditorBrush::Scroll => level::T_SCROLL,
            EditorBrush::Key => level::T_KEY,
            EditorBrush::Chest => level::T_CHEST,
            EditorBrush::Player => level::T_FLOOR,
            _ => level::T_FLOOR,
        }
    }

    fn goal(self) -> Option<bool> {
        match self {
            EditorBrush::Teleporter => Some(false),
            EditorBrush::SecretGate => Some(true),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct EditorState {
    pub source: EditorSource,
    pub source_index: usize,
    pub new_width: usize,
    pub new_height: usize,
    pub focus: EditorRow,
    pub brush_index: usize,
    pub cam: (f32, f32),
    pub hover: Option<(i32, i32)>,
    pub current_name: String,
    pub dirty: bool,
}

impl EditorState {
    const ROWS: &'static [EditorRow] = &[
        EditorRow::Source,
        EditorRow::Level,
        EditorRow::Width,
        EditorRow::Height,
        EditorRow::Save,
        EditorRow::Play,
        EditorRow::Back,
    ];

    fn new() -> EditorState {
        EditorState {
            source: EditorSource::New,
            source_index: 0,
            new_width: 64,
            new_height: 64,
            focus: EditorRow::Source,
            brush_index: 0,
            cam: (0.0, 0.0),
            hover: None,
            current_name: "UNTITLED".to_string(),
            dirty: false,
        }
    }

    pub fn focused_row(&self) -> EditorRow {
        Self::ROWS
            .iter()
            .find(|r| **r == self.focus)
            .copied()
            .unwrap_or(Self::ROWS[0])
    }

    /// Width/height rows move in 16-tile steps and stay inside the map.
    pub fn stepped_size(value: usize, delta: i32) -> usize {
        let max = level::MAP_W.min(level::MAP_H);
        let current = (value / EDITOR_STEP) as i32;
        (current + delta.signum()).clamp(1, (max / EDITOR_STEP) as i32) as usize * EDITOR_STEP
    }

    pub fn move_focus(&mut self, delta: i32) {
        let count = Self::ROWS.len() as i32;
        let current = Self::ROWS
            .iter()
            .position(|r| *r == self.focus)
            .unwrap_or(0) as i32;
        let next = (current + delta).rem_euclid(count) as usize;
        self.focus = Self::ROWS[next];
    }

    pub fn source_count(&self) -> usize {
        match self.source {
            EditorSource::New => 0,
            EditorSource::Original => level::LEVEL_COUNT,
            EditorSource::Watabou => level::watabou_level_count(),
            EditorSource::Custom => level::custom_level_count(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MonsterDesignerState {
    pub monster: CustomMonster,
    /// Selected palette entry: -1 is the eraser, 0..15 are EGA colours.
    pub color: i8,
    pub name_focus: bool,
    pub hover: Option<(usize, usize)>,
    /// Command button under the pointer, used by the renderer for hover styling.
    pub button_hover: Option<DesignerAction>,
    /// Small plus/minus control under the pointer.
    pub option_hover: Option<DesignerOption>,
    /// `LOAD` button cursor into saved custom monsters.
    pub load_index: usize,
    /// Highlighted thumbnail in the combined original + saved template grid.
    pub template_index: usize,
    /// Frame currently being edited in the canvas.
    pub frame_index: usize,
    /// Clock used only to animate the live preview.
    pub preview_time: f32,
    /// Exact backing file of the selected saved template. Keeping the path (not
    /// just its index) makes DELETE safe if the file list changes elsewhere.
    pub selected_path: Option<PathBuf>,
    /// Set by the IMAGE button; the front end opens a native file dialog.
    pub import_requested: bool,
    pub message: String,
}

impl MonsterDesignerState {
    fn new() -> MonsterDesignerState {
        MonsterDesignerState {
            monster: CustomMonster::blank("MONSTER"),
            color: 14,
            name_focus: true,
            hover: None,
            button_hover: None,
            option_hover: None,
            load_index: 0,
            template_index: 0,
            frame_index: 0,
            preview_time: 0.0,
            selected_path: None,
            import_requested: false,
            message: "PICK A TEMPLATE OR DRAW".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTarget {
    Detect,
    Chase,
    Hit,
    Signature,
}

impl SoundTarget {
    pub fn name(self) -> &'static str {
        match self {
            Self::Detect => "DETECT",
            Self::Chase => "CHASE",
            Self::Hit => "HIT",
            Self::Signature => "SIGNATURE",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Detect => Self::Chase,
            Self::Chase => Self::Hit,
            Self::Hit => Self::Signature,
            Self::Signature => Self::Detect,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SoundDesignerState {
    /// Work-in-progress sound. `path` stays empty until it is saved.
    pub draft: CustomSoundFile,
    pub field: SoundField,
    pub selection: usize,
    pub hover: Option<SoundAction>,
    pub hover_row: Option<usize>,
    /// Friendly preset selected in the simple generator.
    pub preset: usize,
    pub pitch: i8,
    pub length: u8,
    /// Which monster sound slot ASSIGN writes when opened from the designer.
    pub target: SoundTarget,
    /// Opening from MONSTER lets SAVE/ASSIGN write back to `game.designer`.
    pub return_to_designer: bool,
    pub import_requested: bool,
    pub message: String,
}

impl SoundDesignerState {
    fn new() -> SoundDesignerState {
        let score = custom_sound::DEFAULT_SCORE.to_string();
        let data = custom_sound::compile_score(&score).unwrap_or_default();
        SoundDesignerState {
            draft: CustomSoundFile {
                id: "SOUND".to_string(),
                path: PathBuf::new(),
                title: "SOUND".to_string(),
                priority: custom_sound::DEFAULT_PRIORITY,
                samples: custom_sound::DEFAULT_SAMPLES,
                score,
                data,
            },
            field: SoundField::Score,
            selection: Sfx::TagMon as usize,
            hover: None,
            hover_row: None,
            preset: 0,
            pitch: 0,
            length: 4,
            target: SoundTarget::Detect,
            return_to_designer: false,
            import_requested: false,
            message: "PICK A PRESET OR TYPE A SCORE".to_string(),
        }
    }
}

pub struct Player {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub body: f32,
    /// Shot charge, 0..=1 (the original counts 0..13 pips).
    pub power: f32,
    pub charging: bool,
    pub keys: u32,
    pub potions: u32,
    pub bolts: u32,
    pub nukes: u32,
    pub treasure: u32,
    pub invuln: f32,
    pub hurt: f32,
    pub bob: f32,
    /// Time left on the attack pose (the original's sprite stage 2).
    pub attack: f32,
    /// Walk-cycle phase, advanced only while the player actually moves.
    pub walk: f32,
    /// Bolt spells fire eight big shots over a short burst.
    pub bolts_left: u32,
    pub bolt_timer: f32,
}

impl Player {
    fn new(x: f32, y: f32) -> Player {
        Player {
            x,
            y,
            angle: -std::f32::consts::FRAC_PI_2,
            body: BODY_MAX,
            power: 0.0,
            charging: false,
            keys: 0,
            // `playsetup`: 3 potions, 3 scrolls of bolts, 2 scrolls of nukes.
            potions: 3,
            bolts: 3,
            nukes: 2,
            treasure: 0,
            invuln: 0.0,
            hurt: 0.0,
            bob: 0.0,
            attack: 0.0,
            walk: 0.0,
            bolts_left: 0,
            bolt_timer: 0.0,
        }
    }

    /// The sprite only has four facings. Diagonals alternate between their two
    /// cardinals, in the same order as the original's decomposed diagonal step
    /// (NE: E then N, SE: S then E, SW: W then S, NW: N then W).
    pub fn facing_dir(&self) -> u32 {
        let step = (((self.angle + std::f32::consts::FRAC_PI_2) / (std::f32::consts::TAU / 8.0))
            .round() as i32)
            .rem_euclid(8);
        let walk_frame = (self.walk as i32) & 1;
        if step % 2 == 0 {
            (step / 2) as u32
        } else {
            let first = ((step + 1) / 2) as u32 % 4;
            let second = (first + 3) % 4;
            if walk_frame == 0 { first } else { second }
        }
    }
}

pub struct Monster {
    pub x: f32,
    pub y: f32,
    /// 0 goblin, 1 skeleton, 2 ogre, 3 gargoyle, 4 dragon, 5 turbogre,
    /// 6 north gun, 7 west gun. This is always the behaviour kind; custom
    /// artwork is selected separately by `custom`.
    pub kind: u8,
    /// Index into `Game::custom_monsters`, or `None` for original artwork.
    pub custom: Option<u8>,
    /// 1..=5 designer severity; original monsters are always severity 1.
    pub severity: u8,
    pub hp: i32,
    pub max_hp: i32,
    pub damage: f32,
    pub score: u32,
    /// Footprint in tiles (2..5), straight from `OBJECTS.C`.
    pub size: i32,
    pub speed: f32,
    /// Generous radius used when shots test against this monster's body.
    pub hit_radius: f32,
    /// Sprite facing, 0=N, 1=E, 2=S, 3=W. `OBJECTS.C` gives the monsters
    /// `dirmask=3`, so the original's eight directions collapse to four.
    pub dir: u32,
    /// Sprite animation stage. The original `walk()` toggles only these two
    /// walking frames (`stage ^= 1`) when the monster advances a whole tile.
    pub stage: u32,
    /// Clock for custom-art animation frames; original art uses `stage` instead.
    pub frame_time: f32,
    /// Accumulates elapsed time until the next one-tile step, the continuous
    /// equivalent of the original's `rndt() < speed` check each logic frame.
    pub step_acc: f32,
    /// Original `activeobj.active`: once on screen a monster stays alert and
    /// keeps chasing after the player breaks line of sight, until it leaves
    /// the wider scroll window.
    pub active: bool,
    /// Direction used while the monster is still dormant. It wanders the
    /// dungeon instead of standing still until the player comes into view.
    pub roam_dir: u32,
    /// Time until this monster picks a new wandering direction.
    pub roam_turn: f32,
    pub hurt: f32,
    pub touch_cd: f32,
    pub shoot_cd: f32,
    pub dead_timer: f32,
    /// One-shot state sounds; reset when the monster loses alertness.
    pub chase_announced: bool,
}

impl Monster {
    #[cfg(test)]
    fn new(kind: u8, x: f32, y: f32) -> Monster {
        Self::with_custom(kind, x, y, None, custom_monster::MIN_SEVERITY)
    }

    /// Same behaviour as `new`, but with a player-drawn sprite and its
    /// designer severity attached. Severity scales hit points, damage, movement
    /// and body size while the underlying original behaviour is kept intact.
    fn with_custom(kind: u8, x: f32, y: f32, custom: Option<u8>, severity: u8) -> Monster {
        // (hit points, action probability / 256, contact damage, points)
        let (hp, prob, damage, score) = match kind {
            0 => (1, 75, 1.0, 50),
            1 => (1, 130, 1.0, 150),
            2 => (5, 75, 2.0, 250),
            3 => (10, 175, 3.0, 500),
            4 => (75, 100, 5.0, 1000),
            5 => (5, 255, 2.0, 500),
            6 | 7 => (255, 10, 0.0, 0),
            _ => (1, 75, 1.0, 50),
        };
        let severity = custom_monster::clamp_severity(severity);
        let size = monster_footprint(kind, severity);
        let scale = 1.0 + (severity as f32 - 1.0) * 0.5;
        let hp = ((hp as f32) * scale).ceil() as i32;
        // 1, 1.5, 2, 2.5, 3 times the original contact damage; turrets stay
        // harmless to touch because they only shoot.
        let damage = damage * scale;
        let speed =
            prob as f32 / 256.0 * SOURCE_HZ * MOVE_SCALE * (1.0 + (severity as f32 - 1.0) * 0.12);
        // The source fires from `gargthink`/`dragonthink` about every 0.35s /
        // 0.65s once the speed probability is included; keep that pressure.
        let shoot_cd = match kind {
            3 => 0.20 + rand_unit() * 0.30,
            4 => 0.40 + rand_unit() * 0.40,
            6 | 7 => 0.25 + rand_unit() * 0.45,
            _ => 0.8 + rand_unit() * 1.6,
        };
        Monster {
            x,
            y,
            kind,
            custom,
            severity,
            hp,
            max_hp: hp,
            damage,
            score,
            size,
            speed,
            hit_radius: (size as f32 * 0.5 - 0.05).max(0.35),
            dir: 0,
            stage: 0,
            frame_time: 0.0,
            step_acc: 0.0,
            active: false,
            roam_dir: ((x as u32).wrapping_mul(3) ^ (y as u32).wrapping_mul(5) ^ kind as u32) & 3,
            roam_turn: 0.4 + rand_unit() * 1.8,
            hurt: 0.0,
            touch_cd: 0.0,
            shoot_cd,
            dead_timer: 0.0,
            chase_announced: false,
        }
    }

    #[inline]
    pub fn is_turret(&self) -> bool {
        self.kind >= 6
    }
}

pub struct Shot {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub damage: i32,
    pub life: f32,
    pub hostile: bool,
    /// Big shots are 2x2, pierce monsters and keep going after smashing a
    /// cracked wall. The original calls these `bigshot`.
    pub big: bool,
    /// Remaining monster-hit budget for a big shot. A small monster costs 1,
    /// a larger one 2.5, so a fresh shot kills five small monsters or two
    /// larger ones before vanishing.
    pub pierce: f32,
    /// Animation stage. The original's `walk()` flips `obj.stage ^= 1` on
    /// every step, so a missile alternates its two sprite frames as it flies.
    pub stage: u32,
    /// Cardinal direction for the sprite, 0=N, 1=E, 2=S, 3=W. Missiles always
    /// keep the thrower's cardinal facing (`o[new].dir = obj.dir`).
    pub dir: u32,
}

pub struct Effect {
    pub x: f32,
    pub y: f32,
    pub kind: EffectKind,
    pub life: f32,
    pub max_life: f32,
    pub size: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EffectKind {
    Spark,
    Blood,
    Boom,
    Flame,
}

pub struct Game {
    pub mode: Mode,
    pub level_index: usize,
    pub level: Level,
    pub player: Player,
    pub monsters: Vec<Monster>,
    pub shots: Vec<Shot>,
    pub effects: Vec<Effect>,
    pub score: u32,
    pub best: u32,
    pub kills: u32,
    pub time: f32,
    pub cam: (f32, f32),
    pub message: String,
    pub message_t: f32,
    pub flash: f32,
    pub shake: f32,
    pub title_choice: usize,
    /// Index into [`Game::title_rows`] currently selected on the title screen.
    pub title_focus: usize,
    /// Row currently selected on the configuration screen.
    pub config_focus: ConfigRow,
    /// Cosmetic wall/floor paint selected in the configuration screen.
    pub theme: PaintTheme,
    /// Full state of the level editor, kept separate from the running level.
    pub editor: EditorState,
    /// Player-drawn monsters available as level-editor brushes.
    pub custom_monsters: Vec<CustomMonster>,
    /// Full state of the pixel-art monster designer.
    pub designer: MonsterDesignerState,
    /// Full state of the PC-speaker sound generator.
    pub sound_designer: SoundDesignerState,
    /// Saved generated sounds, kept in load order for the generator list.
    pub custom_sounds: Vec<CustomSoundFile>,
    /// Set when a generated sound is saved or deleted so the front end can
    /// refresh the mixer's custom-sound map.
    pub custom_sounds_dirty: bool,
    /// True while playtesting the editor's current level, so finishing it
    /// returns to the editor instead of advancing the bundled campaign.
    pub editor_test: bool,
    /// Title picker source: `false` uses the bundled original level JSON
    /// assets, `true` uses the bundled Watabou dungeon pool.
    pub watabou: bool,
    pub total_time: f32,
    /// Level queued by the last teleporter. `None` means "next level" or the
    /// end of the game.
    pub next_level: Option<usize>,
    /// Escape was pressed during play or on the splash. The simulation pauses
    /// while this is true; Enter/Fire confirms, Escape cancels.
    pub confirm_quit: bool,
    /// `true` when confirming the splash-screen exit dialog. The front end
    /// closes the window after the confirming frame has been drawn.
    pub exit_requested: bool,
    /// Opening/return splash drawn before the main menu. Any input except Esc
    /// dismisses it; Esc asks before exiting. The front end enables this for
    /// interactive launches.
    pub splash: bool,
    /// Attract mode: the title screen is running a scripted demo. Any input
    /// cancels it and returns to the title.
    pub attract: bool,
    /// Demo heading (0 north, 1 east, 2 south, 3 west) and seconds until the
    /// next wander turn.
    attract_dir: usize,
    attract_turn: f32,
    /// Sound effects requested by this frame's simulation. The front end
    /// drains these into the audio mixer after every update.
    pub sounds: Vec<PlaySound>,
    /// Stops the "blocked" bump from retriggering every frame while the player
    /// leans on a wall.
    blocked_cd: f32,
    /// `side` from `CATACOMB.C`: small shots alternately leave from the left
    /// and right half of the player. Starts at 0 and flips on every shot.
    shot_side: u32,
}

// ---------------------------------------------------------------------------
// Deterministic-ish noise for cosmetic variation
// ---------------------------------------------------------------------------

fn rand_unit() -> f32 {
    use std::cell::Cell;
    thread_local! {
        static S: Cell<u32> = const { Cell::new(0x1234_5678) };
    }
    S.with(|s| {
        let mut x = s.get();
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        s.set(x);
        (x & 0xFFFF) as f32 / 65535.0
    })
}

/// Monster-hit cost for a charged big shot. Dragons are handled separately by
/// the 50% kill roll; stationary guns count as larger enemies.
fn big_shot_cost(kind: u8) -> f32 {
    match kind {
        0 | 1 => 1.0,
        2 | 3 | 5 | 6 | 7 => 2.5,
        _ => 1.0,
    }
}

/// Pure helper so the dragon kill chance can be tested exactly.
fn big_shot_kills_dragon(roll: f32) -> bool {
    roll < 0.5
}

// ---------------------------------------------------------------------------
// Geometry helpers (free functions so the borrow checker stays happy while
// we mutate several independent fields of `Game` in one pass).
// ---------------------------------------------------------------------------

fn blocked(level: &Level, x: f32, y: f32, r: f32) -> bool {
    for yy in [y - r, y + r] {
        for xx in [x - r, x + r] {
            if level.is_solid(xx.floor() as i32, yy.floor() as i32) {
                return true;
            }
        }
    }
    level.is_solid(x.floor() as i32, y.floor() as i32)
}

fn move_circle(level: &Level, x: f32, y: f32, r: f32, dx: f32, dy: f32) -> (f32, f32) {
    let mut nx = x + dx;
    let mut ny = y;
    if blocked(level, nx, ny, r) {
        nx = x;
    }
    ny += dy;
    if blocked(level, nx, ny, r) {
        ny = y;
    }
    (nx, ny)
}

fn los(level: &Level, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let dist = (dx * dx + dy * dy).sqrt();
    let steps = (dist * 4.0) as i32;
    for i in 1..steps.max(1) {
        let t = i as f32 / steps.max(1) as f32;
        if level.is_solid((x0 + dx * t).floor() as i32, (y0 + dy * t).floor() as i32) {
            return false;
        }
    }
    true
}

/// Cardinal unit vector for a sprite direction (0=N, 1=E, 2=S, 3=W).
fn cardinal_vec(dir: u32) -> (f32, f32) {
    match dir & 3 {
        0 => (0.0, -1.0),
        1 => (1.0, 0.0),
        2 => (0.0, 1.0),
        _ => (-1.0, 0.0),
    }
}

fn dir_from_vec(dx: f32, dy: f32) -> u32 {
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 { 1 } else { 3 }
    } else if dy < 0.0 {
        0
    } else {
        2
    }
}

fn opposite_dir(dir: u32) -> u32 {
    [2, 3, 0, 1][(dir & 3) as usize]
}

/// Signature sound for one monster. Custom artwork keeps the sound chosen in
/// the designer; original artwork and unset ids use the caller's fallback.
fn monster_sound(custom: &[CustomMonster], m: &Monster, fallback: Sfx) -> PlaySound {
    let Some(monster) = m.custom.and_then(|index| custom.get(index as usize)) else {
        return PlaySound::Builtin(fallback);
    };
    match monster.custom_sound.as_deref() {
        Some(id) => PlaySound::Custom(id.to_ascii_uppercase()),
        None => PlaySound::Builtin(Sfx::from_index(monster.sound)),
    }
}

#[derive(Clone, Copy, Debug)]
enum MonsterSoundState {
    Detect,
    Chase,
    Hit,
}

/// State sound for a custom monster. Empty slots fall back to the original
/// event sound, as requested by the designer.
fn monster_state_sound(
    custom: &[CustomMonster],
    m: &Monster,
    state: MonsterSoundState,
) -> PlaySound {
    let fallback = match state {
        MonsterSoundState::Detect => Sfx::TagMon,
        MonsterSoundState::Chase => Sfx::TagMon,
        MonsterSoundState::Hit => Sfx::TagPlayer,
    };
    let Some(monster) = m.custom.and_then(|index| custom.get(index as usize)) else {
        return PlaySound::Builtin(fallback);
    };
    let (builtin, custom_id) = match state {
        MonsterSoundState::Detect => (monster.detect_sound, monster.detect_custom_sound.as_deref()),
        MonsterSoundState::Chase => (monster.chase_sound, monster.chase_custom_sound.as_deref()),
        MonsterSoundState::Hit => (monster.hit_sound, monster.hit_custom_sound.as_deref()),
    };
    if let Some(id) = custom_id {
        PlaySound::Custom(id.to_ascii_uppercase())
    } else if let Some(sound) = builtin {
        PlaySound::Builtin(Sfx::from_index(sound))
    } else {
        PlaySound::Builtin(fallback)
    }
}

fn dir_delta(dir: u32) -> (f32, f32) {
    match dir & 3 {
        0 => (0.0, -1.0),
        1 => (1.0, 0.0),
        2 => (0.0, 1.0),
        _ => (-1.0, 0.0),
    }
}

/// Integer form of [`dir_delta`] for tile-grid searches.
fn dir_step(dir: u32) -> (i32, i32) {
    match dir & 3 {
        0 => (0, -1),
        1 => (1, 0),
        2 => (0, 1),
        _ => (-1, 0),
    }
}

/// Footprint of a custom monster after its designer severity is applied.
/// Severity 1 uses the original behaviour's size; 3 and 5 add one more tile.
pub fn monster_footprint(kind: u8, severity: u8) -> i32 {
    let severity = custom_monster::clamp_severity(severity);
    MonsterSpawn::size(kind) + ((severity as i32 - 1) / 2)
}

fn monster_radius(size: i32) -> f32 {
    (size as f32 * 0.5 - 0.05).max(0.3)
}

fn mark_footprint(occupied: &mut [bool], cx: i32, cy: i32, size: i32) {
    let half = size / 2;
    let left = cx - half;
    let top = cy - half;
    for y in top..top + size {
        for x in left..left + size {
            if x >= 0 && y >= 0 && (x as usize) < MAP_W && (y as usize) < MAP_H {
                occupied[y as usize * MAP_W + x as usize] = true;
            }
        }
    }
}

fn footprint_clear_tiles(level: &Level, occupied: &[bool], cx: i32, cy: i32, size: i32) -> usize {
    let half = size / 2;
    let left = cx - half;
    let top = cy - half;
    let mut clear = 0;
    for y in top..top + size {
        for x in left..left + size {
            if x < 0 || y < 0 || (x as usize) >= MAP_W || (y as usize) >= MAP_H {
                continue;
            }
            let idx = y as usize * MAP_W + x as usize;
            if !occupied[idx] && !Level::is_solid_tile(level.tiles[idx]) {
                clear += 1;
            }
        }
    }
    clear
}

fn footprint_clear(level: &Level, occupied: &[bool], cx: i32, cy: i32, size: i32) -> bool {
    footprint_clear_tiles(level, occupied, cx, cy, size) == (size * size) as usize
}

/// Can this monster take one whole character step? The original `walk()`
/// checks every tile along the monster's leading edge, so large creatures
/// cannot squeeze through one-tile gaps.
fn monster_can_step(level: &Level, m: &Monster, dir: u32) -> bool {
    let (dx, dy) = dir_delta(dir);
    !blocked(level, m.x + dx, m.y + dy, monster_radius(m.size))
}

fn push_dir(out: &mut Vec<u32>, dir: u32) {
    if !out.contains(&dir) {
        out.push(dir);
    }
}

/// Direction preference for one `chasethink()` step. `ramdiag` (the skeleton)
/// tries the dominant axis first; every other chaser tries the other axis
/// first. The remaining entries mirror the original's fallback search.
fn monster_step_dirs(m: &Monster, px: f32, py: f32) -> Vec<u32> {
    let dx = px - m.x;
    let dy = py - m.y;
    let mut horizontal = if dx > 0.0 {
        Some(1)
    } else if dx < 0.0 {
        Some(3)
    } else {
        None
    };
    let mut vertical = if dy > 0.0 {
        Some(2)
    } else if dy < 0.0 {
        Some(0)
    } else {
        None
    };
    if dy.abs() > dx.abs() {
        std::mem::swap(&mut horizontal, &mut vertical);
    }

    let turnaround = opposite_dir(m.dir);
    if horizontal == Some(turnaround) {
        horizontal = None;
    }
    if vertical == Some(turnaround) {
        vertical = None;
    }

    let mut out = Vec::with_capacity(6);
    let preferred = if m.kind == 1 {
        [horizontal, vertical]
    } else {
        [vertical, horizontal]
    };
    for choice in preferred {
        if let Some(dir) = choice {
            push_dir(&mut out, dir);
        }
    }
    push_dir(&mut out, m.dir & 3);
    for dir in 0..4 {
        if dir != turnaround {
            push_dir(&mut out, dir);
        }
    }
    push_dir(&mut out, turnaround);
    out
}

/// Breadth-first distance to the player's tile for one footprint size. Using
/// the monster's real radius here is what makes large creatures route around
/// gaps they could not physically squeeze through.
fn distance_field(level: &Level, tx: i32, ty: i32, radius: f32) -> Vec<i16> {
    let (x0, y0, x1, y1) = level.bounds;
    let mut dist = vec![-1i16; MAP_W * MAP_H];
    let mut passable = vec![false; MAP_W * MAP_H];
    for y in y0..=y1 {
        for x in x0..=x1 {
            passable[y as usize * MAP_W + x as usize] =
                !blocked(level, x as f32 + 0.5, y as f32 + 0.5, radius);
        }
    }
    if tx < x0 || ty < y0 || tx > x1 || ty > y1 || !passable[ty as usize * MAP_W + tx as usize] {
        return dist;
    }
    dist[ty as usize * MAP_W + tx as usize] = 0;
    let mut queue = VecDeque::with_capacity(MAP_W * MAP_H);
    queue.push_back((tx, ty));
    while let Some((x, y)) = queue.pop_front() {
        let here = dist[y as usize * MAP_W + x as usize];
        for dir in 0..4 {
            let (dx, dy) = dir_step(dir);
            let (nx, ny) = (x + dx, y + dy);
            if nx < x0 || ny < y0 || nx > x1 || ny > y1 {
                continue;
            }
            let idx = ny as usize * MAP_W + nx as usize;
            if dist[idx] >= 0 || !passable[idx] {
                continue;
            }
            dist[idx] = here + 1;
            queue.push_back((nx, ny));
        }
    }
    dist
}

/// Directions ordered by distance-to-player. The final entries are the old
/// greedy preferences, so a monster still closes in when a route is too narrow
/// for its footprint or the target tile is unreachable by BFS.
fn chase_step_dirs(
    m: &Monster,
    field: &[i16],
    px: f32,
    py: f32,
    bounds: (i32, i32, i32, i32),
) -> Vec<u32> {
    let (x0, y0, x1, y1) = bounds;
    let cx = m.x.floor() as i32;
    let cy = m.y.floor() as i32;
    let current = if cx >= x0 && cy >= y0 && cx <= x1 && cy <= y1 {
        field[cy as usize * MAP_W + cx as usize]
    } else {
        -1
    };

    let mut candidates = Vec::new();
    for dir in 0..4 {
        let (dx, dy) = dir_step(dir);
        let (nx, ny) = (cx + dx, cy + dy);
        if nx < x0 || ny < y0 || nx > x1 || ny > y1 {
            continue;
        }
        let next = field[ny as usize * MAP_W + nx as usize];
        if next < 0 || (current >= 0 && next >= current) {
            continue;
        }
        candidates.push((next, dir));
    }
    candidates.sort_by_key(|&(distance, dir)| (distance, dir != (m.dir & 3)));

    let mut out = Vec::with_capacity(8);
    for &(_, dir) in &candidates {
        push_dir(&mut out, dir);
    }
    push_dir(&mut out, m.dir & 3);
    for dir in 0..4 {
        push_dir(&mut out, dir);
    }
    for dir in monster_step_dirs(m, px, py) {
        push_dir(&mut out, dir);
    }
    out
}

/// Dormant monsters patrol their area: keep the current heading, turn every
/// second or so, and prefer a side step when the way ahead is blocked.
fn roam_step_dirs(m: &Monster) -> Vec<u32> {
    let dir = m.roam_dir & 3;
    let (first, second) =
        if (m.kind as u32 + (m.x as i32).unsigned_abs() + (m.y as i32).unsigned_abs()) & 1 == 0 {
            ((dir + 1) & 3, (dir + 3) & 3)
        } else {
            ((dir + 3) & 3, (dir + 1) & 3)
        };
    let mut out = Vec::with_capacity(8);
    push_dir(&mut out, dir);
    push_dir(&mut out, first);
    push_dir(&mut out, second);
    push_dir(&mut out, opposite_dir(dir));
    for d in 0..4 {
        push_dir(&mut out, d);
    }
    out
}

// ---------------------------------------------------------------------------
// Game
// ---------------------------------------------------------------------------

impl Game {
    pub fn new() -> Game {
        let mut g = Game {
            mode: Mode::Title,
            level_index: 0,
            level: level::load_level(0).unwrap(),
            player: Player::new(0.5, 0.5),
            monsters: Vec::new(),
            shots: Vec::new(),
            effects: Vec::new(),
            score: 0,
            best: 0,
            kills: 0,
            time: 0.0,
            cam: (0.0, 0.0),
            message: String::new(),
            message_t: 0.0,
            flash: 0.0,
            shake: 0.0,
            title_choice: 0,
            title_focus: 0,
            config_focus: ConfigRow::Paint,
            theme: PaintTheme::Catacomb,
            editor: EditorState::new(),
            custom_monsters: custom_monster::load_custom_monsters(),
            designer: MonsterDesignerState::new(),
            sound_designer: SoundDesignerState::new(),
            custom_sounds: custom_sound::load_all(),
            custom_sounds_dirty: false,
            editor_test: false,
            watabou: false,
            total_time: 0.0,
            next_level: None,
            confirm_quit: false,
            exit_requested: false,
            splash: false,
            attract: false,
            attract_dir: 0,
            attract_turn: 0.0,
            sounds: Vec::new(),
            blocked_cd: 0.0,
            shot_side: 0,
        };
        g.enter_level(0, true);
        g.mode = Mode::Title;
        g
    }

    /// Add every saved monster checked for this level source. The bundled JSON
    /// stays untouched: spawns are injected into the freshly loaded in-memory
    /// level, so edits and playtests see them without rewriting original assets.
    fn inject_source_monsters(&self, level: &mut Level, source: EditorSource, index: usize) {
        if !matches!(source, EditorSource::Original | EditorSource::Watabou) {
            return;
        }
        let eligible: Vec<(usize, &CustomMonster)> = self
            .custom_monsters
            .iter()
            .enumerate()
            .filter(|(_, m)| match source {
                EditorSource::Original => m.original,
                EditorSource::Watabou => m.watabou,
                _ => false,
            })
            .take(MAX_AUTO_KINDS)
            .collect();
        if eligible.is_empty() {
            return;
        }

        let (x0, y0, x1, y1) = level.bounds;
        let span_x = (x1 - x0 + 1).max(1) as usize;
        let span_y = (y1 - y0 + 1).max(1) as usize;
        let mut occupied = vec![false; MAP_W * MAP_H];
        let (px, py) = level.player_start;
        // Keep a small safe pocket around the player. A wider reservation used
        // to consume every large clear area on the dense original level 9, so
        // checked monsters silently failed to spawn there.
        for y in (py - 2)..=(py + 2) {
            for x in (px - 2)..=(px + 2) {
                if x >= 0 && y >= 0 && (x as usize) < MAP_W && (y as usize) < MAP_H {
                    occupied[y as usize * MAP_W + x as usize] = true;
                }
            }
        }
        for goal in &level.goals {
            mark_footprint(&mut occupied, goal.x, goal.y, 1);
        }
        for spawn in &level.monsters {
            let severity = spawn
                .custom
                .and_then(|i| self.custom_monsters.get(i as usize))
                .map(|m| m.severity)
                .unwrap_or(custom_monster::MIN_SEVERITY);
            let (cx, cy) = spawn.center();
            mark_footprint(
                &mut occupied,
                cx.floor() as i32,
                cy.floor() as i32,
                monster_footprint(spawn.kind, severity),
            );
        }

        let source_seed = match source {
            EditorSource::Original => 1u64,
            EditorSource::Watabou => 2u64,
            _ => 0u64,
        };
        let mut seed = 0x9E37_79B9_7F4A_7C15u64
            ^ index.wrapping_mul(0xBF58_476D_1CE4_E5B9) as u64
            ^ source_seed.wrapping_mul(0x94D0_49BB_1331_11EB)
            ^ eligible.len() as u64;
        let mut next_pos = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };

        let mut placed = 0;
        for (custom_index, monster) in eligible {
            let count = ((monster.severity as usize + 1) / 2)
                .min(MAX_AUTO_MONSTERS - placed)
                .max(1)
                .min(MAX_AUTO_MONSTERS - placed);
            for _ in 0..count {
                let size = monster_footprint(monster.base_kind, monster.severity);
                let mut spot = None;
                // Fast path: a few deterministic pseudo-random samples spread
                // designs around the level. Crowded original maps may have only
                // a handful of large clear footprints, so fall back to a full
                // scan instead of silently skipping the monster.
                for _ in 0..256 {
                    let tx = x0 + (next_pos() % span_x) as i32;
                    let ty = y0 + (next_pos() % span_y) as i32;
                    if footprint_clear(level, &occupied, tx, ty, size) {
                        spot = Some((tx, ty));
                        break;
                    }
                }
                if spot.is_none() {
                    let total = span_x.saturating_mul(span_y);
                    if total > 0 {
                        let start = next_pos();
                        let mut roomiest: Option<(usize, i32, i32)> = None;
                        for offset in 0..total {
                            let flat = (start + offset) % total;
                            let tx = x0 + (flat % span_x) as i32;
                            let ty = y0 + (flat / span_x) as i32;
                            if tx < 0 || ty < 0 || (tx as usize) >= MAP_W || (ty as usize) >= MAP_H
                            {
                                continue;
                            }
                            if footprint_clear(level, &occupied, tx, ty, size) {
                                spot = Some((tx, ty));
                                break;
                            }
                            // A severity 5 monster can be larger than every
                            // pocket on a dense original map. Keep the roomiest
                            // open centre so the checked design still appears
                            // instead of being silently dropped.
                            let center = ty as usize * MAP_W + tx as usize;
                            if occupied[center] || Level::is_solid_tile(level.tiles[center]) {
                                continue;
                            }
                            let clear = footprint_clear_tiles(level, &occupied, tx, ty, size);
                            if roomiest.map_or(true, |(best, _, _)| clear > best) {
                                roomiest = Some((clear, tx, ty));
                            }
                        }
                        if spot.is_none() {
                            spot = roomiest.map(|(_, tx, ty)| (tx, ty));
                        }
                    }
                }
                if let Some((tx, ty)) = spot {
                    level.monsters.push(MonsterSpawn {
                        x: tx,
                        y: ty,
                        kind: monster.base_kind,
                        centered: true,
                        custom: Some(custom_index as u8),
                    });
                    mark_footprint(&mut occupied, tx, ty, size);
                    placed += 1;
                }
            }
            if placed >= MAX_AUTO_MONSTERS {
                break;
            }
        }
    }

    /// Load a level's state without the "entering level" fanfare. Used by the
    /// menu so returning from a run leaves a clean, quiet title backdrop.
    fn load_level_state(&mut self, index: usize, reset_player: bool) {
        self.level_index = index.min(self.max_level_index());
        let mut next = if self.watabou {
            level::watabou_campaign_level(self.level_index)
        } else {
            level::load_level(self.level_index).unwrap()
        };
        let source = if self.watabou {
            EditorSource::Watabou
        } else {
            EditorSource::Original
        };
        self.inject_source_monsters(&mut next, source, self.level_index);
        self.apply_level(next, reset_player);
    }

    /// Put an owned level into the running game. The editor uses this to
    /// playtest its current grid without touching the bundled level tables.
    fn apply_level(&mut self, next: Level, reset_player: bool) {
        self.level = next;
        let (px, py) = self.level.player_start;
        if reset_player {
            self.player = Player::new(px as f32 + 0.5, py as f32 + 0.5);
        } else {
            self.player.x = px as f32 + 0.5;
            self.player.y = py as f32 + 0.5;
            self.player.power = 0.0;
            self.player.charging = false;
            self.player.bolts_left = 0;
            self.player.bolt_timer = 0.0;
        }
        self.monsters = self
            .level
            .monsters
            .iter()
            // Original level tokens mark the footprint's upper-left tile;
            // editor brushes store the sprite-centre tile. Monster positions
            // are always sprite centres.
            .map(|m| {
                let (cx, cy) = m.center();
                let custom = m
                    .custom
                    .filter(|&i| (i as usize) < self.custom_monsters.len());
                let severity = custom
                    .map(|i| self.custom_monsters[i as usize].severity)
                    .unwrap_or(custom_monster::MIN_SEVERITY);
                Monster::with_custom(m.kind, cx, cy, custom, severity)
            })
            .collect();
        self.shots.clear();
        self.effects.clear();
        self.next_level = None;
        self.cam = Self::cam_target_in(self.player.x, self.player.y, self.level.bounds);
        self.shake = 0.0;
        self.flash = 0.0;
        self.time = 0.0;
    }

    fn enter_level(&mut self, index: usize, reset_player: bool) {
        self.load_level_state(index, reset_player);
        if !self.attract {
            self.sfx(Sfx::LevelDone);
        }
        let msg = format!("ENTERING LEVEL {}", self.level_index + 1);
        self.say(msg);
    }

    /// Abandon the current run and show the title screen. The high score is
    /// kept, but the run's progress, entities and transient UI state are not.
    pub fn return_to_title(&mut self) {
        self.confirm_quit = false;
        self.exit_requested = false;
        self.splash = false;
        self.attract = false;
        self.mode = Mode::Title;
        self.config_focus = ConfigRow::Paint;
        self.editor_test = false;
        self.score = 0;
        self.kills = 0;
        self.total_time = 0.0;
        self.next_level = None;
        self.message.clear();
        self.message_t = 0.0;
        self.blocked_cd = 0.0;
        self.shot_side = 0;
        self.load_level_state(self.title_choice, true);
    }

    fn say(&mut self, s: String) {
        self.message = s;
        self.message_t = 2.6;
    }

    fn sfx(&mut self, sound: Sfx) {
        self.sounds.push(PlaySound::Builtin(sound));
    }

    const TITLE_ROWS: &'static [TitleRow] = &[
        TitleRow::Mode,
        TitleRow::Level,
        TitleRow::Config,
        TitleRow::Editor,
        TitleRow::Monster,
        TitleRow::Sound,
        TitleRow::Start,
    ];

    /// Number of selectable levels for the active mode. ORIGINAL is limited to
    /// the ten shipped `.CAT` files; WATABOU exposes the whole fetched pool.
    pub fn level_count(&self) -> usize {
        if self.watabou {
            level::watabou_level_count()
        } else {
            level::LEVEL_COUNT
        }
    }

    /// Largest valid zero-based level index for the active mode.
    pub fn max_level_index(&self) -> usize {
        self.level_count().saturating_sub(1)
    }

    /// Visible title rows for the current level source.
    pub fn title_rows(&self) -> &'static [TitleRow] {
        Self::TITLE_ROWS
    }

    pub fn title_focus_row(&self) -> TitleRow {
        self.title_rows()[self.title_focus.min(self.title_rows().len() - 1)]
    }

    fn clamp_title_focus(&mut self) {
        self.title_focus = self.title_focus.min(self.title_rows().len() - 1);
    }

    fn move_title_focus(&mut self, delta: i32) {
        let count = self.title_rows().len() as i32;
        self.title_focus = (self.title_focus as i32 + delta).rem_euclid(count) as usize;
    }

    /// Apply a left/right edge to the selected row. The mode row toggles
    /// ORIGINAL/WATABOU; the LEVEL row picks a pool entry in WATABOU mode.
    fn adjust_title_focus(&mut self, delta: i32) {
        let direction = if delta == 0 { 1 } else { delta.signum() };
        let level_changed = match self.title_focus_row() {
            TitleRow::Mode => {
                self.watabou = !self.watabou;
                self.clamp_title_focus();
                self.title_choice = self.title_choice.min(self.max_level_index());
                true
            }
            TitleRow::Level => {
                self.title_choice = (self.title_choice as i32 + direction)
                    .rem_euclid(self.level_count().max(1) as i32)
                    as usize;
                true
            }
            TitleRow::Config
            | TitleRow::Editor
            | TitleRow::Monster
            | TitleRow::Sound
            | TitleRow::Start => false,
        };
        // The title screen also acts as a live preview of the selected source.
        // Reload it so a newly checked custom monster appears as soon as the
        // player switches back to ORIGINAL, without starting a run first.
        if level_changed {
            self.load_level_state(self.title_choice, true);
        }
    }

    /// Open the configuration screen from the title menu.
    pub fn open_config(&mut self) {
        self.config_focus = ConfigRow::Paint;
        self.mode = Mode::Config;
    }

    /// Leave configuration and return to the title menu.
    pub fn close_config(&mut self) {
        self.mode = Mode::Title;
    }

    /// Open the editor on a fresh blank level. Existing bundled levels are
    /// only ever cloned into the editor's own `Level`.
    pub fn open_editor(&mut self) {
        let w = self.editor.new_width;
        let h = self.editor.new_height;
        self.editor = EditorState::new();
        self.editor.new_width = w;
        self.editor.new_height = h;
        self.editor_source_rebuild();
        self.editor_test = false;
        self.splash = false;
        self.mode = Mode::Editor;
    }

    /// Close the editor without saving. Bundled assets were never modified.
    pub fn close_editor(&mut self) {
        self.editor_test = false;
        self.mode = Mode::Title;
        self.load_level_state(self.title_choice, true);
    }

    /// Open the pixel-art monster designer from the title menu.
    pub fn open_designer(&mut self) {
        self.splash = false;
        self.mode = Mode::MonsterDesigner;
        self.designer.name_focus = true;
        self.designer.button_hover = None;
        self.designer.option_hover = None;
        self.designer.template_index = 0;
        self.designer.frame_index = 0;
        self.designer.preview_time = 0.0;
        self.designer.selected_path = None;
        self.designer.import_requested = false;
        self.designer.message = "PICK A TEMPLATE OR DRAW".to_string();
    }

    pub fn close_designer(&mut self) {
        self.mode = Mode::Title;
        self.designer.name_focus = false;
        self.designer.button_hover = None;
        self.designer.option_hover = None;
        // SAVING reloads the custom-monster pool, so rebuild the title backdrop
        // here as well. Otherwise a monster checked for the current source is
        // invisible until the player manually changes the level row.
        self.load_level_state(self.title_choice, true);
    }

    /// Open the sound generator, optionally tied to the monster currently in
    /// the pixel-art designer so SAVE can also assign the new voice.
    pub fn open_sound_designer(&mut self, from_designer: bool) {
        self.splash = false;
        self.custom_sounds = custom_sound::load_all();
        self.sound_designer = SoundDesignerState::new();
        self.sound_designer.return_to_designer = from_designer;
        if from_designer {
            self.sound_designer.target = SoundTarget::Detect;
            let monster = self.designer.monster.clone();
            self.sound_designer_sync_target_selection(&monster);
        }
        self.sound_designer_load_selection();
        self.mode = Mode::SoundDesigner;
    }

    pub fn close_sound_designer(&mut self) {
        self.mode = if self.sound_designer.return_to_designer {
            Mode::MonsterDesigner
        } else {
            Mode::Title
        };
        self.load_level_state(self.title_choice, true);
    }

    /// Number of selectable editor brushes, including custom monsters.
    pub fn brush_count(&self) -> usize {
        editor_brush_count(self.custom_monsters.len())
    }

    /// Brush at the current palette index.
    pub fn editor_brush(&self) -> EditorBrush {
        editor_brush_at(&self.custom_monsters, self.editor.brush_index).unwrap_or(EDITOR_BRUSHES[0])
    }

    /// Human-readable name for the selected brush, including custom monsters.
    pub fn brush_label(&self) -> String {
        match self.editor_brush() {
            EditorBrush::Custom { index, .. } => self
                .custom_monsters
                .get(index as usize)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "CUSTOM".to_string()),
            brush => brush.label().to_string(),
        }
    }

    /// Width/height of the level currently being edited.
    pub fn editor_dimensions(&self) -> (i32, i32) {
        let (x0, y0, x1, y1) = self.level.bounds;
        (x1 - x0 + 1, y1 - y0 + 1)
    }

    /// Reload the editor canvas from the selected source. Original and Watabou
    /// levels are read through the embedded tables and then owned by `self.level`,
    /// so any edits stay in memory until explicitly saved as a custom level.
    pub fn editor_source_rebuild(&mut self) {
        let source = self.editor.source;
        let index = self.editor.source_index;
        let result: Result<(Level, String), String> = match source {
            EditorSource::New => {
                let w = self.editor.new_width;
                let h = self.editor.new_height;
                Level::blank_level(w, h).map(|l| (l, "UNTITLED".to_string()))
            }
            EditorSource::Original => {
                level::load_level(index).map(|l| (l, format!("ORIGINAL {:02}", index + 1)))
            }
            EditorSource::Watabou => {
                let l = level::watabou_campaign_level(index);
                Ok((l, format!("WATABOU {:03}", index + 1)))
            }
            EditorSource::Custom => {
                level::load_custom_level(index).map(|l| (l, level::custom_level_name(index)))
            }
        };
        match result {
            Ok((mut next, name)) => {
                self.inject_source_monsters(&mut next, source, index);
                let (x0, y0, x1, y1) = next.bounds;
                self.editor.new_width = (x1 - x0 + 1).max(0) as usize;
                self.editor.new_height = (y1 - y0 + 1).max(0) as usize;
                self.editor.current_name = name;
                self.level = next;
                self.editor.dirty = false;
                self.editor.hover = None;
                self.editor.cam = (x0 as f32 * TILE_PX, y0 as f32 * TILE_PX);
                self.editor_clamp_cam();
            }
            Err(e) => self.say(e),
        }
    }

    /// Choose an editor source and template index. Exposed for tests and the
    /// editor's left/right controls.
    pub fn editor_select_source(&mut self, source: EditorSource, index: usize) {
        self.editor.source = source;
        let count = self.editor.source_count();
        self.editor.source_index = if count == 0 { 0 } else { index.min(count - 1) };
        self.editor_source_rebuild();
    }

    pub fn editor_select_brush(&mut self, index: usize) {
        self.editor.brush_index = index.min(self.brush_count().saturating_sub(1));
    }

    fn editor_clamp_cam(&mut self) {
        let (x0, y0, x1, y1) = self.level.bounds;
        let view_w = EDITOR_PANEL_X;
        let view_h = VIRTUAL_H - EDITOR_TOP - EDITOR_BOTTOM;
        let min_x = x0 as f32 * TILE_PX;
        let max_x = (x1 + 1) as f32 * TILE_PX;
        let min_y = y0 as f32 * TILE_PX;
        let max_y = (y1 + 1) as f32 * TILE_PX;
        self.editor.cam.0 = if max_x - min_x <= view_w {
            min_x
        } else {
            self.editor.cam.0.clamp(min_x, max_x - view_w)
        };
        self.editor.cam.1 = if max_y - min_y <= view_h {
            min_y
        } else {
            self.editor.cam.1.clamp(min_y, max_y - view_h)
        };
    }

    fn editor_hovered_tile(&mut self, input: &Input) -> Option<(i32, i32)> {
        let Some((mx, my)) = input.mouse_pos else {
            self.editor.hover = None;
            return None;
        };
        if mx < 0.0 || mx >= EDITOR_PANEL_X || my < EDITOR_TOP || my >= VIRTUAL_H - EDITOR_BOTTOM {
            self.editor.hover = None;
            return None;
        }
        let wx = mx + self.editor.cam.0;
        let wy = my - EDITOR_TOP + self.editor.cam.1;
        let tx = (wx / TILE_PX).floor() as i32;
        let ty = (wy / TILE_PX).floor() as i32;
        let (x0, y0, x1, y1) = self.level.bounds;
        if tx < x0 || ty < y0 || tx > x1 || ty > y1 {
            self.editor.hover = None;
            return None;
        }
        self.editor.hover = Some((tx, ty));
        Some((tx, ty))
    }

    fn editor_remove_monster_at(&mut self, x: i32, y: i32) {
        self.level.monsters.retain(|m| {
            let severity = m
                .custom
                .and_then(|i| self.custom_monsters.get(i as usize))
                .map(|cm| cm.severity)
                .unwrap_or(custom_monster::MIN_SEVERITY);
            let size = monster_footprint(m.kind, severity) as f32;
            let (cx, cy) = m.center();
            let (ox, oy) = (cx - size * 0.5, cy - size * 0.5);
            let (fx, fy) = (x as f32, y as f32);
            !(fx >= ox && fx < ox + size && fy >= oy && fy < oy + size)
        });
    }

    fn editor_remove_goal_at(&mut self, x: i32, y: i32) {
        self.level
            .goals
            .retain(|g| !(x >= g.x && x <= g.x + 1 && y >= g.y && y <= g.y + 1));
    }

    /// Keep a centered monster brush inside the level bounds. Unlike original
    /// tokens (upper-left tile), editor brushes store the tile the sprite is
    /// centred on, so clicks near an edge need a half-footprint margin.
    fn editor_monster_center(&self, x: i32, y: i32, kind: u8, severity: u8) -> (i32, i32) {
        let margin = monster_footprint(kind, severity) / 2;
        let (x0, y0, x1, y1) = self.level.bounds;
        let inset_x = margin.min((x1 - x0) / 2);
        let inset_y = margin.min((y1 - y0) / 2);
        (
            x.clamp(x0 + inset_x, x1 - inset_x),
            y.clamp(y0 + inset_y, y1 - inset_y),
        )
    }

    fn editor_apply_brush(&mut self, x: i32, y: i32, brush: EditorBrush) {
        if let Some(kind) = brush.monster_kind() {
            self.editor_remove_monster_at(x, y);
            let custom = brush.custom_index();
            let severity = custom
                .and_then(|i| self.custom_monsters.get(i as usize))
                .map(|m| m.severity)
                .unwrap_or(custom_monster::MIN_SEVERITY);
            let (mx, my) = self.editor_monster_center(x, y, kind, severity);
            let monster = MonsterSpawn {
                x: mx,
                y: my,
                kind,
                centered: true,
                custom,
            };
            let size = monster_footprint(kind, severity) as f32;
            let base = MonsterSpawn::size(kind) as f32;
            let extra = (size - base) * 0.5;
            let (ox, oy) = monster.origin();
            let (ox, oy) = (ox - extra, oy - extra);
            for sy in (oy.floor() as i32)..=(oy + size - 0.001).floor() as i32 {
                for sx in (ox.floor() as i32)..=(ox + size - 0.001).floor() as i32 {
                    self.level.set_tile(sx, sy, T_FLOOR);
                }
            }
            self.level.monsters.push(monster);
        } else if let Some(secret) = brush.goal() {
            self.editor_remove_goal_at(x, y);
            let tile = if secret { T_SECRET_GATE } else { T_TELEPORTER };
            self.level.set_tile(x, y, tile);
            self.level.goals.push(Goal {
                x,
                y,
                warp: None,
                secret,
            });
        } else {
            self.editor_remove_monster_at(x, y);
            self.editor_remove_goal_at(x, y);
            if brush == EditorBrush::Player {
                self.level.player_start = (x, y);
            }
            self.level.set_tile(x, y, brush.tile());
        }
        self.editor.dirty = true;
    }

    fn editor_erase(&mut self, x: i32, y: i32) {
        self.editor_remove_monster_at(x, y);
        self.editor_remove_goal_at(x, y);
        self.level.set_tile(x, y, T_FLOOR);
        self.editor.dirty = true;
    }

    /// Handle a left-button press in the settings panel. Brushes are picked
    /// from the palette; settings rows cycle and action rows activate, so the
    /// whole panel can be driven with the mouse while arrows still work.
    fn editor_click(&mut self, x: f32, y: f32) {
        if let Some(index) = editor_palette_index_at(x, y, self.brush_count()) {
            self.editor_select_brush(index);
            return;
        }
        if let Some(row) = editor_panel_row_at(x, y) {
            self.editor.focus = row;
            match row {
                EditorRow::Save => self.editor_save(),
                EditorRow::Play => self.editor_play(),
                EditorRow::Back => self.close_editor(),
                EditorRow::Source | EditorRow::Level | EditorRow::Width | EditorRow::Height => {
                    self.editor_adjust_focus(1)
                }
            }
        }
    }

    fn editor_update(&mut self, dt: f32, input: &Input) {
        self.editor.cam.0 += input.editor_pan_x * 420.0 * dt;
        self.editor.cam.1 += input.editor_pan_y * 420.0 * dt;
        self.editor_clamp_cam();
        let hover = self.editor_hovered_tile(input);
        let brush = self.editor_brush();
        if let Some((x, y)) = hover {
            if input.mouse_left {
                self.editor_apply_brush(x, y, brush);
            }
            if input.mouse_right {
                self.editor_erase(x, y);
            }
        }
    }

    // -- monster designer ----------------------------------------------------

    fn designer_paint(&mut self, x: usize, y: usize, color: i8) {
        let frame = self.designer.frame_index;
        if self.designer.monster.get_frame(frame, x, y) == color {
            return;
        }
        self.designer.monster.set_frame(frame, x, y, color);
        self.designer.name_focus = false;
        self.designer.message = if color == TRANSPARENT {
            format!("ERASED {x},{y} IN FRAME {}", frame + 1)
        } else {
            format!("COLOR {} AT {x},{y} IN FRAME {}", color + 1, frame + 1)
        };
    }

    fn designer_type_name(&mut self, input: &Input) {
        if !self.designer.name_focus {
            return;
        }
        if let Some(ch) = input.typed {
            let ch = ch.to_ascii_uppercase();
            if (ch.is_ascii_alphanumeric() || ch == ' ' || ch == '_' || ch == '-')
                && self.designer.monster.name.chars().count() < 20
            {
                self.designer.monster.name.push(ch);
            }
        }
        if input.backspace {
            self.designer.monster.name.pop();
        }
    }

    fn designer_adjust_color(&mut self, delta: i32) {
        if delta == 0 {
            return;
        }
        let index = (self.designer.color + 1).rem_euclid(17) as i32;
        let next = (index + delta).rem_euclid(17) as usize;
        self.designer.color = next as i8 - 1;
    }

    fn designer_toggle_option(&mut self, option: DesignerOption) {
        let monster = &mut self.designer.monster;
        match option {
            DesignerOption::Original => {
                monster.original = !monster.original;
                self.designer.message = if monster.original {
                    "ADDS TO ORIGINAL LEVELS".to_string()
                } else {
                    "REMOVED FROM ORIGINAL LEVELS".to_string()
                };
            }
            DesignerOption::Watabou => {
                monster.watabou = !monster.watabou;
                self.designer.message = if monster.watabou {
                    "ADDS TO WATABOU LEVELS".to_string()
                } else {
                    "REMOVED FROM WATABOU LEVELS".to_string()
                };
            }
            DesignerOption::SeverityLess
            | DesignerOption::SeverityMore
            | DesignerOption::SpeedLess
            | DesignerOption::SpeedMore => {}
        }
    }

    fn designer_adjust_speed(&mut self, delta: i16) {
        let next = self.designer.monster.frame_speed as i16 + delta;
        let next = next.clamp(
            custom_monster::MIN_FRAME_SPEED as i16,
            custom_monster::MAX_FRAME_SPEED as i16,
        ) as u8;
        self.designer.monster.frame_speed = custom_monster::clamp_frame_speed(next);
        self.designer.message = format!("ANIM SPEED {}", self.designer.monster.frame_speed);
    }

    fn designer_select_frame(&mut self, frame: usize) {
        let count = self.designer.monster.frame_count();
        self.designer.frame_index = frame.min(count - 1);
        self.designer.preview_time = 0.0;
        self.designer.name_focus = false;
        self.designer.message = format!("FRAME {} / {}", self.designer.frame_index + 1, count);
    }

    fn designer_add_frame(&mut self) {
        if self.designer.monster.add_frame() {
            self.designer.frame_index = self.designer.monster.frame_count() - 1;
            self.designer.preview_time = 0.0;
            self.designer.message = format!(
                "FRAME {} / {} ADDED",
                self.designer.frame_index + 1,
                self.designer.monster.frame_count()
            );
        } else {
            self.designer.message = format!("MAX {} FRAMES", custom_monster::MAX_FRAMES);
        }
    }

    fn designer_delete_frame(&mut self) {
        let count = self.designer.monster.frame_count();
        if count <= 1 {
            self.designer.message = "KEEP AT LEAST ONE FRAME".to_string();
            return;
        }
        let next = self
            .designer
            .monster
            .delete_frame(self.designer.frame_index);
        self.designer.frame_index = next;
        self.designer.preview_time = 0.0;
        self.designer.message = format!("FRAME REMOVED / {} LEFT", count - 1);
    }

    fn designer_adjust_severity(&mut self, delta: i16) {
        let next = self.designer.monster.severity as i16 + delta;
        let next = next.clamp(
            custom_monster::MIN_SEVERITY as i16,
            custom_monster::MAX_SEVERITY as i16,
        ) as u8;
        self.designer.monster.severity = custom_monster::clamp_severity(next);
        self.designer.message = format!(
            "SEVERITY {} / {}",
            self.designer.monster.severity,
            custom_monster::MAX_SEVERITY
        );
    }

    fn designer_save(&mut self) {
        if self.designer.monster.name.trim().is_empty() {
            self.designer.monster.name = "MONSTER".to_string();
        }
        if !self.designer.monster.any_pixels() {
            self.designer.message = "DRAW SOMETHING FIRST".to_string();
            return;
        }
        let existing = self.designer.selected_path.clone().filter(|path| {
            path.exists() && path.parent() == Some(custom_monster::monster_dir().as_path())
        });
        let result = if let Some(path) = existing.as_deref() {
            custom_monster::update_custom_monster(path, &self.designer.monster)
        } else {
            custom_monster::save_custom_monster(&self.designer.monster)
        };
        match result {
            Ok(path) => {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("MONSTER")
                    .to_string();
                let entries = custom_monster::custom_monster_entries();
                self.custom_monsters = entries.iter().map(|(_, monster)| monster.clone()).collect();
                let custom_index = entries
                    .iter()
                    .position(|(entry_path, _)| entry_path == &path)
                    .unwrap_or_else(|| self.custom_monsters.len().saturating_sub(1));
                self.designer.load_index = custom_index;
                self.designer.template_index = BUILTIN_MONSTER_COUNT + custom_index;
                self.designer.selected_path = Some(path);
                self.designer.frame_index = self
                    .designer
                    .frame_index
                    .min(self.designer.monster.frame_count() - 1);
                self.designer.name_focus = false;
                let action = if existing.is_some() {
                    "UPDATED"
                } else {
                    "SAVED"
                };
                self.designer.message = format!(
                    "{action} {stem} / {} FRAME{}",
                    self.designer.monster.frame_count(),
                    if self.designer.monster.frame_count() == 1 {
                        ""
                    } else {
                        "S"
                    }
                );
            }
            Err(e) => self.designer.message = e.to_uppercase(),
        }
    }

    fn designer_clear(&mut self) {
        let frame = self.designer.frame_index;
        for y in 0..MONSTER_GRID {
            for x in 0..MONSTER_GRID {
                self.designer.monster.set_frame(frame, x, y, TRANSPARENT);
            }
        }
        self.designer.message = format!("FRAME {} CLEARED", frame + 1);
    }

    /// Remove the saved monster currently selected in TEMPLATES. Template slots
    /// below [`BUILTIN_MONSTER_COUNT`] are the eight shipped game monsters and
    /// are deliberately refused: they exist in the executable, not as files.
    fn designer_delete(&mut self) {
        if self.designer.template_index < BUILTIN_MONSTER_COUNT {
            self.designer.message = "ORIGINAL MONSTERS CANNOT BE DELETED".to_string();
            return;
        }
        let Some(path) = self.designer.selected_path.clone() else {
            self.designer.message = "NO SAVED MONSTER SELECTED".to_string();
            return;
        };
        // Remember where this file used to sit so the next thumbnail stays in
        // the same place after the list shifts. The delete itself uses the
        // exact path, never this index.
        let entries_before = custom_monster::custom_monster_entries();
        let old_index = entries_before
            .iter()
            .position(|(entry_path, _)| entry_path == &path)
            .or_else(|| {
                self.designer
                    .template_index
                    .checked_sub(BUILTIN_MONSTER_COUNT)
            });
        match custom_monster::delete_custom_monster_path(&path) {
            Ok(name) => {
                let entries_after = custom_monster::custom_monster_entries();
                self.custom_monsters = entries_after
                    .iter()
                    .map(|(_, monster)| monster.clone())
                    .collect();
                if entries_after.is_empty() {
                    self.designer.load_index = 0;
                    self.designer.template_index = 0;
                    self.designer.selected_path = None;
                } else {
                    let next = old_index.unwrap_or(0).min(entries_after.len() - 1);
                    self.designer.load_index = next;
                    self.designer.template_index = BUILTIN_MONSTER_COUNT + next;
                    self.designer.selected_path = Some(entries_after[next].0.clone());
                }
                self.designer.frame_index = self
                    .designer
                    .frame_index
                    .min(self.designer.monster.frame_count() - 1);
                self.designer.preview_time = 0.0;
                self.designer.message = format!("DELETED {name}");
                // A deleted monster may have been auto-added to the current
                // backdrop; rebuild it without touching bundled level assets.
                self.load_level_state(self.title_choice, true);
            }
            Err(e) => self.designer.message = e.to_uppercase(),
        }
    }

    fn designer_load(&mut self) {
        if self.custom_monsters.is_empty() {
            self.designer.message = "NO SAVED MONSTERS".to_string();
            return;
        }
        let entries = custom_monster::custom_monster_entries();
        if entries.is_empty() {
            self.custom_monsters.clear();
            self.designer.message = "NO SAVED MONSTERS".to_string();
            return;
        }
        let index = self.designer.load_index % entries.len();
        let (path, loaded) = entries[index].clone();
        self.custom_monsters = entries.into_iter().map(|(_, m)| m).collect();
        self.designer.load_index = (index + 1) % self.custom_monsters.len();
        self.designer.template_index = BUILTIN_MONSTER_COUNT + index;
        self.designer.selected_path = Some(path);
        self.designer.frame_index = 0;
        self.designer.preview_time = 0.0;
        self.designer.name_focus = false;
        self.designer.message = format!(
            "LOADED {} / {} FRAME{}",
            loaded.name,
            loaded.frame_count(),
            if loaded.frame_count() == 1 { "" } else { "S" }
        );
        self.designer.monster = loaded;
    }

    /// A template click selects a monster for editing. Original game monsters
    /// are read-only templates, so clicking one copies it into a new work-in-
    /// progress monster. Saved custom monsters are loaded directly so SAVE can
    /// update the selected monster.
    fn designer_use_template(&mut self, index: usize) {
        let source = if index < BUILTIN_MONSTER_COUNT {
            custom_monster::builtin_monsters().get(index).cloned()
        } else {
            self.custom_monsters
                .get(index - BUILTIN_MONSTER_COUNT)
                .cloned()
        };
        let Some(source) = source else {
            return;
        };
        if index < BUILTIN_MONSTER_COUNT {
            let mut monster = source.clone();
            let suffix = "_COPY";
            let keep = 20usize.saturating_sub(suffix.len());
            let short_name: String = source.name.chars().take(keep).collect();
            monster.name = format!("{short_name}{suffix}");
            self.designer.monster = monster;
            self.designer.selected_path = None;
            self.designer.message = format!("COPIED {}", source.name);
        } else {
            let custom_index = index - BUILTIN_MONSTER_COUNT;
            self.designer.load_index = custom_index;
            self.designer.selected_path = custom_monster::custom_monster_path(custom_index);
            self.designer.monster = source.clone();
            self.designer.message = format!("EDITING {}", source.name);
        }
        self.designer.template_index = index;
        self.designer.frame_index = 0;
        self.designer.preview_time = 0.0;
        self.designer.name_focus = false;
    }

    fn designer_import_image(&mut self, path: &Path) {
        match custom_monster::frames_from_image(path) {
            Ok(frames) => {
                let start = self
                    .designer
                    .frame_index
                    .min(self.designer.monster.frame_count() - 1);
                let count = self.designer.monster.import_frames(start, &frames);
                self.designer.frame_index = start;
                self.designer.preview_time = 0.0;
                self.designer.name_focus = false;
                self.designer.message = format!(
                    "IMPORTED {} FRAME{} AT FRAME {}",
                    count,
                    if count == 1 { "" } else { "S" },
                    start + 1
                );
            }
            Err(e) => self.designer.message = e.to_uppercase(),
        }
    }

    // -- sound generator -----------------------------------------------------

    pub fn sound_entry_count(&self) -> usize {
        SOUND_COUNT + custom_sound::PRESETS.len() + self.custom_sounds.len()
    }

    pub fn sound_entry_label(&self, index: usize) -> String {
        let preset_base = SOUND_COUNT;
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        if index < preset_base {
            format!("ORIGINAL  {}", Sfx::from_index(index as u8).name())
        } else if index < custom_base {
            format!(
                "PRESET  {}",
                custom_sound::PRESETS[index - preset_base].name
            )
        } else {
            self.custom_sounds
                .get(index - custom_base)
                .map(|sound| format!("CUSTOM  {}", sound.title))
                .unwrap_or_else(|| "MISSING SOUND".to_string())
        }
    }

    fn selected_sound_id(&self) -> Option<String> {
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        self.custom_sounds
            .get(self.sound_designer.selection.checked_sub(custom_base)?)
            .map(|sound| sound.id.clone())
    }

    fn sound_designer_sync_target_selection(&mut self, monster: &CustomMonster) {
        let (custom_id, builtin) = match self.sound_designer.target {
            SoundTarget::Detect => (monster.detect_custom_sound.as_deref(), monster.detect_sound),
            SoundTarget::Chase => (monster.chase_custom_sound.as_deref(), monster.chase_sound),
            SoundTarget::Hit => (monster.hit_custom_sound.as_deref(), monster.hit_sound),
            SoundTarget::Signature => (monster.custom_sound.as_deref(), Some(monster.sound)),
        };
        if let Some(id) = custom_id {
            let upper = id.to_ascii_uppercase();
            if let Some(index) = self
                .custom_sounds
                .iter()
                .position(|sound| sound.id == upper)
            {
                let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
                self.sound_designer.selection = custom_base + index;
                return;
            }
        }
        if let Some(sound) = builtin {
            self.sound_designer.selection = (sound as usize).min(SOUND_COUNT - 1);
        }
    }

    /// Copy the selected row into the editable draft, including a note-list
    /// reconstruction for built-in effects.
    fn sound_designer_load_selection(&mut self) {
        let count = self.sound_entry_count().max(1);
        self.sound_designer.selection = self.sound_designer.selection.min(count - 1);
        let index = self.sound_designer.selection;
        let preset_base = SOUND_COUNT;
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        if index < preset_base {
            let sfx = Sfx::from_index(index as u8);
            if let Some((priority, samples, data)) = original_sound_for_editor(index) {
                let score = custom_sound::score_from_data(&data);
                self.sound_designer.draft = CustomSoundFile {
                    id: format!("ORIGINAL_{}", index),
                    path: PathBuf::new(),
                    title: sfx.name().to_string(),
                    priority,
                    samples,
                    score,
                    data,
                };
            }
            self.sound_designer.message =
                "ORIGINAL SELECTED - EDIT THE SCORE, THEN SAVE AS NEW".to_string();
        } else if index < custom_base {
            let preset = custom_sound::PRESETS[index - preset_base];
            self.sound_designer.preset = index - preset_base;
            let score = custom_sound::preset_score(
                &preset,
                self.sound_designer.pitch,
                self.sound_designer.length,
            );
            self.sound_designer.draft = CustomSoundFile {
                id: preset.name.to_string(),
                path: PathBuf::new(),
                title: preset.name.to_string(),
                priority: preset.priority,
                samples: preset.samples,
                score,
                data: custom_sound::compile_score(&custom_sound::preset_score(
                    &preset,
                    self.sound_designer.pitch,
                    self.sound_designer.length,
                ))
                .unwrap_or_default(),
            };
            self.sound_designer.message = "PRESET SELECTED - PREVIEW, TWEAK, OR SAVE".to_string();
        } else if let Some(sound) = self.custom_sounds.get(index - custom_base).cloned() {
            let score = if sound.score.is_empty() {
                custom_sound::score_from_data(&sound.data)
            } else {
                sound.score.clone()
            };
            self.sound_designer.draft = sound;
            self.sound_designer.draft.score = score;
            self.sound_designer.message = "SAVED SOUND LOADED".to_string();
        }
    }

    fn sound_designer_compile(&mut self) -> Result<(), String> {
        let score = self.sound_designer.draft.score.clone();
        let data = custom_sound::compile_score(&score)?;
        self.sound_designer.draft.data = data;
        Ok(())
    }

    fn sound_designer_type(&mut self, input: &Input) {
        let Some(ch) = input.typed else {
            if input.backspace {
                match self.sound_designer.field {
                    SoundField::Name => {
                        self.sound_designer.draft.title.pop();
                    }
                    SoundField::Score => {
                        self.sound_designer.draft.score.pop();
                    }
                    _ => {}
                }
                let _ = self.sound_designer_compile();
            }
            return;
        };
        let ch = ch.to_ascii_uppercase();
        match self.sound_designer.field {
            SoundField::Name => {
                if (ch.is_ascii_alphanumeric() || ch == ' ' || ch == '_' || ch == '-')
                    && self.sound_designer.draft.title.len() < 24
                {
                    self.sound_designer.draft.title.push(ch);
                }
            }
            SoundField::Score => {
                if ("ABCDEFG#-R,: 0123456789".contains(ch))
                    && self.sound_designer.draft.score.len() < 160
                {
                    self.sound_designer.draft.score.push(ch);
                }
                match self.sound_designer_compile() {
                    Ok(()) => self.sound_designer.message = "SCORE OK".to_string(),
                    Err(err) => self.sound_designer.message = err.to_uppercase(),
                }
            }
            _ => {}
        }
    }

    fn sound_designer_adjust(&mut self, delta: i16) {
        match self.sound_designer.field {
            SoundField::Priority => {
                let next = self.sound_designer.draft.priority as i16 + delta * 8;
                self.sound_designer.draft.priority = next.clamp(0, 255) as u8;
                self.sound_designer.message =
                    format!("PRIORITY {}", self.sound_designer.draft.priority);
            }
            SoundField::Samples => {
                let next = self.sound_designer.draft.samples as i16 + delta;
                self.sound_designer.draft.samples = next.clamp(
                    custom_sound::MIN_SAMPLES as i16,
                    custom_sound::MAX_SAMPLES as i16,
                ) as u8;
                self.sound_designer.message = format!("TICK {}", self.sound_designer.draft.samples);
            }
            _ => {}
        }
    }

    fn sound_designer_apply_preset(&mut self) {
        let preset = custom_sound::PRESETS[self
            .sound_designer
            .preset
            .min(custom_sound::PRESETS.len().saturating_sub(1))];
        let score = custom_sound::preset_score(
            &preset,
            self.sound_designer.pitch,
            self.sound_designer.length,
        );
        self.sound_designer.draft.title = preset.name.to_string();
        self.sound_designer.draft.priority = preset.priority;
        self.sound_designer.draft.samples = preset.samples;
        self.sound_designer.draft.score = score;
        match self.sound_designer_compile() {
            Ok(()) => {
                self.sound_designer.message = format!("{} READY - PREVIEW OR TWEAK", preset.name);
            }
            Err(err) => self.sound_designer.message = err.to_uppercase(),
        }
    }

    fn sound_designer_move(&mut self, delta: i32) {
        let count = self.sound_entry_count();
        if count == 0 {
            return;
        }
        self.sound_designer.selection =
            (self.sound_designer.selection as i32 + delta).rem_euclid(count as i32) as usize;
        self.sound_designer_load_selection();
    }

    fn sound_designer_preview(&mut self) {
        let sound = &self.sound_designer.draft;
        self.sounds.push(PlaySound::Raw {
            priority: sound.priority,
            samples: sound.samples,
            data: sound.data.clone(),
        });
        self.sound_designer.message = "PREVIEWING DRAFT".to_string();
    }

    fn sound_designer_import_audio(&mut self, path: &Path) {
        match custom_sound::import_audio_file(path) {
            Ok(mut sound) => {
                if sound.title.trim().is_empty() {
                    sound.title = "IMPORTED".to_string();
                }
                self.sound_designer.draft = sound;
                self.sound_designer.field = SoundField::Score;
                self.sound_designer.message = "IMPORTED MP3 - PREVIEW, TWEAK, OR SAVE".to_string();
            }
            Err(err) => self.sound_designer.message = err.to_uppercase(),
        }
    }

    fn sound_designer_preview_selection(&mut self) {
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        if self.sound_designer.selection < SOUND_COUNT {
            self.sounds.push(PlaySound::Builtin(Sfx::from_index(
                self.sound_designer.selection as u8,
            )));
        } else if self.sound_designer.selection < custom_base {
            self.sound_designer_preview();
        } else if let Some(id) = self.selected_sound_id() {
            self.sounds.push(PlaySound::Custom(id));
        }
    }

    fn sound_designer_assign(&mut self, id: Option<String>, builtin: u8) {
        if !self.sound_designer.return_to_designer {
            self.sound_designer.message =
                "OPEN FROM MONSTER DESIGNER TO ASSIGN A VOICE".to_string();
            return;
        }
        let target = self.sound_designer.target;
        let monster = &mut self.designer.monster;
        match (target, id) {
            (SoundTarget::Signature, Some(id)) => {
                monster.custom_sound = Some(id.clone());
                self.sound_designer.message = format!("ASSIGNED {id} TO SIGNATURE");
            }
            (SoundTarget::Signature, None) => {
                monster.custom_sound = None;
                monster.sound = builtin;
                self.sound_designer.message =
                    format!("ASSIGNED {} TO SIGNATURE", Sfx::from_index(builtin).name());
            }
            (SoundTarget::Detect, Some(id)) => {
                monster.detect_custom_sound = Some(id.clone());
                monster.detect_sound = None;
                self.sound_designer.message = format!("ASSIGNED {id} TO DETECT");
            }
            (SoundTarget::Detect, None) => {
                monster.detect_custom_sound = None;
                monster.detect_sound = Some(builtin);
                self.sound_designer.message =
                    format!("ASSIGNED {} TO DETECT", Sfx::from_index(builtin).name());
            }
            (SoundTarget::Chase, Some(id)) => {
                monster.chase_custom_sound = Some(id.clone());
                monster.chase_sound = None;
                self.sound_designer.message = format!("ASSIGNED {id} TO CHASE");
            }
            (SoundTarget::Chase, None) => {
                monster.chase_custom_sound = None;
                monster.chase_sound = Some(builtin);
                self.sound_designer.message =
                    format!("ASSIGNED {} TO CHASE", Sfx::from_index(builtin).name());
            }
            (SoundTarget::Hit, Some(id)) => {
                monster.hit_custom_sound = Some(id.clone());
                monster.hit_sound = None;
                self.sound_designer.message = format!("ASSIGNED {id} TO HIT");
            }
            (SoundTarget::Hit, None) => {
                monster.hit_custom_sound = None;
                monster.hit_sound = Some(builtin);
                self.sound_designer.message =
                    format!("ASSIGNED {} TO HIT", Sfx::from_index(builtin).name());
            }
        }
    }

    fn sound_designer_assign_selected(&mut self) {
        let index = self.sound_designer.selection;
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        if index < SOUND_COUNT {
            let builtin = index as u8;
            self.sound_designer_assign(None, builtin);
        } else if index < custom_base {
            self.sound_designer.message = "SAVE PRESET AS A CUSTOM SOUND FIRST".to_string();
        } else if let Some(id) = self.selected_sound_id() {
            self.sound_designer_assign(Some(id), self.designer.monster.sound);
        }
    }

    fn sound_designer_save(&mut self) {
        if let Err(err) = self.sound_designer_compile() {
            self.sound_designer.message = err.to_uppercase();
            return;
        }
        if self.sound_designer.draft.title.trim().is_empty() {
            self.sound_designer.draft.title = "SOUND".to_string();
        }
        let draft = self.sound_designer.draft.clone();
        let mut to_save = draft.clone();
        to_save.id = custom_sound::clean_id(&draft.title);
        to_save.path = PathBuf::new();
        match custom_sound::save_custom_sound(&to_save) {
            Ok(saved) => {
                self.custom_sounds = custom_sound::load_all();
                self.custom_sounds_dirty = true;
                let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
                self.sound_designer.selection = custom_base
                    + self
                        .custom_sounds
                        .iter()
                        .position(|sound| sound.id == saved.id)
                        .unwrap_or(0);
                self.sound_designer.draft = saved.clone();
                self.sound_designer.message = format!("SAVED {}", saved.id);
                if self.sound_designer.return_to_designer {
                    self.sound_designer_assign(Some(saved.id), self.designer.monster.sound);
                }
            }
            Err(err) => self.sound_designer.message = err.to_uppercase(),
        }
    }

    fn sound_designer_delete(&mut self) {
        let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
        let Some(index) = self.sound_designer.selection.checked_sub(custom_base) else {
            self.sound_designer.message = "ONLY SAVED CUSTOM SOUNDS CAN BE DELETED".to_string();
            return;
        };
        let Some(sound) = self.custom_sounds.get(index).cloned() else {
            self.sound_designer.message = "NO SAVED SOUND SELECTED".to_string();
            return;
        };
        match custom_sound::delete_custom_sound_path(&sound.path) {
            Ok(title) => {
                if self.sound_designer.return_to_designer {
                    let monster = &mut self.designer.monster;
                    if monster.custom_sound.as_deref() == Some(sound.id.as_str()) {
                        monster.custom_sound = None;
                    }
                    if monster.detect_custom_sound.as_deref() == Some(sound.id.as_str()) {
                        monster.detect_custom_sound = None;
                    }
                    if monster.chase_custom_sound.as_deref() == Some(sound.id.as_str()) {
                        monster.chase_custom_sound = None;
                    }
                    if monster.hit_custom_sound.as_deref() == Some(sound.id.as_str()) {
                        monster.hit_custom_sound = None;
                    }
                }
                self.custom_sounds = custom_sound::load_all();
                self.custom_sounds_dirty = true;
                let custom_base = SOUND_COUNT + custom_sound::PRESETS.len();
                self.sound_designer.selection = if self.custom_sounds.is_empty() {
                    Sfx::TagMon as usize
                } else {
                    custom_base + index.min(self.custom_sounds.len().saturating_sub(1))
                };
                self.sound_designer_load_selection();
                self.sound_designer.message = format!("DELETED {title}");
            }
            Err(err) => self.sound_designer.message = err.to_uppercase(),
        }
    }

    fn sound_designer_update(&mut self, input: &Input) {
        if let Some(path) = &input.dropped_file {
            self.sound_designer_import_audio(path);
        }
        if input.menu_up {
            self.sound_designer_move(-1);
        }
        if input.menu_down {
            self.sound_designer_move(1);
        }
        self.sound_designer_type(input);
        if input.menu_delta < 0 {
            self.sound_designer_adjust(-1);
        }
        if input.menu_delta > 0 {
            self.sound_designer_adjust(1);
        }
        if input.start_pressed {
            self.sound_designer_save();
            return;
        }
        let Some((x, y)) = input.mouse_pos else {
            self.sound_designer.hover = None;
            self.sound_designer.hover_row = None;
            return;
        };
        let count = self.sound_entry_count();
        self.sound_designer.hover = sound_control_at(x, y);
        self.sound_designer.hover_row = sound_row_at(x, y, self.sound_designer.selection, count);
        if !input.mouse_pressed || !input.mouse_left {
            return;
        }
        if let Some(row) = sound_row_at(x, y, self.sound_designer.selection, count) {
            self.sound_designer.selection = row;
            self.sound_designer_load_selection();
            self.sound_designer_preview_selection();
            return;
        }
        let Some(action) = sound_control_at(x, y) else {
            return;
        };
        match action {
            SoundAction::Name => self.sound_designer.field = SoundField::Name,
            SoundAction::Score => self.sound_designer.field = SoundField::Score,
            SoundAction::PriorityLess => {
                self.sound_designer.field = SoundField::Priority;
                self.sound_designer_adjust(-1);
            }
            SoundAction::PriorityMore => {
                self.sound_designer.field = SoundField::Priority;
                self.sound_designer_adjust(1);
            }
            SoundAction::SamplesLess => {
                self.sound_designer.field = SoundField::Samples;
                self.sound_designer_adjust(-1);
            }
            SoundAction::SamplesMore => {
                self.sound_designer.field = SoundField::Samples;
                self.sound_designer_adjust(1);
            }
            SoundAction::PresetLess => {
                let count = custom_sound::PRESETS.len().max(1);
                self.sound_designer.preset = (self.sound_designer.preset + count - 1) % count;
                self.sound_designer.message = "PRESET SELECTED - APPLY TO BUILD IT".to_string();
            }
            SoundAction::PresetMore => {
                let count = custom_sound::PRESETS.len().max(1);
                self.sound_designer.preset = (self.sound_designer.preset + 1) % count;
                self.sound_designer.message = "PRESET SELECTED - APPLY TO BUILD IT".to_string();
            }
            SoundAction::ApplyPreset => self.sound_designer_apply_preset(),
            SoundAction::PitchLess => {
                self.sound_designer.pitch = self.sound_designer.pitch.saturating_sub(1).max(-12);
                self.sound_designer_apply_preset();
            }
            SoundAction::PitchMore => {
                self.sound_designer.pitch = (self.sound_designer.pitch + 1).min(12);
                self.sound_designer_apply_preset();
            }
            SoundAction::LengthLess => {
                self.sound_designer.length = self.sound_designer.length.saturating_sub(1).max(1);
                self.sound_designer_apply_preset();
            }
            SoundAction::LengthMore => {
                self.sound_designer.length = (self.sound_designer.length + 1).min(8);
                self.sound_designer_apply_preset();
            }
            SoundAction::Target => {
                self.sound_designer.target = self.sound_designer.target.next();
                if self.sound_designer.return_to_designer {
                    let monster = self.designer.monster.clone();
                    self.sound_designer_sync_target_selection(&monster);
                    self.sound_designer_load_selection();
                }
                self.sound_designer.message =
                    format!("ASSIGN TARGET: {}", self.sound_designer.target.name());
            }
            SoundAction::Preview => self.sound_designer_preview(),
            SoundAction::Import => {
                self.sound_designer.import_requested = true;
                self.sound_designer.message = "CHOOSE AN MP3 FILE".to_string();
            }
            SoundAction::Save => self.sound_designer_save(),
            SoundAction::Assign => self.sound_designer_assign_selected(),
            SoundAction::Delete => self.sound_designer_delete(),
            SoundAction::Back => self.close_sound_designer(),
        }
    }

    fn designer_activate(&mut self, action: DesignerAction) {
        match action {
            DesignerAction::Name => {
                self.designer.name_focus = true;
                self.designer.message = "TYPE A NAME / ENTER SAVES".to_string();
            }
            DesignerAction::Base => {
                let kind = (self.designer.monster.base_kind as u32 + 1) % 8;
                self.designer.monster.base_kind = kind as u8;
                self.designer.message = format!("BEHAVIOR {}", monster_behavior_name(kind as u8));
            }
            DesignerAction::Sound => self.open_sound_designer(true),
            DesignerAction::FrameAdd => self.designer_add_frame(),
            DesignerAction::FrameDel => self.designer_delete_frame(),
            DesignerAction::Save => self.designer_save(),
            DesignerAction::Clear => self.designer_clear(),
            DesignerAction::Delete => self.designer_delete(),
            DesignerAction::Load => self.designer_load(),
            DesignerAction::Image => {
                self.designer.import_requested = true;
                self.designer.message = "CHOOSE AN IMAGE FILE".to_string();
            }
            DesignerAction::Back => self.close_designer(),
        }
    }

    /// Advance only the designer's preview clock; the real simulation advances
    /// each monster's own frame clock in `update_monsters`.
    fn designer_tick(&mut self, dt: f32) {
        self.designer.preview_time += dt;
    }

    fn designer_update(&mut self, input: &Input) {
        if let Some(path) = &input.dropped_file {
            self.designer_import_image(path);
        }
        // Keyboard shortcuts mirror the on-screen buttons; the name box owns
        // printable characters while it is focused.
        if input.menu_delta != 0 {
            self.designer_adjust_color(input.menu_delta);
        }
        if input.menu_up {
            self.designer_adjust_color(-(DESIGNER_PALETTE_COLS as i32));
        }
        if input.menu_down {
            self.designer_adjust_color(DESIGNER_PALETTE_COLS as i32);
        }
        self.designer_type_name(input);
        if input.start_pressed {
            self.designer_save();
        }

        let Some((x, y)) = input.mouse_pos else {
            self.designer.hover = None;
            self.designer.button_hover = None;
            self.designer.option_hover = None;
            return;
        };
        self.designer.button_hover =
            designer_action_at(x, y).or_else(|| designer_frame_action_at(x, y));
        self.designer.option_hover = designer_option_at(x, y);
        if let Some((px, py)) = designer_canvas_at(x, y) {
            self.designer.hover = Some((px, py));
            if input.mouse_left {
                self.designer_paint(px, py, self.designer.color);
            }
            if input.mouse_right {
                self.designer_paint(px, py, TRANSPARENT);
            }
            return;
        }
        self.designer.hover = None;
        if input.mouse_pressed && input.mouse_left {
            let frame_count = self.designer.monster.frame_count();
            if let Some(frame) = designer_frame_thumb_at(x, y, frame_count) {
                self.designer_select_frame(frame);
                return;
            }
            if let Some(action) = designer_frame_action_at(x, y) {
                self.designer_activate(action);
                return;
            }
            if let Some(option) = designer_option_at(x, y) {
                match option {
                    DesignerOption::Original | DesignerOption::Watabou => {
                        self.designer_toggle_option(option);
                    }
                    DesignerOption::SeverityLess => self.designer_adjust_severity(-1),
                    DesignerOption::SeverityMore => self.designer_adjust_severity(1),
                    DesignerOption::SpeedLess => self.designer_adjust_speed(-1),
                    DesignerOption::SpeedMore => self.designer_adjust_speed(1),
                }
                return;
            }
            if let Some(color) = designer_palette_at(x, y) {
                self.designer.color = color;
                self.designer.name_focus = false;
                self.designer.message = if color == TRANSPARENT {
                    "ERASER SELECTED".to_string()
                } else {
                    format!("COLOR {} SELECTED", color + 1)
                };
                return;
            }
            let template_count = designer_template_count(self.custom_monsters.len());
            if let Some(index) = designer_template_at(x, y, template_count) {
                self.designer_use_template(index);
                return;
            }
            if let Some(action) = designer_action_at(x, y) {
                self.designer_activate(action);
            }
        }
    }

    fn editor_move_focus(&mut self, delta: i32) {
        self.editor.move_focus(delta);
    }

    fn editor_adjust_focus(&mut self, delta: i32) {
        let direction = if delta == 0 { 1 } else { delta.signum() };
        match self.editor.focused_row() {
            EditorRow::Source => {
                const SOURCES: [EditorSource; 4] = [
                    EditorSource::New,
                    EditorSource::Original,
                    EditorSource::Watabou,
                    EditorSource::Custom,
                ];
                let current = SOURCES
                    .iter()
                    .position(|s| *s == self.editor.source)
                    .unwrap_or(0) as i32;
                let next = (current + direction).rem_euclid(SOURCES.len() as i32) as usize;
                self.editor_select_source(SOURCES[next], 0);
            }
            EditorRow::Level => {
                let count = self.editor.source_count();
                if count > 0 {
                    self.editor.source_index = (self.editor.source_index as i32 + direction)
                        .rem_euclid(count as i32)
                        as usize;
                    self.editor_source_rebuild();
                }
            }
            EditorRow::Width => {
                if self.editor.source == EditorSource::New {
                    self.editor.new_width =
                        EditorState::stepped_size(self.editor.new_width, direction);
                    self.editor_source_rebuild();
                }
            }
            EditorRow::Height => {
                if self.editor.source == EditorSource::New {
                    self.editor.new_height =
                        EditorState::stepped_size(self.editor.new_height, direction);
                    self.editor_source_rebuild();
                }
            }
            EditorRow::Save | EditorRow::Play | EditorRow::Back => {}
        }
    }

    fn editor_activate_focus(&mut self) {
        match self.editor.focused_row() {
            EditorRow::Save => self.editor_save(),
            EditorRow::Play => self.editor_play(),
            EditorRow::Back => self.close_editor(),
            _ => self.editor_adjust_focus(1),
        }
    }

    fn editor_save(&mut self) {
        let name = if self.editor.current_name == "UNTITLED" {
            format!("EDIT{:02}", level::custom_level_count() + 1)
        } else {
            self.editor.current_name.clone()
        };
        match level::save_custom_level(&name, &self.level) {
            Ok(path) => {
                let files = level::custom_level_files();
                let index = files
                    .iter()
                    .position(|p| p == &path)
                    .unwrap_or_else(|| files.len().saturating_sub(1));
                self.editor.source = EditorSource::Custom;
                self.editor.source_index = index;
                self.editor.current_name = level::custom_level_name(index);
                self.editor.dirty = false;
                let file = path.file_name().and_then(|s| s.to_str()).unwrap_or("level");
                self.say(format!("SAVED {file}"));
            }
            Err(e) => self.say(e),
        }
    }

    fn editor_play(&mut self) {
        let next = self.level.clone();
        self.editor_test = true;
        self.splash = false;
        self.score = 0;
        self.kills = 0;
        self.total_time = 0.0;
        self.next_level = None;
        self.apply_level(next, true);
        self.mode = Mode::Playing;
        self.say("TESTING LEVEL - ESC TO RETURN".to_string());
    }

    pub fn set_theme(&mut self, theme: PaintTheme) {
        self.theme = theme;
    }

    pub fn toggle_theme(&mut self) {
        self.theme = match self.theme {
            PaintTheme::Catacomb => PaintTheme::Forest,
            PaintTheme::Forest => PaintTheme::Catacomb,
        };
    }

    fn move_config_focus(&mut self, delta: i32) {
        self.config_focus = match self.config_focus {
            ConfigRow::Paint if delta > 0 => ConfigRow::Back,
            ConfigRow::Back if delta < 0 => ConfigRow::Paint,
            // Up/down on a single row wraps; the two rows stay adjacent.
            other => other,
        };
    }

    /// Left/right on the paint row toggles the theme; on BACK it returns.
    fn adjust_config_focus(&mut self, delta: i32) {
        let _ = delta;
        match self.config_focus {
            ConfigRow::Paint => self.toggle_theme(),
            ConfigRow::Back => self.close_config(),
        }
    }

    pub fn start_new_game(&mut self, level: usize) {
        self.splash = false;
        self.exit_requested = false;
        self.score = 0;
        self.kills = 0;
        self.total_time = 0.0;
        self.next_level = None;
        self.enter_level(level.min(self.max_level_index()), true);
        self.mode = Mode::Playing;
    }

    /// Start the title-screen demo: a fresh game on a showcase level driven by
    /// [`Game::attract_input`] instead of the keyboard.
    pub fn start_attract(&mut self) {
        let pick = (rand_unit() * 4.0) as usize;
        self.attract = true;
        self.attract_dir = (rand_unit() * 4.0) as usize % 4;
        self.attract_turn = 0.8;
        self.start_new_game(pick.min(self.max_level_index()));
    }

    /// Leave the demo and show the title again.
    pub fn stop_attract(&mut self) {
        if !self.attract {
            return;
        }
        self.attract = false;
        self.mode = Mode::Title;
        self.score = 0;
        self.total_time = 0.0;
        self.shots.clear();
        self.effects.clear();
    }

    /// Scripted demo controller: walk one direction until the way is blocked
    /// or the wander timer expires, then turn. It also charges shots and
    /// patches up when hurt.
    fn attract_input(&mut self, dt: f32) -> Input {
        self.attract_turn -= dt;
        let dirs = [(0.0f32, -1.0f32), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
        let (dx, dy) = dirs[self.attract_dir];
        let wall_ahead = self.level.is_solid(
            (self.player.x + dx * 0.8).floor() as i32,
            (self.player.y + dy * 0.8).floor() as i32,
        );
        if wall_ahead || self.attract_turn <= 0.0 {
            // Always turn on a blocked path; otherwise alternate so the demo
            // does not circle the same room forever.
            let clockwise = wall_ahead || ((self.time * 0.7) as u32).is_multiple_of(2);
            self.attract_dir = if clockwise {
                (self.attract_dir + 1) % 4
            } else {
                (self.attract_dir + 3) % 4
            };
            self.attract_turn = 0.7 + (self.time * 3.7).sin().abs() * 1.1;
        }
        let cycle = (self.time * 60.0) as u32;
        Input {
            up: self.attract_dir == 0,
            down: self.attract_dir == 2,
            left: self.attract_dir == 3,
            right: self.attract_dir == 1,
            strafe: false,
            fire: (cycle % 110) < 62,
            potion: self.player.body < BODY_MAX * 0.45
                && self.player.potions > 0
                && cycle % 40 == 0,
            bolt: cycle % 900 == 600 && self.player.bolts > 0,
            nuke: false,
            fire_pressed: self.mode != Mode::Playing,
            start_pressed: false,
            menu_up: false,
            menu_down: false,
            menu_toggle: false,
            menu_delta: 0,
            escape_pressed: false,
            mouse_pos: None,
            mouse_left: false,
            mouse_right: false,
            mouse_pressed: false,
            typed: None,
            backspace: false,
            dropped_file: None,
            editor_pan_x: 0.0,
            editor_pan_y: 0.0,
        }
    }

    /// Tile the player is standing on.
    #[cfg(test)]
    pub fn player_tile(&self) -> (i32, i32) {
        (self.player.x.floor() as i32, self.player.y.floor() as i32)
    }

    // -- main update --------------------------------------------------------

    pub fn update(&mut self, dt: f32, input: &Input) {
        let dt = dt.clamp(0.0, 0.05);
        self.sounds.clear();

        // A confirmation is modal: handle it before the splash/title input so
        // the same Enter that confirms cannot also dismiss the splash underneath.
        if self.confirm_quit {
            if self.splash {
                self.time += dt;
            }
            if input.escape_pressed {
                self.confirm_quit = false;
            } else if input.start_pressed || input.fire_pressed {
                if self.splash || self.mode == Mode::Title {
                    // The front end closes the window after this frame so the
                    // confirmation is actually seen before the game exits.
                    self.exit_requested = true;
                } else {
                    self.return_to_title();
                }
            }
            return;
        }

        // The splash waits for the next key or click, except Esc, which asks
        // before closing the game. Swallow the dismissing input so it does not
        // also start a game or change a setting.
        let no_input = Input::default();
        let mut splash_frame = false;
        let input = if self.splash {
            splash_frame = true;
            self.time += dt;
            if input.escape_pressed && !self.attract {
                self.confirm_quit = true;
                return;
            }
            if input.any_pressed() {
                self.splash = false;
                &no_input
            } else {
                return;
            }
        } else {
            input
        };

        // Configuration returns to the menu, the main menu returns to the
        // splash, and a run asks whether to abandon it.
        if input.escape_pressed && !self.attract {
            match self.mode {
                Mode::Config => self.close_config(),
                Mode::Editor => self.close_editor(),
                Mode::MonsterDesigner => self.close_designer(),
                Mode::SoundDesigner => self.close_sound_designer(),
                Mode::Playing | Mode::LevelComplete | Mode::Dead if self.editor_test => {
                    self.editor_test = false;
                    self.mode = Mode::Editor;
                    self.editor_clamp_cam();
                }
                Mode::Title => self.splash = true,
                _ => self.confirm_quit = true,
            }
            return;
        }

        if !splash_frame {
            self.time += dt;
        }
        self.flash = (self.flash - dt * 3.0).max(0.0);
        self.shake = (self.shake - dt * 2.5).max(0.0);
        if self.message_t > 0.0 {
            self.message_t -= dt;
        }

        let auto;
        let input = if self.attract {
            auto = self.attract_input(dt);
            &auto
        } else {
            input
        };

        match self.mode {
            Mode::Title => {
                if input.menu_up {
                    self.move_title_focus(-1);
                }
                if input.menu_down {
                    self.move_title_focus(1);
                }
                if input.menu_delta != 0 || input.menu_toggle {
                    self.adjust_title_focus(input.menu_delta);
                }
                if input.fire_pressed || input.start_pressed {
                    match self.title_focus_row() {
                        TitleRow::Config => self.open_config(),
                        TitleRow::Editor => self.open_editor(),
                        TitleRow::Monster => self.open_designer(),
                        TitleRow::Sound => self.open_sound_designer(false),
                        _ => {
                            let lv = self.title_choice;
                            self.start_new_game(lv);
                        }
                    }
                }
            }
            Mode::Config => {
                if input.menu_up {
                    self.move_config_focus(-1);
                }
                if input.menu_down {
                    self.move_config_focus(1);
                }
                if input.menu_delta != 0 || input.menu_toggle {
                    self.adjust_config_focus(input.menu_delta);
                }
                if input.fire_pressed || input.start_pressed {
                    match self.config_focus {
                        ConfigRow::Paint => self.toggle_theme(),
                        ConfigRow::Back => self.close_config(),
                    }
                }
            }
            Mode::Editor => {
                if input.menu_up {
                    self.editor_move_focus(-1);
                }
                if input.menu_down {
                    self.editor_move_focus(1);
                }
                if input.menu_delta != 0 || input.menu_toggle {
                    self.editor_adjust_focus(input.menu_delta);
                }
                // Mouse clicks paint/erase or use the panel; Fire/Enter
                // activates the focused row without double-triggering on a
                // mouse-down.
                if input.mouse_pressed && input.mouse_left {
                    if let Some((x, y)) = input.mouse_pos {
                        self.editor_click(x, y);
                    }
                }
                if input.start_pressed
                    || (input.fire_pressed && !input.mouse_left && !input.mouse_right)
                {
                    self.editor_activate_focus();
                }
                self.editor_update(dt, input);
            }
            Mode::MonsterDesigner => {
                self.designer_tick(dt);
                self.designer_update(input);
            }
            Mode::SoundDesigner => self.sound_designer_update(input),
            Mode::Playing => {
                self.total_time += dt;
                self.update_player(dt, input);
                self.update_monsters(dt);
                self.update_shots(dt);
                self.update_effects(dt);
                self.check_pickups();
                self.check_goal();
            }
            Mode::LevelComplete => {
                self.update_effects(dt);
                if self.editor_test {
                    if input.fire_pressed || input.start_pressed {
                        self.editor_test = false;
                        self.mode = Mode::Editor;
                    }
                    return;
                }
                if input.fire_pressed || input.start_pressed {
                    if let Some(next) = self.next_level.take() {
                        self.enter_level(next, false);
                        self.mode = Mode::Playing;
                    } else if self.level_index + 1 >= self.level_count() {
                        if !self.attract {
                            self.best = self.best.max(self.score);
                        }
                        self.mode = Mode::Victory;
                    } else {
                        self.enter_level(self.level_index + 1, false);
                        self.mode = Mode::Playing;
                    }
                }
            }
            Mode::Dead => {
                self.update_effects(dt);
                if self.editor_test {
                    if input.fire_pressed || input.start_pressed {
                        self.editor_test = false;
                        self.mode = Mode::Editor;
                    }
                    return;
                }
                if input.fire_pressed || input.start_pressed {
                    if !self.attract {
                        self.best = self.best.max(self.score);
                    }
                    self.score = 0;
                    self.mode = Mode::Title;
                }
            }
            Mode::Victory => {
                if input.fire_pressed || input.start_pressed {
                    if !self.attract {
                        self.best = self.best.max(self.score);
                    }
                    self.score = 0;
                    self.mode = Mode::Title;
                }
            }
        }

        // A demo that died or finished rolls a fresh showcase level instead of
        // dropping back to the title screen.
        if self.attract && self.mode == Mode::Title {
            self.start_attract();
        }
    }

    /// Do we overlap the body of a living monster? Used for player movement
    /// blocking; monsters themselves use the same idea against walls.
    fn player_overlaps_monster(&self, x: f32, y: f32) -> bool {
        self.monsters.iter().any(|m| {
            if m.hp <= 0 {
                return false;
            }
            let half = m.size as f32 * 0.5;
            (x - m.x).abs() < half + PLAYER_HALF && (y - m.y).abs() < half + PLAYER_HALF
        })
    }

    fn update_player(&mut self, dt: f32, input: &Input) {
        self.player.invuln = (self.player.invuln - dt).max(0.0);
        self.player.hurt = (self.player.hurt - dt * 2.0).max(0.0);
        self.player.attack = (self.player.attack - dt).max(0.0);
        self.blocked_cd = (self.blocked_cd - dt).max(0.0);

        let mut x = self.player.x;
        let mut y = self.player.y;
        let start_x = x;
        let start_y = y;

        // Direct 8-way movement, matching the original's arrow keys: the
        // direction you press is the direction the player faces and walks.
        // Diagonals are normalised so they are not faster than the cardinals.
        let (mut dx, mut dy) = (0.0f32, 0.0f32);
        if input.up {
            dy -= 1.0;
        }
        if input.down {
            dy += 1.0;
        }
        if input.left {
            dx -= 1.0;
        }
        if input.right {
            dx += 1.0;
        }
        let mut door = false;
        if dx != 0.0 || dy != 0.0 {
            let len = (dx * dx + dy * dy).sqrt();
            dx /= len;
            dy /= len;
            // Alt (the original's button 2) moves without turning the figure.
            if !input.strafe {
                self.player.angle = dy.atan2(dx);
            }
            door = self.try_open_door(dx, dy);
            let step = PLAYER_SPEED * dt;
            let (nx, ny) = move_circle(&self.level, x, y, PLAYER_RADIUS, dx * step, dy * step);
            if nx != x || ny != y {
                self.player.bob += dt * 11.0;
                self.player.walk += dt * 6.0;
            }
            x = nx;
            y = ny;
        }

        // Monsters are solid: the original `walkthrough` refuses to step into
        // one. Slide along its footprint instead of stopping dead; if a
        // monster has already walked into us, let the player move out.
        let started_inside = self.player_overlaps_monster(start_x, start_y);
        if !started_inside && self.player_overlaps_monster(x, y) {
            if !self.player_overlaps_monster(start_x, y) {
                x = start_x;
            } else if !self.player_overlaps_monster(x, start_y) {
                y = start_y;
            } else {
                x = start_x;
                y = start_y;
            }
        }

        let (x0, y0, x1, y1) = self.level.bounds;
        self.player.x = x.clamp(x0 as f32 + 0.4, x1 as f32 + 0.6);
        self.player.y = y.clamp(y0 as f32 + 0.4, y1 as f32 + 0.6);

        // Bumping into a wall (or a monster) plays the original's dull thud,
        // throttled so leaning on the key does not retrigger it every frame.
        if (dx != 0.0 || dy != 0.0)
            && !door
            && x == start_x
            && y == start_y
            && self.blocked_cd <= 0.0
        {
            self.sfx(Sfx::Blocked);
            self.blocked_cd = 0.30;
        }

        // Charge / fire.
        if input.fire {
            if !self.player.charging {
                self.player.charging = true;
                self.player.power = 0.0;
            }
            self.player.power = (self.player.power + dt / CHARGE_TIME).min(1.0);
        } else if self.player.charging {
            self.player.charging = false;
            let power = self.player.power;
            self.player.power = 0.0;
            self.fire_shot(power);
        }

        // A bolt spell keeps launching big shots every few frames.
        if self.player.bolts_left > 0 {
            self.player.bolt_timer -= dt;
            while self.player.bolt_timer <= 0.0 && self.player.bolts_left > 0 {
                self.spawn_player_bigshot();
                self.player.bolts_left -= 1;
                self.player.bolt_timer += BOLT_INTERVAL;
            }
        }

        if input.potion {
            if self.player.potions > 0 && self.player.body < BODY_MAX {
                self.player.potions -= 1;
                self.player.body = BODY_MAX;
                self.sfx(Sfx::Potion);
                self.say("THE POTION RESTORES YOUR BODY".into());
            } else if self.player.potions == 0 {
                self.sfx(Sfx::NoItem);
            }
        }
        if input.bolt {
            if self.player.bolts > 0 {
                self.player.bolts -= 1;
                self.cast_bolt();
            } else {
                self.sfx(Sfx::NoItem);
            }
        }
        if input.nuke {
            if self.player.nukes > 0 {
                self.player.nukes -= 1;
                self.cast_nuke();
            } else {
                self.sfx(Sfx::NoItem);
            }
        }
    }

    /// `opendoor` in the source: the door tile contacted by the player is
    /// cleared together with the whole contiguous run in its axis. Returns
    /// true when a door was touched, whether or not it could be opened.
    fn try_open_door(&mut self, dx: f32, dy: f32) -> bool {
        let tx = (self.player.x + dx * 0.62).floor() as i32;
        let ty = (self.player.y + dy * 0.62).floor() as i32;
        let t = self.level.tile(tx, ty);
        if !Level::is_door(t) {
            return false;
        }
        if self.player.keys == 0 {
            if self.message_t <= 0.1 {
                self.say("THE DOOR IS LOCKED".into());
            }
            if self.blocked_cd <= 0.0 {
                self.sfx(Sfx::NoItem);
                self.blocked_cd = 0.30;
            }
            return true;
        }
        self.player.keys -= 1;
        self.clear_door_run(tx, ty, t);
        self.sfx(Sfx::OpenDoor);
        self.say("THE DOOR SWINGS OPEN".into());
        true
    }

    fn clear_door_run(&mut self, x: i32, y: i32, t: u8) {
        if t == T_DOOR_V {
            let mut yy = y;
            while self.level.tile(x, yy) == T_DOOR_V {
                self.level.set_tile(x, yy, T_FLOOR);
                yy -= 1;
            }
            let mut yy = y + 1;
            while self.level.tile(x, yy) == T_DOOR_V {
                self.level.set_tile(x, yy, T_FLOOR);
                yy += 1;
            }
        } else if t == T_DOOR_H {
            let mut xx = x;
            while self.level.tile(xx, y) == T_DOOR_H {
                self.level.set_tile(xx, y, T_FLOOR);
                xx -= 1;
            }
            let mut xx = x + 1;
            while self.level.tile(xx, y) == T_DOOR_H {
                self.level.set_tile(xx, y, T_FLOOR);
                xx += 1;
            }
        }
    }

    fn fire_shot(&mut self, power: f32) {
        // A fully charged shot is the original's `bigshot`: it leaves from the
        // player's own tile rather than one of the two alternating sides.
        if power >= 0.999 {
            self.spawn_player_bigshot();
            return;
        }
        // `playshoot()` in `CAT_PLAY.C`: flip `side`, then put the missile one
        // tile in front of the player and one of the two tiles across his
        // body. This is the left/right alternation the original shows.
        self.shot_side ^= 1;
        let side = self.shot_side as f32;
        let dir = self.player.facing_dir();
        let (dx, dy) = cardinal_vec(dir);
        let (cx, cy) = match dir {
            0 => (self.player.x - 1.0 + side, self.player.y - 1.0),
            1 => (self.player.x, self.player.y - 1.0 + side),
            2 => (self.player.x - 1.0 + side, self.player.y),
            _ => (self.player.x - 1.0, self.player.y - 1.0 + side),
        };
        // `CAT_PLAY.C` shows the attack frame (stage 2) whenever a shot leaves.
        self.player.attack = 0.18;
        self.sfx(Sfx::Shot);
        self.shots.push(Shot {
            x: cx + 0.5,
            y: cy + 0.5,
            vx: dx * SHOT_SPEED,
            vy: dy * SHOT_SPEED,
            damage: 1,
            life: 1.8,
            hostile: false,
            big: false,
            pierce: 0.0,
            stage: 0,
            dir,
        });
    }

    fn spawn_player_bigshot(&mut self) {
        // `playbigshoot()` starts the 2x2 missile at the player's own
        // coordinates and always keeps his cardinal facing.
        let dir = self.player.facing_dir();
        let (dx, dy) = cardinal_vec(dir);
        self.player.attack = 0.18;
        self.sfx(Sfx::BigShot);
        self.shots.push(Shot {
            x: self.player.x,
            y: self.player.y,
            vx: dx * BIG_SHOT_SPEED,
            vy: dy * BIG_SHOT_SPEED,
            damage: 1,
            life: 1.8,
            hostile: false,
            big: true,
            pierce: BIG_SHOT_PIERCE,
            stage: 0,
            dir,
        });
    }

    fn cast_bolt(&mut self) {
        self.player.bolts_left = 8;
        self.player.bolt_timer = 0.0;
        self.player.attack = 0.18;
        self.shake = 0.4;
        self.sfx(Sfx::Spell);
        self.say("BOLT SPELL!".into());
    }

    /// `castnuke`: three streams in each cardinal direction, offset -2/0/+2
    /// tiles along the perpendicular axis.
    fn cast_nuke(&mut self) {
        self.flash = 0.9;
        self.shake = 1.2;
        self.player.attack = 0.18;
        self.sfx(Sfx::Spell);
        let (x, y) = (self.player.x, self.player.y);
        for _ in 0..10 {
            let a = rand_unit() * std::f32::consts::TAU;
            self.effects.push(Effect {
                x: x + a.cos() * 0.6,
                y: y + a.sin() * 0.6,
                kind: EffectKind::Boom,
                life: 0.45,
                max_life: 0.45,
                size: 0.5 + rand_unit() * 0.7,
            });
        }
        for off in [-2.0f32, 0.0, 2.0] {
            for (dir, dx, dy) in [
                (0u32, 0.0f32, -1.0f32),
                (2, 0.0, 1.0),
                (1, 1.0, 0.0),
                (3, -1.0, 0.0),
            ] {
                let (sx, sy) = if dx == 0.0 {
                    (x + off, y)
                } else {
                    (x, y + off)
                };
                self.shots.push(Shot {
                    x: sx,
                    y: sy,
                    vx: dx * BIG_SHOT_SPEED,
                    vy: dy * BIG_SHOT_SPEED,
                    damage: 1,
                    life: 2.0,
                    hostile: false,
                    big: true,
                    pierce: BIG_SHOT_PIERCE,
                    stage: 0,
                    dir,
                });
            }
        }
        self.say("NUKE SPELL!".into());
    }

    fn check_pickups(&mut self) {
        let tx = self.player.x.floor() as i32;
        let ty = self.player.y.floor() as i32;
        let t = self.level.tile(tx, ty);
        let Some(kind) = Level::item_kind(t) else {
            return;
        };
        self.level.set_tile(tx, ty, T_FLOOR);
        self.sfx(if kind == 3 { Sfx::Treasure } else { Sfx::Item });
        match kind {
            0 => {
                self.player.potions += 1;
                self.say("POTION OF HEALING".into());
            }
            1 => {
                // `givescroll`: coin flip between a bolt and a nuke scroll.
                if rand_unit() < 0.5 {
                    self.player.bolts += 1;
                    self.say("SCROLL OF BOLTS".into());
                } else {
                    self.player.nukes += 1;
                    self.say("SCROLL OF NUKE".into());
                }
            }
            2 => {
                self.player.keys += 1;
                self.say("A KEY".into());
            }
            _ => {
                self.player.treasure += 1;
                self.score += 500;
                self.say("TREASURE! +500".into());
            }
        }
    }

    /// `levelcleared`: touching a teleporter or secret gate ends the level.
    /// The two digits below the token choose the destination; zero means the
    /// next level in sequence.
    fn check_goal(&mut self) {
        let (px, py) = (self.player.x, self.player.y);
        let mut hit: Option<Goal> = None;
        for &g in &self.level.goals {
            let gx = g.x as f32;
            let gy = g.y as f32;
            if px >= gx - 0.25 && px <= gx + 2.25 && py >= gy - 0.25 && py <= gy + 2.25 {
                hit = Some(g);
                break;
            }
        }
        let Some(g) = hit else {
            return;
        };
        self.score += 100 + self.level_index as u32 * 50;
        self.flash = 0.8;
        if self.editor_test {
            self.next_level = None;
            self.mode = Mode::LevelComplete;
            return;
        }
        let destination = g.warp.unwrap_or(self.level_index + 2);
        if destination > self.level_count() {
            self.best = self.best.max(self.score);
            self.mode = Mode::Victory;
        } else {
            self.next_level = Some(destination - 1);
            self.mode = Mode::LevelComplete;
        }
    }

    fn update_monsters(&mut self, dt: f32) {
        let (px, py) = (self.player.x, self.player.y);
        let mut total_damage = 0.0f32;
        let mut new_shots: Vec<(f32, f32, f32, f32, bool)> = Vec::new();
        let mut new_effects: Vec<Effect> = Vec::new();
        let mut sounds: Vec<PlaySound> = Vec::new();

        // One BFS per distinct body size per frame is cheap on the active area and
        // lets dormant monsters sweep toward the player while alerted ones
        // take a route their actual footprint can follow around walls.
        let mut fields: Vec<Option<Vec<i16>>> = (0..8).map(|_| None).collect();
        for size in self
            .monsters
            .iter()
            .filter(|m| m.hp > 0 && !m.is_turret())
            .map(|m| m.size)
        {
            let idx = size.max(0).min(7) as usize;
            if fields[idx].is_none() {
                fields[idx] = Some(distance_field(
                    &self.level,
                    px.floor() as i32,
                    py.floor() as i32,
                    monster_radius(size),
                ));
            }
        }

        {
            let level = &self.level;
            for m in self.monsters.iter_mut() {
                m.frame_time += dt;
                m.hurt = (m.hurt - dt * 3.0).max(0.0);
                if m.hp <= 0 {
                    m.dead_timer -= dt;
                    continue;
                }
                m.shoot_cd -= dt;

                // `doinactive`/`doactive`: a monster wakes when its footprint
                // enters the 24x24 view, then stays alert until it leaves the
                // expanded scroll window. Line of sight is only needed to aim;
                // it does not switch the monster back off.
                let half = m.size as f32 * 0.5;
                let left = m.x - half;
                let top = m.y - half;
                if !m.active
                    && left + m.size as f32 >= px - 11.0
                    && left < px + 13.0
                    && top + m.size as f32 >= py - 11.0
                    && top < py + 13.0
                {
                    m.active = true;
                    m.dir = 0;
                    m.roam_dir = 0;
                    m.roam_turn = 0.5 + rand_unit() * 1.5;
                    sounds.push(monster_state_sound(
                        &self.custom_monsters,
                        m,
                        MonsterSoundState::Detect,
                    ));
                }
                if m.active
                    && (left < px - 21.0 || left > px + 23.0 || top < py - 21.0 || top > py + 23.0)
                {
                    m.active = false;
                    m.roam_dir = m.dir;
                    m.roam_turn = 0.4 + rand_unit() * 1.8;
                    m.step_acc = 0.0;
                    m.chase_announced = false;
                }

                if m.is_turret() {
                    // `gunthink`: always fire along the fixed barrel direction.
                    if m.active && m.shoot_cd <= 0.0 {
                        let (dx, dy) = if m.kind == 6 {
                            (0.0, -1.0)
                        } else {
                            (-1.0, 0.0)
                        };
                        m.shoot_cd = 0.9 + rand_unit() * 0.7;
                        sounds.push(monster_sound(&self.custom_monsters, m, Sfx::Shot));
                        new_shots.push((
                            m.x + dx * 0.6,
                            m.y + dy * 0.6,
                            dx * SHOT_SPEED,
                            dy * SHOT_SPEED,
                            true,
                        ));
                    }
                    continue;
                }

                let dx = px - m.x;
                let dy = py - m.y;
                let dist = (dx * dx + dy * dy).sqrt();
                let sees = dist < 14.0 && los(level, m.x, m.y, px, py);

                // Gargoyles and dragons keep firing once alerted. With line of
                // sight they aim at the player; otherwise they fire along the
                // facing they chose while chasing, exactly as the source does.
                if (m.kind == 3 || m.kind == 4) && m.active && m.shoot_cd <= 0.0 && dist < 12.0 {
                    m.shoot_cd = if m.kind == 4 {
                        0.45 + rand_unit() * 0.45
                    } else {
                        0.30 + rand_unit() * 0.35
                    };
                    let big = m.kind == 4;
                    let s = if big { BIG_SHOT_SPEED } else { SHOT_SPEED };
                    let (ax, ay) = if sees && dist > 0.01 {
                        (dx / dist, dy / dist)
                    } else {
                        dir_delta(m.dir)
                    };
                    let vx = ax * s;
                    let vy = ay * s;
                    new_shots.push((m.x + ax * 0.6, m.y + ay * 0.6, vx, vy, big));
                    sounds.push(monster_sound(&self.custom_monsters, m, Sfx::Shot));
                    new_effects.push(Effect {
                        x: m.x,
                        y: m.y,
                        kind: EffectKind::Flame,
                        life: 0.15,
                        max_life: 0.15,
                        size: 0.4,
                    });
                }

                let field = fields
                    .get(m.size.max(0).min(7) as usize)
                    .and_then(|entry| entry.as_ref())
                    .map(|entry| entry.as_slice())
                    .unwrap_or(&[]);

                // Monsters think in whole character steps, not a continuous
                // glide: each `speed / 256` check in the original advances the
                // object by one tile and `walk()` flips `stage ^= 1`. Keeping
                // an accumulator here preserves that cadence frame-rate
                // independently instead of retriggering the animation every
                // render frame.
                if m.active && dist > 0.6 {
                    if !m.chase_announced {
                        m.chase_announced = true;
                        sounds.push(monster_state_sound(
                            &self.custom_monsters,
                            m,
                            MonsterSoundState::Chase,
                        ));
                    }
                    // Alerted monsters follow the BFS field, so losing line of
                    // sight no longer makes them press into a wall. The old
                    // greedy preference is still in `chase_step_dirs` as a
                    // fallback for routes too tight for a large footprint.
                    m.step_acc += dt * m.speed;
                    while m.step_acc >= 1.0 {
                        m.step_acc -= 1.0;
                        let mut stepped = false;
                        for dir in chase_step_dirs(m, &field, px, py, level.bounds) {
                            if !monster_can_step(level, m, dir) {
                                continue;
                            }
                            let (dx, dy) = dir_delta(dir);
                            m.x += dx;
                            m.y += dy;
                            m.dir = dir;
                            m.roam_dir = dir;
                            m.stage ^= 1;
                            stepped = true;
                            break;
                        }
                        if !stepped {
                            m.step_acc = 0.0;
                            break;
                        }
                    }
                } else if m.active {
                    m.step_acc = 0.0;
                } else {
                    // Dormant monsters are not statues: they patrol the map at
                    // a slower cadence, occasionally turning, and most of the
                    // time follow the same distance field toward the player.
                    // They only latch `active` once the view window sees them.
                    m.roam_turn -= dt;
                    if m.roam_turn <= 0.0 {
                        let turn = match (rand_unit() * 3.0) as u32 {
                            0 => 1,
                            1 => 3,
                            _ => 2,
                        };
                        m.roam_dir = (m.roam_dir + turn) & 3;
                        m.roam_turn = 1.2 + rand_unit() * 2.6;
                    }
                    m.step_acc += dt * m.speed * ROAM_SPEED_SCALE;
                    while m.step_acc >= 1.0 {
                        m.step_acc -= 1.0;
                        let mut stepped = false;
                        let dirs = if rand_unit() < SEARCH_BIAS {
                            chase_step_dirs(m, &field, px, py, level.bounds)
                        } else {
                            roam_step_dirs(m)
                        };
                        for dir in dirs {
                            if !monster_can_step(level, m, dir) {
                                continue;
                            }
                            let (dx, dy) = dir_delta(dir);
                            m.x += dx;
                            m.y += dy;
                            m.dir = dir;
                            m.roam_dir = dir;
                            m.stage ^= 1;
                            stepped = true;
                            break;
                        }
                        if !stepped {
                            m.roam_dir = opposite_dir(m.roam_dir);
                            m.step_acc = 0.0;
                            break;
                        }
                    }
                }
                m.touch_cd = (m.touch_cd - dt).max(0.0);
                let td = ((px - m.x).powi(2) + (py - m.y).powi(2)).sqrt();
                let reach = m.size as f32 * 0.5 + PLAYER_HALF;
                if td < reach && m.touch_cd <= 0.0 {
                    m.touch_cd = 0.65;
                    total_damage += m.damage;
                    sounds.push(monster_state_sound(
                        &self.custom_monsters,
                        m,
                        MonsterSoundState::Hit,
                    ));
                }
            }
        }

        for (x, y, vx, vy, big) in new_shots {
            self.shots.push(Shot {
                x,
                y,
                vx,
                vy,
                damage: 1,
                life: 2.4,
                hostile: true,
                big,
                pierce: 0.0,
                stage: 0,
                dir: dir_from_vec(vx, vy),
            });
        }
        self.effects.extend(new_effects);
        if total_damage > 0.0 {
            self.damage_player(total_damage);
        }

        let mut gained = 0u32;
        let mut killed = 0u32;
        self.monsters.retain(|m| {
            if m.hp <= 0 && m.dead_timer <= 0.0 {
                gained += m.score;
                killed += 1;
                false
            } else {
                true
            }
        });
        if gained > 0 {
            self.score += gained;
            self.kills += killed;
        }
        self.sounds.extend(sounds);
    }

    fn damage_player(&mut self, amount: f32) {
        if self.player.invuln > 0.0 {
            return;
        }
        self.player.body -= amount;
        self.player.hurt = 1.0;
        self.player.invuln = 0.5;
        self.shake = 0.5;
        if self.player.body <= 0.0 {
            self.player.body = 0.0;
            self.best = self.best.max(self.score);
            self.mode = Mode::Dead;
            self.sfx(Sfx::KillPlayer);
        } else {
            self.sfx(Sfx::TagPlayer);
        }
    }

    fn update_shots(&mut self, dt: f32) {
        let mut new_effects: Vec<Effect> = Vec::new();
        let mut damage_to_player = 0.0f32;
        let mut sounds: Vec<PlaySound> = Vec::new();
        let custom_monsters = &self.custom_monsters;

        let (plx, ply) = (self.player.x, self.player.y);
        {
            let level = &mut self.level;
            let shots = &mut self.shots;
            let monsters = &mut self.monsters;

            for s in shots.iter_mut() {
                s.life -= dt;
                if s.life <= 0.0 {
                    continue;
                }
                // `walk()` flips `obj.stage ^= 1` after every step, so the
                // original's missiles flicker between their two sprite frames.
                s.stage ^= 1;
                let travel = (s.vx * s.vx + s.vy * s.vy).sqrt() * dt;
                let steps = ((travel / 0.22).ceil() as i32).clamp(1, 8);
                let step_x = s.vx * dt / steps as f32;
                let step_y = s.vy * dt / steps as f32;

                for _ in 0..steps {
                    s.x += step_x;
                    s.y += step_y;
                    let tx = s.x.floor() as i32;
                    let ty = s.y.floor() as i32;
                    let tile = level.tile(tx, ty);

                    // Cracked walls absorb one shot and turn into floor or
                    // reveal the treasure hidden behind them.
                    if Level::is_breakable(tile) {
                        if s.hostile {
                            s.life = 0.0;
                            break;
                        }
                        let replacement = match tile {
                            0x8F => T_POTION,
                            0x90 => T_SCROLL,
                            0x91 => T_KEY,
                            _ => T_FLOOR,
                        };
                        level.set_tile(tx, ty, replacement);
                        sounds.push(PlaySound::Builtin(Sfx::TagWall));
                        new_effects.push(Effect {
                            x: s.x,
                            y: s.y,
                            kind: EffectKind::Spark,
                            life: 0.25,
                            max_life: 0.25,
                            size: 0.6,
                        });
                        if !s.big {
                            s.life = 0.0;
                            break;
                        }
                        continue;
                    }

                    if Level::blocks_shot(tile) {
                        s.life = 0.0;
                        sounds.push(PlaySound::Builtin(Sfx::TagWall));
                        new_effects.push(Effect {
                            x: s.x,
                            y: s.y,
                            kind: EffectKind::Spark,
                            life: 0.2,
                            max_life: 0.2,
                            size: 0.4,
                        });
                        break;
                    }

                    if s.hostile {
                        let dx = s.x - plx;
                        let dy = s.y - ply;
                        if dx * dx + dy * dy < 0.25 {
                            s.life = 0.0;
                            damage_to_player += s.damage as f32;
                            new_effects.push(Effect {
                                x: s.x,
                                y: s.y,
                                kind: EffectKind::Blood,
                                life: 0.3,
                                max_life: 0.3,
                                size: 0.5,
                            });
                            break;
                        }
                    } else {
                        let mut hit = false;
                        for m in monsters.iter_mut() {
                            if m.hp <= 0 {
                                continue;
                            }
                            let dx = s.x - m.x;
                            let dy = s.y - m.y;
                            let r = m.hit_radius + if s.big { 0.45 } else { 0.12 };
                            if dx * dx + dy * dy < r * r {
                                // A charged shot kills ordinary monsters it
                                // connects with outright. Only a dragon gets
                                // the original's 50% instant-kill roll; a
                                // survivor merely takes one point and absorbs
                                // the rest of the missile's momentum.
                                let killed = if s.big {
                                    if m.kind == 4 {
                                        if big_shot_kills_dragon(rand_unit()) {
                                            m.hp = 0;
                                            true
                                        } else {
                                            m.hp -= s.damage;
                                            false
                                        }
                                    } else {
                                        m.hp = 0;
                                        true
                                    }
                                } else {
                                    m.hp -= s.damage;
                                    m.hp <= 0
                                };
                                m.hurt = 0.35;
                                sounds.push(monster_sound(
                                    custom_monsters,
                                    m,
                                    if killed { Sfx::KillMon } else { Sfx::TagMon },
                                ));
                                new_effects.push(Effect {
                                    x: s.x,
                                    y: s.y,
                                    kind: if killed {
                                        m.dead_timer = 0.25;
                                        EffectKind::Blood
                                    } else {
                                        EffectKind::Spark
                                    },
                                    life: if killed { 0.5 } else { 0.18 },
                                    max_life: if killed { 0.5 } else { 0.18 },
                                    size: if killed { 0.9 } else { 0.4 },
                                });
                                if s.big {
                                    s.pierce -= if m.kind == 4 {
                                        // A dragon ends the shot either way.
                                        s.pierce
                                    } else {
                                        big_shot_cost(m.kind)
                                    };
                                    if s.pierce <= 0.0 {
                                        s.life = 0.0;
                                    }
                                } else {
                                    s.life = 0.0;
                                }
                                hit = true;
                                break;
                            }
                        }
                        if hit {
                            break;
                        }
                    }
                }
            }
        }

        if damage_to_player > 0.0 {
            self.damage_player(damage_to_player);
        }
        self.shots.retain(|s| s.life > 0.0);
        self.effects.extend(new_effects);
        self.sounds.extend(sounds);
    }

    fn update_effects(&mut self, dt: f32) {
        for e in self.effects.iter_mut() {
            e.life -= dt;
        }
        self.effects.retain(|e| e.life > 0.0);
    }

    // -- camera -------------------------------------------------------------

    /// Top-left corner (in map pixels) that keeps the player centred, clamped
    /// to a level's active rectangle so unused padding is never shown.
    pub fn cam_target_in(x: f32, y: f32, bounds: (i32, i32, i32, i32)) -> (f32, f32) {
        let (bx0, by0, bx1, by1) = bounds;
        let left = bx0 as f32 * TILE_PX;
        let top = by0 as f32 * TILE_PX;
        let right = (bx1 + 1) as f32 * TILE_PX;
        let bottom = (by1 + 1) as f32 * TILE_PX;
        (
            (x * TILE_PX - VIRTUAL_W * 0.5).clamp(left, (right - VIRTUAL_W).max(left)),
            (y * TILE_PX - VIRTUAL_H * 0.5).clamp(top, (bottom - VIRTUAL_H).max(top)),
        )
    }

    /// Backwards-compatible helper for the original 64x64 source region.
    #[cfg(test)]
    pub fn cam_target(x: f32, y: f32) -> (f32, f32) {
        Self::cam_target_in(x, y, level::original_bounds())
    }

    pub fn update_camera(&mut self, dt: f32) {
        let (tx, ty) = Self::cam_target_in(self.player.x, self.player.y, self.level.bounds);
        let k = (dt * 12.0).min(1.0);
        if self.mode == Mode::Title {
            self.cam = (tx, ty);
        } else {
            self.cam.0 += (tx - self.cam.0) * k;
            self.cam.1 += (ty - self.cam.1) * k;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::T_SPAWN_BASE;

    const DT: f32 = 1.0 / 60.0;

    /// Carve an 11x11 room around the player's start, ring it with solid wall
    /// tiles and remove the level's own monsters, so a test only sees what it
    /// puts there. The player is left facing east (+x).
    fn room() -> Game {
        let mut g = Game::new();
        g.start_new_game(0);
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        for y in py - 5..=py + 5 {
            for x in px - 5..=px + 5 {
                let edge = (x - px).abs() == 5 || (y - py).abs() == 5;
                g.level.set_tile(x, y, if edge { 0x81 } else { T_FLOOR });
            }
        }
        g.monsters.clear();
        g.shots.clear();
        g.player.angle = 0.0;
        g
    }

    fn step(g: &mut Game, frames: u32, input: &Input) {
        for _ in 0..frames {
            g.update(DT, input);
        }
    }

    fn designer_action_center(action: DesignerAction) -> (f32, f32) {
        let (x, y, w, h) = designer_action_rect(action);
        (x + w * 0.5, y + h * 0.5)
    }

    fn write_test_ppm(
        stem: &str,
        width: usize,
        height: usize,
        pixel: impl Fn(usize, usize) -> [u8; 3],
    ) -> PathBuf {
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
                data.extend_from_slice(&pixel(x, y));
            }
        }
        std::fs::write(&path, data).unwrap();
        path
    }

    /// Replace the shipped level with a wide open map so movement tests do not
    /// depend on the original level's walls or spawn positions.
    fn open_arena(g: &mut Game) {
        for y in 0..MAP_H as i32 {
            for x in 0..MAP_W as i32 {
                g.level.set_tile(x, y, T_FLOOR);
            }
        }
    }

    #[test]
    fn releasing_fire_requests_the_shot_sound() {
        let mut g = room();
        step(
            &mut g,
            20,
            &Input {
                fire: true,
                ..Default::default()
            },
        );
        assert!(g.sounds.is_empty(), "charging should not play a shot sound");
        step(&mut g, 1, &Input::default());
        assert!(
            g.sounds.contains(&PlaySound::Builtin(Sfx::Shot)),
            "releasing fire should request SHOTSND, got {:?}",
            g.sounds
        );
    }

    #[test]
    fn firing_shows_the_attack_pose_briefly() {
        let mut g = room();
        step(
            &mut g,
            20,
            &Input {
                fire: true,
                ..Default::default()
            },
        );
        assert_eq!(g.player.attack, 0.0, "charging should not strike a pose");
        step(&mut g, 1, &Input::default());
        assert!(
            g.player.attack > 0.0,
            "releasing fire should show the attack frame"
        );
        step(&mut g, 30, &Input::default());
        assert_eq!(
            g.player.attack, 0.0,
            "the attack pose should expire on its own"
        );
    }

    #[test]
    fn walking_advances_the_walk_cycle() {
        let mut g = room();
        let before = g.player.walk;
        step(
            &mut g,
            20,
            &Input {
                right: true,
                ..Default::default()
            },
        );
        assert!(
            g.player.walk > before,
            "the walk cycle should advance while moving"
        );
        let idle = g.player.walk;
        step(&mut g, 20, &Input::default());
        assert_eq!(
            g.player.walk, idle,
            "the walk cycle should hold still when idle"
        );
    }

    #[test]
    fn walls_stop_eastward_motion() {
        let mut g = room();
        let wall_x = g.player.x.floor() + 5.0;
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 180, &input);
        assert!(
            g.player.x > wall_x - 4.0,
            "player never moved: {}",
            g.player.x
        );
        assert!(
            g.player.x <= wall_x - PLAYER_RADIUS + 0.01,
            "player pushed into the wall: {} (limit {})",
            g.player.x,
            wall_x - PLAYER_RADIUS
        );
    }

    #[test]
    fn monster_collision_covers_the_whole_player_sprite() {
        let mut g = room();
        let (px, py) = (g.player.x, g.player.y);
        // A goblin whose body is 1.7 tiles away overlaps the wizard's sprite
        // edge (goblin half=1, player half=0.9 => 1.9) even though the old
        // centre-only collider (1 + 0.30 * 0.5 = 1.15) would miss it.
        g.monsters.push(Monster::new(0, px + 1.7, py));
        assert!(
            g.player_overlaps_monster(px, py),
            "a monster touching the player's sprite edge should count as a hit"
        );
        assert!(
            !g.player_overlaps_monster(px + 4.0, py),
            "a monster beyond the sprite footprint should not count"
        );

        // Touch damage uses the same full footprint.
        let body = g.player.body;
        step(&mut g, 1, &Input::default());
        assert!(g.player.body < body, "touching the sprite edge should hurt");
    }

    #[test]
    fn monsters_face_their_step_and_toggle_walk_frame() {
        let mut g = room();
        let (px, py) = (g.player.x, g.player.y);
        // Put a goblin south of the player so it walks north, inside the open
        // room so it can actually take a step.
        g.monsters.push(Monster::new(0, px, py + 4.0));
        let stage_before = g.monsters[0].stage;
        let y_before = g.monsters[0].y;
        step(&mut g, 3, &Input::default());
        assert!(g.monsters[0].active, "an on-screen monster should wake up");
        assert_eq!(
            g.monsters[0].stage, stage_before,
            "the walk frame holds between steps"
        );
        assert_eq!(
            g.monsters[0].y, y_before,
            "a monster has not taken a full step yet"
        );

        step(&mut g, 12, &Input::default());
        assert_eq!(g.monsters[0].dir, 0, "a monster walking north faces north");
        assert_ne!(
            g.monsters[0].stage, stage_before,
            "walk() toggles the stage on a step"
        );
        assert!(
            (g.monsters[0].y - (y_before - 1.0)).abs() < 0.001,
            "a step advances exactly one tile, got y={}",
            g.monsters[0].y
        );
    }

    #[test]
    fn custom_monster_animation_advances_during_play() {
        let mut g = room();
        let (px, py) = (g.player.x, g.player.y);
        let mut art = CustomMonster::blank("ANIMATED");
        assert!(art.add_frame());
        art.set_frame(0, 4, 4, 14);
        art.set_frame(1, 5, 5, 12);
        art.frame_speed = custom_monster::MAX_FRAME_SPEED;
        let custom_index = g.custom_monsters.len() as u8;
        g.custom_monsters.push(art);
        g.monsters.push(Monster::with_custom(
            0,
            px + 4.0,
            py,
            Some(custom_index),
            custom_monster::MIN_SEVERITY,
        ));

        assert_eq!(g.monsters[0].frame_time, 0.0);
        step(&mut g, 3, &Input::default());
        let monster = &g.monsters[0];
        let art = &g.custom_monsters[custom_index as usize];
        assert!(monster.frame_time > 0.0, "play should tick the art clock");
        assert_eq!(
            art.frame_index_at_time(monster.frame_time),
            1,
            "the second frame should be visible after three logic frames at max speed"
        );
    }

    #[test]
    fn custom_monsters_use_their_selected_signature_sound() {
        let mut art = CustomMonster::blank("VOICE");
        art.sound = Sfx::Spell as u8;
        let mut monster = Monster::new(0, 0.0, 0.0);
        assert_eq!(
            monster_sound(&[], &monster, Sfx::KillMon),
            PlaySound::Builtin(Sfx::KillMon)
        );
        monster.custom = Some(0);
        assert_eq!(
            monster_sound(&[art.clone()], &monster, Sfx::KillMon),
            PlaySound::Builtin(Sfx::Spell)
        );

        art.custom_sound = Some("MY_VOICE".to_string());
        assert_eq!(
            monster_sound(&[art], &monster, Sfx::KillMon),
            PlaySound::Custom("MY_VOICE".to_string())
        );
    }

    #[test]
    fn monster_state_sounds_play_on_detect_chase_and_hit() {
        let mut g = room();
        let mut art = CustomMonster::blank("STATEFUL");
        art.detect_custom_sound = Some("DETECT_SND".to_string());
        art.chase_custom_sound = Some("CHASE_SND".to_string());
        art.hit_custom_sound = Some("HIT_SND".to_string());
        let custom_index = g.custom_monsters.len() as u8;
        g.custom_monsters.push(art);

        let (px, py) = (g.player.x, g.player.y);
        let mut monster = Monster::new(0, px + 2.0, py);
        monster.custom = Some(custom_index);
        monster.touch_cd = 0.0;
        g.monsters.push(monster);

        step(&mut g, 1, &Input::default());
        assert!(
            g.sounds
                .contains(&PlaySound::Custom("DETECT_SND".to_string())),
            "seeing the player should play detect sound, got {:?}",
            g.sounds
        );
        assert!(
            g.sounds
                .contains(&PlaySound::Custom("CHASE_SND".to_string())),
            "starting to chase should play chase sound, got {:?}",
            g.sounds
        );

        // Force contact to verify hit sound.
        g.monsters[0].x = g.player.x;
        g.monsters[0].y = g.player.y;
        g.monsters[0].touch_cd = 0.0;
        g.sounds.clear();
        step(&mut g, 1, &Input::default());
        assert!(
            g.sounds.contains(&PlaySound::Custom("HIT_SND".to_string())),
            "hitting the player should play hit sound, got {:?}",
            g.sounds
        );
    }

    #[test]
    fn monsters_keep_chasing_after_losing_sight() {
        let mut g = room();
        let (px, py) = (g.player.x, g.player.y);
        // Block the direct line with a short wall column. The goblin is still
        // inside the original 24x24 activation window, so it should wake up
        // and work its way around instead of freezing.
        let wall_x = px as i32 + 2;
        for y in py as i32 - 2..=py as i32 + 2 {
            g.level.set_tile(wall_x, y, 0x81);
        }
        g.monsters.push(Monster::new(0, px + 3.5, py));
        let start = (g.monsters[0].x, g.monsters[0].y);
        step(&mut g, 90, &Input::default());

        assert!(g.monsters[0].active, "the goblin should stay alert");
        assert!(
            (g.monsters[0].x - start.0).abs() > 0.5 || (g.monsters[0].y - start.1).abs() > 0.5,
            "it should move around the wall, got {:?}",
            (g.monsters[0].x, g.monsters[0].y)
        );
    }

    #[test]
    fn dormant_monsters_wander_before_the_player_is_close() {
        let mut g = room();
        open_arena(&mut g);
        g.player.x = 50.5;
        g.player.y = 50.5;
        g.monsters.push(Monster::new(0, 2.5, 2.5));
        let start = (g.monsters[0].x, g.monsters[0].y);

        step(&mut g, 240, &Input::default());

        assert!(
            !g.monsters[0].active,
            "a monster 48 tiles away must stay dormant, got {:?}",
            (g.monsters[0].x, g.monsters[0].y)
        );
        assert!(
            (g.monsters[0].x - start.0).abs() > 0.5 || (g.monsters[0].y - start.1).abs() > 0.5,
            "a dormant monster should patrol the dungeon, got {:?}",
            (g.monsters[0].x, g.monsters[0].y)
        );
    }

    #[test]
    fn alerted_monsters_route_around_a_wall_to_reach_the_player() {
        let mut g = room();
        open_arena(&mut g);
        g.player.x = 5.5;
        g.player.y = 7.5;
        // A wall with a gap to its east. The direct route is blocked; the
        // goblin has to back away from the player before it can come around.
        for x in 2..=6 {
            g.level.set_tile(x, 5, 0x81);
        }
        g.monsters.push(Monster::new(0, 5.5, 2.5));

        step(&mut g, 360, &Input::default());

        let m = &g.monsters[0];
        assert!(m.active, "the goblin should have latched on to the player");
        assert!(
            m.y > 5.5,
            "the goblin should work around the wall instead of stalling, got {:?}",
            (m.x, m.y)
        );
    }

    #[test]
    fn turrets_do_not_wander_while_dormant() {
        let mut g = room();
        open_arena(&mut g);
        g.player.x = 50.5;
        g.player.y = 50.5;
        g.monsters.push(Monster::new(6, 2.5, 2.5));
        let start = (g.monsters[0].x, g.monsters[0].y);

        step(&mut g, 240, &Input::default());

        assert_eq!((g.monsters[0].x, g.monsters[0].y), start);
    }

    #[test]
    fn escape_opens_confirmation_and_pauses_the_run() {
        let mut g = room();
        let (x, y) = (g.player.x, g.player.y);
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert!(g.confirm_quit);
        assert_eq!(g.mode, Mode::Playing);

        let time = g.time;
        step(
            &mut g,
            10,
            &Input {
                up: true,
                ..Default::default()
            },
        );
        assert_eq!(
            (g.player.x, g.player.y),
            (x, y),
            "the run is paused behind the dialog"
        );
        assert_eq!(
            g.time, time,
            "the level clock does not advance behind the dialog"
        );
    }

    #[test]
    fn escape_cancels_the_confirmation() {
        let mut g = room();
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert!(!g.confirm_quit);
        assert_eq!(g.mode, Mode::Playing);
    }

    #[test]
    fn confirming_escape_returns_to_the_title() {
        let mut g = room();
        g.score = 1234;
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        step(
            &mut g,
            1,
            &Input {
                start_pressed: true,
                ..Default::default()
            },
        );
        assert!(!g.confirm_quit);
        assert_eq!(g.mode, Mode::Title);
        assert!(!g.splash, "confirming an in-game quit lands on the menu");
        assert_eq!(g.score, 0);
        assert_eq!(g.kills, 0);
        assert!(g.shots.is_empty());
        assert!(g.effects.is_empty());
    }

    #[test]
    fn escape_on_the_title_returns_to_the_splash() {
        let mut g = Game::new();
        assert_eq!(g.mode, Mode::Title);
        assert!(!g.splash);
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert!(
            g.splash,
            "the main menu should step back to the splash on Esc"
        );
        assert!(!g.confirm_quit, "the title itself no longer asks to exit");
        assert!(!g.exit_requested);
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn escape_on_the_splash_asks_before_exiting() {
        let mut g = Game::new();
        g.splash = true;
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert!(
            g.confirm_quit,
            "the splash should ask before closing the game"
        );
        assert!(g.splash);
        assert!(
            !g.exit_requested,
            "the window only closes after confirmation"
        );
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn splash_exit_confirmation_can_be_cancelled() {
        let mut g = Game::new();
        g.splash = true;
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert!(!g.confirm_quit);
        assert!(!g.exit_requested);
        assert!(g.splash, "cancelling keeps the splash on screen");
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn confirming_splash_exit_requests_the_window_to_close() {
        let mut g = Game::new();
        g.splash = true;
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        step(
            &mut g,
            1,
            &Input {
                fire_pressed: true,
                ..Default::default()
            },
        );
        assert!(g.exit_requested);
        assert!(
            g.confirm_quit,
            "the dialog stays visible until the window closes"
        );
        assert!(g.splash);
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn splash_waits_for_input_then_shows_the_menu() {
        let mut g = Game::new();
        g.splash = true;
        step(&mut g, 10, &Input::default());
        assert!(g.splash, "idle input must not dismiss the splash");
        assert_eq!(g.mode, Mode::Title);

        // The dismissing click must not also start a game or change a setting.
        step(
            &mut g,
            1,
            &Input {
                fire_pressed: true,
                menu_up: true,
                ..Default::default()
            },
        );
        assert!(!g.splash);
        assert_eq!(g.mode, Mode::Title);
        assert_eq!(g.title_focus, 0);
        assert!(!g.confirm_quit);
        assert!(!g.exit_requested);
    }

    #[test]
    fn title_toggle_switches_watabou_mode() {
        let mut g = Game::new();
        assert!(!g.watabou);
        step(
            &mut g,
            1,
            &Input {
                menu_toggle: true,
                ..Default::default()
            },
        );
        assert!(g.watabou, "left/right should enable Watabou levels");
        step(
            &mut g,
            1,
            &Input {
                menu_toggle: true,
                ..Default::default()
            },
        );
        assert!(!g.watabou, "toggling again returns to the originals");
    }

    #[test]
    fn title_focus_navigates_rows_and_changes_the_selected_value() {
        let mut g = Game::new();
        assert_eq!(g.title_focus_row(), TitleRow::Mode);
        assert_eq!(g.title_rows().len(), 7);

        step(
            &mut g,
            1,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(g.title_focus_row(), TitleRow::Level);
        step(
            &mut g,
            1,
            &Input {
                menu_delta: -1,
                ..Default::default()
            },
        );
        assert_eq!(g.title_choice, level::LEVEL_COUNT - 1);
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.title_choice, 0);

        step(
            &mut g,
            6,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(
            g.title_focus_row(),
            TitleRow::Mode,
            "focus wraps at the end"
        );

        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert!(g.watabou);
        assert_eq!(g.title_rows().len(), 7, "seed and size rows were removed");

        step(
            &mut g,
            1,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(g.title_focus_row(), TitleRow::Level);
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.title_choice, 1);
    }

    #[test]
    fn config_screen_toggles_paint_without_changing_the_level() {
        let mut g = Game::new();
        step(
            &mut g,
            2,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(g.title_focus_row(), TitleRow::Config);
        step(
            &mut g,
            1,
            &Input {
                fire_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Config);
        assert_eq!(g.config_focus, ConfigRow::Paint);
        assert_eq!(g.theme, PaintTheme::Catacomb);

        let before = g.level.tiles.clone();
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.theme, PaintTheme::Forest);
        assert_eq!(g.level.tiles, before, "paint must only affect rendering");

        step(
            &mut g,
            1,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(g.config_focus, ConfigRow::Back);
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn config_screen_escape_returns_to_title() {
        let mut g = Game::new();
        g.open_config();
        assert_eq!(g.mode, Mode::Config);
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Title);
        assert!(!g.confirm_quit);
    }

    #[test]
    fn watabou_mode_has_no_seed_or_size_controls() {
        let mut g = Game::new();
        g.watabou = true;
        assert_eq!(
            g.title_rows(),
            &[
                TitleRow::Mode,
                TitleRow::Level,
                TitleRow::Config,
                TitleRow::Editor,
                TitleRow::Monster,
                TitleRow::Sound,
                TitleRow::Start
            ]
        );
        assert_eq!(g.title_rows().len(), 7);
    }

    #[test]
    fn editor_new_level_size_changes_in_steps() {
        let mut g = Game::new();
        g.open_editor();
        assert_eq!(g.mode, Mode::Editor);
        assert_eq!(g.editor_dimensions(), (64, 64));

        g.editor.focus = EditorRow::Width;
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.editor_dimensions(), (80, 64));

        g.editor.focus = EditorRow::Height;
        step(
            &mut g,
            1,
            &Input {
                menu_delta: 1,
                ..Default::default()
            },
        );
        assert_eq!(g.editor_dimensions(), (80, 80));
        assert_eq!(g.level.tile(1, 1), T_FLOOR);
        assert_eq!(g.level.tile(79, 79), level::T_WALL_FIRST);
    }

    #[test]
    fn editor_mouse_paints_and_erases_monsters() {
        let mut g = Game::new();
        g.open_editor();
        let goblin = EDITOR_BRUSHES
            .iter()
            .position(|b| *b == EditorBrush::Goblin)
            .unwrap();
        g.editor_select_brush(goblin);
        let pos = (10.0 * TILE_PX + 8.0, EDITOR_TOP + 10.0 * TILE_PX + 8.0);

        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.editor.hover, Some((10, 10)));
        assert_eq!(g.level.monsters.len(), 1);
        // Editor monsters store the clicked tile as the sprite centre, even
        // when the footprint starts on a half-tile boundary.
        assert_eq!(g.level.monsters[0].x, 10);
        assert_eq!(g.level.monsters[0].y, 10);
        assert_eq!(g.level.monsters[0].kind, 0);
        assert!(g.level.monsters[0].centered);
        assert!(g.editor.dirty);

        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos),
                mouse_right: true,
                ..Default::default()
            },
        );
        assert!(g.level.monsters.is_empty());
    }

    #[test]
    fn editor_large_monster_is_centred_on_the_clicked_tile() {
        let mut g = Game::new();
        g.open_editor();
        let dragon = EDITOR_BRUSHES
            .iter()
            .position(|b| *b == EditorBrush::Dragon)
            .unwrap();
        g.editor_select_brush(dragon);
        let (x, y) = (20.0 * TILE_PX + 8.0, EDITOR_TOP + 20.0 * TILE_PX + 8.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((x, y)),
                mouse_left: true,
                ..Default::default()
            },
        );
        let spawn = g.level.monsters[0];
        assert_eq!(spawn.kind, 4);
        assert_eq!((spawn.x, spawn.y), (20, 20));
        assert!(spawn.centered);
        let (cx, cy) = spawn.center();
        assert_eq!((cx * TILE_PX, cy * TILE_PX), (x, y - EDITOR_TOP));
        let (ox, oy) = spawn.origin();
        assert_eq!((ox, oy), (18.0, 18.0));
    }

    #[test]
    fn editor_mouse_paints_terrain_and_player_start() {
        let mut g = Game::new();
        g.open_editor();
        let brush_index = |brush| EDITOR_BRUSHES.iter().position(|b| *b == brush).unwrap();
        let pos = |x, y| {
            (
                x as f32 * TILE_PX + 8.0,
                EDITOR_TOP + y as f32 * TILE_PX + 8.0,
            )
        };

        g.editor_select_brush(brush_index(EditorBrush::Player));
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos(12, 9)),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.level.player_start, (12, 9));
        assert_eq!(g.level.tile(12, 9), T_FLOOR);

        g.editor_select_brush(brush_index(EditorBrush::Wall));
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos(13, 9)),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.level.tile(13, 9), level::T_WALL_FIRST);
    }

    #[test]
    fn editor_settings_panel_does_not_paint_the_map() {
        let mut g = Game::new();
        g.open_editor();
        let pos = (EDITOR_PANEL_X + 20.0, EDITOR_TOP + 40.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.editor.hover, None);
        assert!(!g.editor.dirty, "clicking settings must not edit tiles");
    }

    #[test]
    fn editor_palette_click_selects_brush_without_painting() {
        let mut g = Game::new();
        g.open_editor();
        let index = EDITOR_BRUSHES
            .iter()
            .position(|b| *b == EditorBrush::Goblin)
            .unwrap();
        let (x, y) = editor_palette_cell(index);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((x + EDITOR_PALETTE_CELL * 0.5, y + EDITOR_PALETTE_CELL * 0.5)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.editor_brush(), EditorBrush::Goblin);
        assert_eq!(g.editor.hover, None);
        assert!(!g.editor.dirty, "palette clicks must not edit tiles");
    }

    #[test]
    fn title_menu_opens_the_monster_designer() {
        let mut g = Game::new();
        step(
            &mut g,
            4,
            &Input {
                menu_down: true,
                ..Default::default()
            },
        );
        assert_eq!(g.title_focus_row(), TitleRow::Monster);
        step(
            &mut g,
            1,
            &Input {
                start_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::MonsterDesigner);
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn designer_draws_erases_and_clicks_controls() {
        let mut g = Game::new();
        g.open_designer();
        assert_eq!(g.mode, Mode::MonsterDesigner);
        assert_eq!(g.designer.color, 14);

        let pixel = (
            DESIGNER_CANVAS_X + 2.5 * DESIGNER_PIXEL,
            DESIGNER_CANVAS_Y + 3.5 * DESIGNER_PIXEL,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pixel),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.hover, Some((2, 3)));
        assert_eq!(g.designer.monster.get(2, 3), 14);

        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pixel),
                mouse_right: true,
                ..Default::default()
            },
        );
        assert_eq!(
            g.designer.monster.get(2, 3),
            TRANSPARENT,
            "right drag erases"
        );

        let eraser = (
            DESIGNER_PALETTE_X + DESIGNER_PALETTE_CELL * 0.5,
            DESIGNER_PALETTE_Y + DESIGNER_PALETTE_CELL * 0.5,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(eraser),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.color, TRANSPARENT);
        let white_index = 16usize;
        let stride = DESIGNER_PALETTE_CELL + DESIGNER_PALETTE_GAP;
        let white = (
            DESIGNER_PALETTE_X
                + (white_index % DESIGNER_PALETTE_COLS) as f32 * stride
                + DESIGNER_PALETTE_CELL * 0.5,
            DESIGNER_PALETTE_Y
                + (white_index / DESIGNER_PALETTE_COLS) as f32 * stride
                + DESIGNER_PALETTE_CELL * 0.5,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(white),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.color, 15);

        let name_row = (DESIGNER_PANEL_X + 20.0, 40.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(name_row),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert!(g.designer.name_focus);
        g.designer.monster.name.clear();
        step(
            &mut g,
            1,
            &Input {
                typed: Some('g'),
                ..Default::default()
            },
        );
        step(
            &mut g,
            1,
            &Input {
                typed: Some('h'),
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.name, "GH");
        step(
            &mut g,
            1,
            &Input {
                backspace: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.name, "G");

        let base_row = (DESIGNER_PANEL_X + 20.0, 64.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(base_row),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.base_kind, 1);

        // Draw a pixel again so CLEAR has something to remove.
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pixel),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.get(2, 3), 15);
        let clear = designer_action_center(DesignerAction::Clear);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(clear),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert!(!g.designer.monster.any_pixels());
    }

    #[test]
    fn saved_designer_monster_becomes_an_editor_brush() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "DESIGNER_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );

        let mut g = Game::new();
        g.open_designer();
        g.designer.monster.name = name.clone();
        g.designer.monster.base_kind = 4;
        g.designer.monster.set(8, 8, 15);
        step(
            &mut g,
            1,
            &Input {
                start_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            g.mode,
            Mode::MonsterDesigner,
            "saving stays in the designer"
        );
        let index = g
            .custom_monsters
            .iter()
            .position(|m| m.name == name)
            .expect("saved monster was not reloaded");
        let saved_path = custom_monster::custom_monster_files()
            .into_iter()
            .find(|path| {
                std::fs::read(path)
                    .ok()
                    .and_then(|bytes| CustomMonster::from_json(&bytes).ok())
                    .is_some_and(|m| m.name == name)
            })
            .expect("saved monster file was not found");

        assert_eq!(
            g.brush_count(),
            EDITOR_BRUSHES.len() + g.custom_monsters.len()
        );
        let last = editor_palette_cell(g.brush_count() - 1);
        assert_eq!(
            editor_palette_index_at(last.0 + 7.0, last.1 + 7.0, g.brush_count()),
            Some(g.brush_count() - 1)
        );

        g.open_editor();
        g.editor_select_brush(EDITOR_BRUSHES.len() + index);
        let pos = (10.0 * TILE_PX + 8.0, EDITOR_TOP + 10.0 * TILE_PX + 8.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(pos),
                mouse_left: true,
                ..Default::default()
            },
        );
        let spawn = g.level.monsters[0];
        assert_eq!(spawn.kind, 4, "the custom brush keeps its behaviour");
        assert_eq!(spawn.custom, Some(index as u8));

        g.editor_play();
        assert!(
            g.monsters
                .iter()
                .any(|m| m.kind == 4 && m.custom == Some(index as u8)),
            "playtesting must load the custom artwork"
        );

        g.open_designer();
        g.designer.monster = CustomMonster::blank("OTHER");
        g.designer.load_index = index;
        let load = designer_action_center(DesignerAction::Load);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(load),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.name, name);
        assert_eq!(g.designer.monster.base_kind, 4);
        assert_eq!(g.designer.monster.get(8, 8), 15);
        assert_eq!(g.designer.template_index, BUILTIN_MONSTER_COUNT + index);

        let _ = std::fs::remove_file(saved_path);
    }

    #[test]
    fn editor_panel_row_click_activates_action() {
        let mut g = Game::new();
        g.open_editor();
        let (x, _) = editor_palette_cell(0);
        let back_y = EDITOR_BUTTON_Y + EDITOR_ROW_STEP * 2.0 + 8.0;
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((x, back_y)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn editor_original_template_leaves_bundled_level_unchanged() {
        let before = level::load_level(0).unwrap();
        let mut target = None;
        'search: for y in before.bounds.1..=before.bounds.3 {
            for x in before.bounds.0..=before.bounds.2 {
                let occupied = before
                    .goals
                    .iter()
                    .any(|g| x >= g.x && x <= g.x + 1 && y >= g.y && y <= g.y + 1)
                    || before.monsters.iter().any(|m| {
                        let size = MonsterSpawn::size(m.kind);
                        x >= m.x && x < m.x + size && y >= m.y && y < m.y + size
                    });
                if before.tile(x, y) == T_FLOOR && !occupied {
                    target = Some((x, y));
                    break 'search;
                }
            }
        }
        let (x, y) = target.expect("original level has an open floor tile");

        let mut g = Game::new();
        g.open_editor();
        g.editor_select_source(EditorSource::Original, 0);
        g.editor_apply_brush(x, y, EditorBrush::Wall);
        assert_eq!(g.level.tile(x, y), level::T_WALL_FIRST);

        let after = level::load_level(0).unwrap();
        assert_eq!(after.tiles, before.tiles, "embedded level was modified");
        assert_eq!(after.monsters.len(), before.monsters.len());
    }

    #[test]
    fn editor_playtest_returns_to_editor_after_goal() {
        let mut g = Game::new();
        g.open_editor();
        g.editor_play();
        assert_eq!(g.mode, Mode::Playing);
        assert!(g.editor_test);

        let goal = g.level.goals[0];
        g.player.x = goal.x as f32 + 0.5;
        g.player.y = goal.y as f32 + 0.5;
        step(&mut g, 1, &Input::default());
        assert_eq!(g.mode, Mode::LevelComplete);

        step(
            &mut g,
            1,
            &Input {
                start_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Editor);
        assert!(!g.editor_test);
    }

    #[test]
    fn editor_playtest_escape_returns_to_editor() {
        let mut g = Game::new();
        g.open_editor();
        g.editor_play();
        step(
            &mut g,
            1,
            &Input {
                escape_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Editor);
        assert!(!g.editor_test);
        assert!(!g.confirm_quit);
    }

    #[test]
    fn watabou_level_is_deterministic_for_its_pool_index() {
        let mut g = Game::new();
        g.watabou = true;
        g.start_new_game(2);
        assert_eq!(g.level_index, 2);
        assert_eq!(g.level.tiles, level::watabou_campaign_level(2).tiles);
        assert_eq!(g.level.tiles, level::watabou_campaign_level(2).tiles);
        assert_ne!(
            g.level.tiles,
            level::load_level(2).unwrap().tiles,
            "WATABOU mode should not load the shipped level"
        );
        assert_eq!(
            g.level.goals[0].warp, None,
            "Watabou campaign uses sequential levels"
        );
    }

    #[test]
    fn watabou_campaign_advances_with_watabou_levels() {
        let mut g = Game::new();
        g.watabou = true;
        g.start_new_game(8);
        let goal = g.level.goals[0];
        g.player.x = goal.x as f32 + 0.5;
        g.player.y = goal.y as f32 + 0.5;
        step(&mut g, 1, &Input::default());
        assert_eq!(g.mode, Mode::LevelComplete);
        assert_eq!(g.next_level, Some(9));

        step(
            &mut g,
            1,
            &Input {
                start_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Playing);
        assert_eq!(g.level_index, 9);
        assert_eq!(g.level.tiles, level::watabou_campaign_level(9).tiles);
    }

    #[test]
    fn watabou_level_row_spans_the_whole_pool() {
        let count = level::watabou_level_count();
        if count == 0 {
            return;
        }
        let mut g = Game::new();
        g.watabou = true;
        assert_eq!(g.level_count(), count);

        g.title_focus = 1; // the LEVEL row
        let before = g.title_choice;
        g.adjust_title_focus(1);
        assert_eq!(g.title_choice, (before + 1) % count);

        g.title_choice = count - 1;
        g.start_new_game(g.title_choice);
        assert_eq!(g.level_index, count - 1);
        assert_eq!(
            g.level.tiles,
            level::watabou_campaign_level(count - 1).tiles
        );
    }

    #[test]
    fn watabou_campaign_victory_uses_the_pool_count() {
        let count = level::watabou_level_count();
        if count == 0 {
            return;
        }
        let mut g = Game::new();
        g.watabou = true;
        g.start_new_game(count - 1);
        assert_eq!(g.level_index, count - 1);

        let goal = g.level.goals[0];
        g.player.x = goal.x as f32 + 0.5;
        g.player.y = goal.y as f32 + 0.5;
        step(&mut g, 1, &Input::default());
        assert_eq!(g.mode, Mode::Victory);
    }

    #[test]
    fn arrow_keys_face_and_move_directly() {
        let mut west = room();
        let start = (west.player.x, west.player.y);
        step(
            &mut west,
            10,
            &Input {
                left: true,
                ..Default::default()
            },
        );
        assert!(west.player.x < start.0 - 0.5, "left did not move west");
        assert!(
            (west.player.y - start.1).abs() < 1e-3,
            "left drifted vertically"
        );
        assert!(
            (west.player.angle.abs() - std::f32::consts::PI).abs() < 0.01,
            "left should face west, angle {}",
            west.player.angle
        );

        let mut north = room();
        let start = (north.player.x, north.player.y);
        step(
            &mut north,
            10,
            &Input {
                up: true,
                ..Default::default()
            },
        );
        assert!(north.player.y < start.1 - 0.5, "up did not move north");
        assert!(
            (north.player.angle + std::f32::consts::FRAC_PI_2).abs() < 0.01,
            "up should face north, angle {}",
            north.player.angle
        );

        let mut south = room();
        let start = (south.player.x, south.player.y);
        step(
            &mut south,
            10,
            &Input {
                down: true,
                ..Default::default()
            },
        );
        assert!(south.player.y > start.1 + 0.5, "down did not move south");
        assert!(
            (south.player.angle - std::f32::consts::FRAC_PI_2).abs() < 0.01,
            "down should face south, angle {}",
            south.player.angle
        );
    }

    #[test]
    fn diagonals_are_not_faster_than_cardinals() {
        let mut card = room();
        let start = (card.player.x, card.player.y);
        step(
            &mut card,
            10,
            &Input {
                right: true,
                ..Default::default()
            },
        );
        let card_dist = (card.player.x - start.0).hypot(card.player.y - start.1);

        let mut diag = room();
        let start = (diag.player.x, diag.player.y);
        step(
            &mut diag,
            10,
            &Input {
                right: true,
                down: true,
                ..Default::default()
            },
        );
        let diag_dist = (diag.player.x - start.0).hypot(diag.player.y - start.1);

        assert!(
            (card_dist - diag_dist).abs() < card_dist * 0.05,
            "diagonal speed differs: cardinal {card_dist} diagonal {diag_dist}"
        );
    }

    #[test]
    fn strafing_moves_without_changing_facing() {
        let mut g = room();
        g.player.angle = -std::f32::consts::FRAC_PI_2; // facing north
        let start = g.player.x;
        let input = Input {
            right: true,
            strafe: true,
            ..Default::default()
        };
        step(&mut g, 10, &input);
        assert!(g.player.x > start + 0.5, "strafe did not move east");
        assert!(
            (g.player.angle + std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "strafe changed facing to {}",
            g.player.angle
        );
    }

    #[test]
    fn monsters_are_solid_to_the_player() {
        let mut g = room();
        let start = g.player.x;
        // A north-firing gun is stationary, so only the player moves.
        let gun = Monster::new(6, start + 2.5, g.player.y);
        g.monsters.push(gun);
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 120, &input);
        let m = &g.monsters[0];
        assert!(
            (g.player.x - m.x).abs() >= (m.size as f32 * 0.5) - 0.1,
            "player walked through the monster: player {} monster {}",
            g.player.x,
            m.x
        );
    }

    #[test]
    fn charged_shot_kills_a_monster() {
        let mut g = room();
        let mut goblin = Monster::new(0, g.player.x + 3.0, g.player.y);
        assert_eq!(goblin.max_hp, 1, "goblins have one hit point in the source");
        goblin.x = g.player.x + 3.0;
        g.monsters.push(goblin);

        let charge = Input {
            fire: true,
            ..Default::default()
        };
        step(&mut g, 60, &charge);
        assert!(
            g.player.power >= 0.999,
            "charge did not fill: {}",
            g.player.power
        );
        step(&mut g, 1, &Input::default());
        assert_eq!(g.shots.len(), 1, "release should spawn exactly one shot");
        assert!(g.shots[0].big);

        step(&mut g, 60, &Input::default());
        assert!(
            g.monsters.iter().all(|m| m.hp <= 0),
            "goblin should have been hit"
        );
        assert_eq!(g.kills, 1);
        assert!(g.score >= 50, "score was not awarded: {}", g.score);
    }

    #[test]
    fn big_shot_kills_five_small_monsters_then_disappears() {
        let mut g = Game::new();
        g.start_new_game(0);
        open_arena(&mut g);
        g.player.angle = std::f32::consts::PI; // face west, with room for seven monsters
        for i in 0..7 {
            let mut m = Monster::new(0, g.player.x - 3.0 - i as f32 * 3.0, g.player.y);
            m.speed = 0.0;
            g.monsters.push(m);
        }
        g.spawn_player_bigshot();
        step(&mut g, 120, &Input::default());
        assert_eq!(g.kills, 5, "a big shot carries five small-monster kills");
        assert!(g.shots.is_empty(), "the shot must vanish after its budget");
    }

    #[test]
    fn big_shot_kills_only_two_larger_monsters() {
        let mut g = Game::new();
        g.start_new_game(0);
        open_arena(&mut g);
        g.player.angle = std::f32::consts::PI; // face west, with room for four ogres
        for i in 0..4 {
            let mut m = Monster::new(2, g.player.x - 4.0 - i as f32 * 5.0, g.player.y);
            m.speed = 0.0;
            g.monsters.push(m);
        }
        g.spawn_player_bigshot();
        step(&mut g, 120, &Input::default());
        assert_eq!(g.kills, 2, "a big shot carries two larger-monster kills");
        assert!(g.shots.is_empty());
    }

    #[test]
    fn dragon_has_a_fifty_percent_big_shot_kill_roll() {
        assert!(big_shot_kills_dragon(0.0));
        assert!(big_shot_kills_dragon(0.499));
        assert!(!big_shot_kills_dragon(0.5));
        assert!(!big_shot_kills_dragon(0.99));

        // Regardless of the roll, a dragon absorbs the whole shot.
        for _ in 0..20 {
            let mut g = Game::new();
            g.start_new_game(0);
            open_arena(&mut g);
            g.player.angle = std::f32::consts::PI; // face west, toward the dragon
            let mut dragon = Monster::new(4, g.player.x - 5.0, g.player.y);
            dragon.speed = 0.0;
            g.monsters.push(dragon);
            g.spawn_player_bigshot();
            step(&mut g, 90, &Input::default());
            assert!(g.kills <= 1, "only one dragon can be killed");
            assert!(
                g.shots.iter().all(|s| s.hostile),
                "a dragon always ends the player's big shot"
            );
        }
    }

    #[test]
    fn small_shots_alternate_between_the_players_two_sides() {
        let mut g = room();
        let py = g.player.y.floor();
        // `room()` faces east. The original's `side` starts at zero and flips
        // before each shot, so the first missile leaves one tile below the
        // player's row and the next one leaves on his own row.
        for expected_y in [py + 1.0, py] {
            step(
                &mut g,
                2,
                &Input {
                    fire: true,
                    ..Default::default()
                },
            );
            step(&mut g, 1, &Input::default());
            let s = g.shots.last().expect("release should spawn a shot");
            assert!(!s.big, "a short tap fires a small shot");
            assert_eq!(s.dir, 1, "shots keep the player's cardinal facing");
            // The release frame also advances the shot by one step.
            assert!(
                (s.x - (g.player.x + 0.5 + SHOT_SPEED * DT)).abs() < 1e-3,
                "shot should start in front of the player, got {}",
                s.x
            );
            assert_eq!(s.y, expected_y, "shots should alternate sides");
        }
        assert_eq!(
            g.shot_side, 0,
            "two shots restore the original's side toggle"
        );
    }

    #[test]
    fn big_shot_starts_at_the_players_own_tile() {
        let mut g = room();
        step(
            &mut g,
            60,
            &Input {
                fire: true,
                ..Default::default()
            },
        );
        step(&mut g, 1, &Input::default());
        let s = &g.shots[0];
        assert!(s.big);
        // The release frame advances the shot by one step, so undo that when
        // checking the spawn coordinate against `obj.x` / `obj.y`.
        assert!(
            (s.x - (g.player.x + BIG_SHOT_SPEED * DT)).abs() < 1e-3,
            "playbigshoot uses obj.x unchanged, got {}",
            s.x
        );
        assert_eq!(s.y, g.player.y, "playbigshoot uses obj.y unchanged");
        assert_eq!(s.dir, 1);
    }

    #[test]
    fn shots_flip_their_sprite_frame_as_they_fly() {
        let mut g = room();
        step(
            &mut g,
            2,
            &Input {
                fire: true,
                ..Default::default()
            },
        );
        step(&mut g, 1, &Input::default());
        let first = g.shots[0].stage;
        step(&mut g, 1, &Input::default());
        assert_eq!(
            g.shots[0].stage,
            first ^ 1,
            "walk() toggles obj.stage every step"
        );
    }

    #[test]
    fn shots_stop_at_walls() {
        let mut g = room();
        let input = Input {
            fire: true,
            ..Default::default()
        };
        step(&mut g, 60, &input);
        step(&mut g, 1, &Input::default());
        assert_eq!(g.shots.len(), 1);
        // The room edge is ~4 tiles away, which a 20 tile/s shot covers in
        // about a fifth of a second. Watch every frame so the short-lived
        // impact spark is not missed.
        let mut saw_spark = false;
        for _ in 0..40 {
            step(&mut g, 1, &Input::default());
            saw_spark |= g.effects.iter().any(|e| e.kind == EffectKind::Spark);
            if g.shots.is_empty() {
                break;
            }
        }
        assert!(g.shots.is_empty(), "shot should have died on the east wall");
        assert!(saw_spark, "hitting a wall should leave a spark");
    }

    #[test]
    fn shooting_a_cracked_wall_opens_it() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        g.level.set_tile(px + 2, py, 0x88);
        // Start the alternating side such that this shot leaves on the
        // player's own row, where the cracked wall is.
        g.shot_side = 1;
        let charge = Input {
            fire: true,
            ..Default::default()
        };
        step(&mut g, 30, &charge);
        step(&mut g, 1, &Input::default());
        step(&mut g, 40, &Input::default());
        assert_eq!(
            g.level.tile(px + 2, py),
            T_FLOOR,
            "cracked wall should shatter"
        );
    }

    #[test]
    fn cracked_wall_can_hide_a_key() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        g.level.set_tile(px + 2, py, 0x91);
        g.shot_side = 1;
        let charge = Input {
            fire: true,
            ..Default::default()
        };
        step(&mut g, 30, &charge);
        step(&mut g, 1, &Input::default());
        step(&mut g, 40, &Input::default());
        assert_eq!(g.level.tile(px + 2, py), T_KEY, "0x91 hides a key");
    }

    #[test]
    fn doors_need_a_key_and_open_a_run() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        for dy in -1..=1 {
            g.level.set_tile(px + 2, py + dy, T_DOOR_V);
        }
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 30, &input);
        assert_eq!(
            g.level.tile(px + 2, py),
            T_DOOR_V,
            "door opened without a key"
        );
        assert_eq!(g.player.keys, 0);

        g.player.keys = 1;
        step(&mut g, 10, &input);
        assert_eq!(g.player.keys, 0, "opening the door should consume the key");
        for dy in -1..=1 {
            assert_eq!(
                g.level.tile(px + 2, py + dy),
                T_FLOOR,
                "door run should clear"
            );
        }
    }

    #[test]
    fn stepping_on_items_collects_them() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        g.level.set_tile(px + 1, py, T_KEY);
        g.level.set_tile(px + 2, py, T_CHEST);
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 60, &input);
        assert_eq!(g.player.keys, 1);
        assert_eq!(g.player.treasure, 1);
        assert_eq!(
            g.level.tile(px + 1, py),
            T_FLOOR,
            "key tile should be consumed"
        );
        assert_eq!(
            g.level.tile(px + 2, py),
            T_FLOOR,
            "chest tile should be consumed"
        );
        assert_eq!(g.score, 500, "chests are worth 500 points");
    }

    #[test]
    fn reaching_the_exit_completes_the_level() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        g.level.goals = vec![Goal {
            x: px + 2,
            y: py,
            warp: None,
            secret: false,
        }];
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 60, &input);
        assert_eq!(g.mode, Mode::LevelComplete);
        assert_eq!(g.next_level, Some(g.level_index + 1));
    }

    #[test]
    fn teleporter_warp_digits_select_a_level() {
        let mut g = room();
        let (px, py) = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        g.level.goals = vec![Goal {
            x: px + 2,
            y: py,
            warp: Some(9),
            secret: false,
        }];
        let input = Input {
            right: true,
            ..Default::default()
        };
        step(&mut g, 60, &input);
        assert_eq!(g.mode, Mode::LevelComplete);
        assert_eq!(g.next_level, Some(8), "warp digits are 1-based");
    }

    #[test]
    fn potion_restores_body() {
        let mut g = room();
        g.player.body = 5.0;
        let input = Input {
            potion: true,
            ..Default::default()
        };
        step(&mut g, 1, &input);
        assert_eq!(g.player.body, BODY_MAX);
        assert_eq!(g.player.potions, 2);
    }

    #[test]
    fn nuke_spell_damages_nearby_monsters() {
        let mut g = room();
        g.player.nukes = 1;
        g.monsters
            .push(Monster::new(0, g.player.x + 2.0, g.player.y));
        let input = Input {
            nuke: true,
            ..Default::default()
        };
        step(&mut g, 1, &input);
        assert_eq!(g.player.nukes, 0);
        assert!(g.shots.len() >= 12, "a nuke launches twelve big shots");
        step(&mut g, 40, &Input::default());
        assert!(
            g.monsters.iter().all(|m| m.hp <= 0),
            "goblin should be obliterated"
        );
        assert_eq!(g.kills, 1);
        assert_eq!(g.score, 50);
    }

    #[test]
    fn body_depleted_ends_the_run() {
        let mut g = room();
        g.score = 500;
        g.damage_player(BODY_MAX);
        assert_eq!(g.mode, Mode::Dead);
        assert_eq!(g.player.body, 0.0);
        assert_eq!(g.best, 500);
    }

    #[test]
    fn clearing_the_last_level_wins() {
        let mut g = room();
        g.level_index = level::LEVEL_COUNT - 1;
        g.mode = Mode::LevelComplete;
        g.update(
            DT,
            &Input {
                fire_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Victory);
    }

    #[test]
    fn camera_stays_inside_the_map() {
        assert_eq!(Game::cam_target(0.5, 0.5), (0.0, 0.0));
        let max_x = CAT_W as f32 * TILE_PX - VIRTUAL_W;
        let max_y = CAT_H as f32 * TILE_PX - VIRTUAL_H;
        assert_eq!(Game::cam_target(63.5, 63.5), (max_x, max_y));
        let (x, y) = Game::cam_target(32.0, 32.0);
        assert!(x > 0.0 && x < max_x && y > 0.0 && y < max_y);
    }

    #[test]
    fn starting_inventory_matches_the_source() {
        let g = Game::new();
        assert_eq!(g.player.potions, 3);
        assert_eq!(g.player.bolts, 3);
        assert_eq!(g.player.nukes, 2);
        assert_eq!(g.player.body, BODY_MAX);
    }

    #[test]
    fn every_shipped_level_loads() {
        for i in 0..level::LEVEL_COUNT {
            let lv = level::load_level(i).unwrap_or_else(|e| panic!("level {}: {e}", i + 1));
            assert_eq!(lv.tiles.len(), MAP_W * MAP_H);
            assert!(!lv.goals.is_empty(), "level {} has no goal", i + 1);
            assert!(
                lv.tiles.iter().all(|t| *t < T_SPAWN_BASE),
                "level {} still contains spawn markers",
                i + 1
            );
            assert!(!lv.monsters.is_empty(), "level {} has no monsters", i + 1);
        }
    }

    #[test]
    fn player_default_start_matches_the_source() {
        // Levels 5, 6, 8 and 10 have no player token; the source starts them
        // at expanded coordinate (13,13), which is raw (2,2).
        for i in [4usize, 5, 7, 9] {
            assert_eq!(
                level::load_level(i).unwrap().player_start,
                (2, 2),
                "level {}",
                i + 1
            );
        }
    }

    #[test]
    fn teleporter_warps_are_read_from_the_map() {
        let lv = level::load_level(0).unwrap();
        let warps: Vec<(i32, i32, Option<usize>)> =
            lv.goals.iter().map(|g| (g.x, g.y, g.warp)).collect();
        assert!(
            warps.contains(&(29, 7, None)),
            "the vault continues to the next level"
        );
        assert!(warps.contains(&(5, 61, Some(9))));
        assert!(warps.contains(&(8, 61, Some(7))));
        assert!(warps.contains(&(11, 61, Some(5))));
        assert!(warps.contains(&(14, 61, Some(3))));
    }

    #[test]
    fn monsters_use_source_stats() {
        assert_eq!(Monster::new(0, 0.0, 0.0).max_hp, 1);
        assert_eq!(Monster::new(1, 0.0, 0.0).max_hp, 1);
        assert_eq!(Monster::new(2, 0.0, 0.0).max_hp, 5);
        assert_eq!(Monster::new(3, 0.0, 0.0).max_hp, 10);
        assert_eq!(Monster::new(4, 0.0, 0.0).max_hp, 75);
        assert_eq!(Monster::new(5, 0.0, 0.0).max_hp, 5);
        assert_eq!(Monster::new(4, 0.0, 0.0).score, 1000);
        assert_eq!(Monster::new(3, 0.0, 0.0).size, 4);
    }

    /// Walkable for a path finder: floor, pickups or a goal, plus anything the
    /// player can remove with a key or a shot.
    fn passable(t: u8) -> bool {
        !Level::is_solid_tile(t) || Level::is_door(t) || Level::is_breakable(t)
    }

    /// Breadth-first route between two cells, as tile coordinates.
    fn route(level: &Level, from: (i32, i32), to: (i32, i32)) -> Option<Vec<(i32, i32)>> {
        let idx = |x: i32, y: i32| y as usize * MAP_W + x as usize;
        let mut prev = vec![usize::MAX; MAP_W * MAP_H];
        let mut seen = vec![false; MAP_W * MAP_H];
        let mut queue = std::collections::VecDeque::new();
        seen[idx(from.0, from.1)] = true;
        queue.push_back(from);
        while let Some((x, y)) = queue.pop_front() {
            if (x, y) == to {
                let mut path = vec![(x, y)];
                let mut cur = idx(x, y);
                while prev[cur] != usize::MAX {
                    cur = prev[cur];
                    path.push(((cur % MAP_W as usize) as i32, (cur / MAP_W) as i32));
                }
                path.reverse();
                return Some(path);
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= MAP_W as i32 || ny >= MAP_H as i32 {
                    continue;
                }
                let n = idx(nx, ny);
                if seen[n] || !passable(level.tile(nx, ny)) {
                    continue;
                }
                seen[n] = true;
                prev[n] = idx(x, y);
                queue.push_back((nx, ny));
            }
        }
        None
    }

    #[test]
    fn every_shipped_level_is_completable() {
        for i in 0..level::LEVEL_COUNT {
            let lv = level::load_level(i).unwrap();
            assert!(!lv.goals.is_empty(), "level {} has no goal marker", i + 1);
            let reachable = lv
                .goals
                .iter()
                .find_map(|g| route(&lv, lv.player_start, (g.x, g.y)));
            let path = reachable.unwrap_or_else(|| panic!("level {}: all goals walled off", i + 1));
            assert!(path.len() > 1, "level {}: start is on the goal", i + 1);
        }
    }

    /// Drive the real movement code along a BFS route and check the level
    /// actually completes. Monsters are cleared and the keys/swords needed to
    /// open the route are supplied, so this only tests navigation.
    #[test]
    fn walking_the_route_completes_level_one() {
        let mut g = Game::new();
        g.start_new_game(0);
        g.monsters.clear();
        g.player.keys = 99;
        let start = (g.player.x.floor() as i32, g.player.y.floor() as i32);
        let (goal, path) = g
            .level
            .goals
            .iter()
            .find_map(|goal| route(&g.level, start, (goal.x, goal.y)).map(|p| (*goal, p)))
            .expect("reachable goal");
        let _ = goal;
        assert!(path.len() > 2);

        // The route may pass through cracked walls. Pre-shatter them so the
        // walking simulation does not need to aim shots.
        for &(x, y) in &path {
            if Level::is_breakable(g.level.tile(x, y)) {
                g.level.set_tile(x, y, T_FLOOR);
            }
        }

        let mut next = 1;
        for _ in 0..9000 {
            if g.mode != Mode::Playing {
                break;
            }
            let (tx, ty) = path[next];
            let (wx, wy) = (tx as f32 + 0.5, ty as f32 + 0.5);
            let dx = wx - g.player.x;
            let dy = wy - g.player.y;
            if dx.hypot(dy) < 0.20 {
                next = (next + 1).min(path.len() - 1);
            }
            // Feed cardinal keys toward the next waypoint, like a player.
            let input = Input {
                up: dy < -0.05,
                down: dy > 0.05,
                left: dx < -0.05,
                right: dx > 0.05,
                ..Default::default()
            };
            g.update(DT, &input);
            g.update_camera(DT);
        }
        assert_eq!(g.mode, Mode::LevelComplete, "never reached the goal");
        assert!(g.score >= 100);
    }

    /// The post-level panel should hand over to the next level, and clearing
    /// the last one should produce the victory screen.
    #[test]
    fn level_panel_advances_to_victory() {
        let mut g = Game::new();
        g.start_new_game(0);
        let fire = Input {
            fire_pressed: true,
            ..Default::default()
        };
        for i in 0..level::LEVEL_COUNT {
            assert_eq!(g.mode, Mode::Playing);
            assert_eq!(g.level_index, i);
            assert_eq!(g.player_tile(), g.level.player_start);
            g.mode = Mode::LevelComplete;
            g.update(DT, &fire);
            if i + 1 < level::LEVEL_COUNT {
                assert_eq!(g.mode, Mode::Playing, "level {} did not advance", i + 1);
                assert_eq!(g.level_index, i + 1);
                assert_eq!(g.monsters.len(), g.level.monsters.len());
            }
        }
        assert_eq!(g.mode, Mode::Victory);
        g.update(DT, &fire);
        assert_eq!(g.mode, Mode::Title);
        assert_eq!(g.score, 0);
    }

    #[test]
    fn teleporter_can_warp_across_the_campaign() {
        let mut g = Game::new();
        g.start_new_game(0);
        g.level.goals = vec![Goal {
            x: g.level.player_start.0 + 1,
            y: g.level.player_start.1,
            warp: Some(9),
            secret: false,
        }];
        g.player.x = g.level.player_start.0 as f32 + 1.5;
        g.player.y = g.level.player_start.1 as f32 + 0.5;
        g.update(DT, &Input::default());
        assert_eq!(g.mode, Mode::LevelComplete);
        assert_eq!(g.next_level, Some(8));
        g.update(
            DT,
            &Input {
                fire_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::Playing);
        assert_eq!(g.level_index, 8, "warp should land on level 9");
    }

    #[test]
    fn teleporter_past_the_last_level_wins() {
        let mut g = Game::new();
        g.start_new_game(level::LEVEL_COUNT - 1);
        let (px, py) = g.level.player_start;
        g.level.goals = vec![Goal {
            x: px,
            y: py,
            warp: None,
            secret: false,
        }];
        g.update(DT, &Input::default());
        assert_eq!(
            g.mode,
            Mode::Victory,
            "clearing level 10 should end the game"
        );
    }

    #[test]
    fn secret_gate_is_a_goal_too() {
        let lv = level::load_level(0).unwrap();
        let _ = T_SECRET_GATE; // documented constant; the shipped levels use 0xE7
        assert!(lv.goals.iter().all(|g| !g.secret));
        assert_ne!(T_TELEPORTER, T_SECRET_GATE);
    }

    #[test]
    fn attract_mode_runs_a_demo_and_can_be_stopped() {
        let mut g = Game::new();
        g.start_attract();
        assert!(g.attract);
        assert_eq!(g.mode, Mode::Playing);
        let start = (g.player.x, g.player.y);
        for _ in 0..90 {
            g.update(DT, &Input::default());
        }
        assert!(g.attract, "demo should keep running");
        assert_eq!(g.mode, Mode::Playing, "demo should still be in play");
        assert!(
            (g.player.x, g.player.y) != start,
            "attract demo never moved the player"
        );
        g.stop_attract();
        assert!(!g.attract);
        assert_eq!(g.mode, Mode::Title);
    }

    #[test]
    fn designer_source_boxes_and_severity_arrows_update_the_monster() {
        let mut g = Game::new();
        g.open_designer();
        assert!(!g.designer.monster.original);
        assert!(!g.designer.monster.watabou);
        assert_eq!(g.designer.monster.severity, 1);

        let clicks = [
            (DESIGNER_OPTION_X + 4.0, DESIGNER_OPTION_Y + 4.0),
            (
                DESIGNER_OPTION_X + DESIGNER_CHECKBOX_STEP + 4.0,
                DESIGNER_OPTION_Y + 4.0,
            ),
            (DESIGNER_SEVERITY_MORE_X + 4.0, DESIGNER_OPTION_Y + 4.0),
            (DESIGNER_SEVERITY_MORE_X + 4.0, DESIGNER_OPTION_Y + 4.0),
            (DESIGNER_SEVERITY_LESS_X + 4.0, DESIGNER_OPTION_Y + 4.0),
        ];
        for pos in clicks {
            step(
                &mut g,
                1,
                &Input {
                    mouse_pos: Some(pos),
                    mouse_left: true,
                    mouse_pressed: true,
                    ..Default::default()
                },
            );
        }
        assert!(g.designer.monster.original);
        assert!(g.designer.monster.watabou);
        assert_eq!(g.designer.monster.severity, 2);

        g.designer.monster.severity = custom_monster::MAX_SEVERITY;
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((DESIGNER_SEVERITY_MORE_X + 4.0, DESIGNER_OPTION_Y + 4.0)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.severity, custom_monster::MAX_SEVERITY);
    }

    #[test]
    fn designer_frame_controls_add_select_delete_and_change_speed() {
        let mut g = Game::new();
        g.open_designer();
        assert_eq!(g.designer.monster.frame_count(), 1);
        assert_eq!(
            g.designer.monster.frame_speed,
            custom_monster::DEFAULT_FRAME_SPEED
        );

        let add = (
            DESIGNER_FRAME_ADD_X + DESIGNER_FRAME_BUTTON_W * 0.5,
            DESIGNER_FRAME_Y + DESIGNER_FRAME_CELL * 0.5,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(add),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.frame_count(), 2);
        assert_eq!(g.designer.frame_index, 1, "add should select the new frame");

        // Give the second frame a unique pixel so deleting the first is visible.
        g.designer.monster.set_frame(1, 6, 7, 11);

        let first_thumb = (
            DESIGNER_FRAME_X + DESIGNER_FRAME_CELL * 0.5,
            DESIGNER_FRAME_Y + DESIGNER_FRAME_CELL * 0.5,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(first_thumb),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.frame_index, 0);

        // Painting now targets the selected frame only.
        let canvas_pixel = (
            DESIGNER_CANVAS_X + 2.5 * DESIGNER_PIXEL,
            DESIGNER_CANVAS_Y + 3.5 * DESIGNER_PIXEL,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(canvas_pixel),
                mouse_left: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.get_frame(0, 2, 3), 14);
        assert_eq!(g.designer.monster.get_frame(1, 2, 3), TRANSPARENT);

        let more = (DESIGNER_SPEED_MORE_X + 4.0, DESIGNER_SPEED_LESS_Y + 4.0);
        let less = (DESIGNER_SPEED_LESS_X + 4.0, DESIGNER_SPEED_LESS_Y + 4.0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(more),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            g.designer.monster.frame_speed,
            custom_monster::DEFAULT_FRAME_SPEED + 1
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(less),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(
            g.designer.monster.frame_speed,
            custom_monster::DEFAULT_FRAME_SPEED
        );

        let remove = (
            DESIGNER_FRAME_DEL_X + DESIGNER_FRAME_BUTTON_W * 0.5,
            DESIGNER_FRAME_Y + DESIGNER_FRAME_CELL * 0.5,
        );
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(remove),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.frame_count(), 1);
        assert_eq!(g.designer.frame_index, 0);
        assert_eq!(g.designer.monster.get_frame(0, 6, 7), 11);
        assert_eq!(g.designer.monster.get_frame(0, 2, 3), TRANSPARENT);
    }

    #[test]
    fn severity_scales_danger_and_footprint() {
        let mild = Monster::with_custom(0, 0.0, 0.0, None, 1);
        let fierce = Monster::with_custom(0, 0.0, 0.0, None, 5);
        assert!(fierce.hp > mild.hp);
        assert!(fierce.damage > mild.damage);
        assert!(fierce.speed > mild.speed);
        assert!(fierce.size > mild.size);
        assert!(fierce.hit_radius > mild.hit_radius);
    }

    #[test]
    fn checked_source_monsters_are_auto_added_only_to_their_level_source() {
        let mut g = Game::new();
        let mut original = CustomMonster::blank("ORIGINAL_ONLY");
        original.base_kind = 0;
        original.set(8, 8, 15);
        original.original = true;
        original.severity = 3;
        let mut watabou = CustomMonster::blank("WATABOU_ONLY");
        watabou.base_kind = 1;
        watabou.set(8, 8, 15);
        watabou.watabou = true;
        g.custom_monsters = vec![original, watabou];

        let mut original_level = level::load_level(0).unwrap();
        let before = original_level.monsters.len();
        g.inject_source_monsters(&mut original_level, EditorSource::Original, 0);
        assert!(original_level.monsters.len() > before);
        assert!(
            original_level
                .monsters
                .iter()
                .any(|m| m.custom == Some(0) && m.kind == 0)
        );
        assert!(original_level.monsters.iter().all(|m| m.custom != Some(1)));

        let mut watabou_level = level::load_level(0).unwrap();
        let before = watabou_level.monsters.len();
        g.inject_source_monsters(&mut watabou_level, EditorSource::Watabou, 0);
        assert!(watabou_level.monsters.len() > before);
        assert!(
            watabou_level
                .monsters
                .iter()
                .any(|m| m.custom == Some(1) && m.kind == 1)
        );
        assert!(watabou_level.monsters.iter().all(|m| m.custom != Some(0)));

        g.apply_level(original_level, true);
        assert!(
            g.monsters
                .iter()
                .any(|m| m.custom == Some(0) && m.severity == 3 && m.size > 2)
        );
    }

    #[test]
    fn designer_builtin_template_click_copies_original_artwork() {
        let mut g = Game::new();
        g.open_designer();

        let (tx, ty) = designer_template_cell(0);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((tx + 6.0, ty + 6.0)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );

        let original = &custom_monster::builtin_monsters()[0];
        assert_eq!(g.designer.monster.name, "GOBLIN_COPY");
        assert_eq!(g.designer.monster.base_kind, 0);
        assert_eq!(g.designer.monster.frames, original.frames);
        assert!(g.designer.monster.any_pixels());
        assert!(g.designer.monster.original);
        assert!(!g.designer.monster.watabou);
        assert_eq!(g.designer.monster.severity, original.severity);
        assert_eq!(g.designer.template_index, 0);
        assert_eq!(original.name, "GOBLIN", "template is read-only");
    }

    #[test]
    fn designer_saved_template_click_loads_for_editing() {
        let mut g = Game::new();
        g.open_designer();
        let mut source = CustomMonster::blank("SOURCE");
        source.base_kind = 5;
        source.set(3, 4, 12);
        source.watabou = true;
        source.severity = 4;
        g.custom_monsters = vec![source.clone()];

        let slot = BUILTIN_MONSTER_COUNT;
        let (tx, ty) = designer_template_cell(slot);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((tx + 6.0, ty + 6.0)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.name, "SOURCE");
        assert_eq!(g.designer.monster.base_kind, 5);
        assert_eq!(g.designer.monster.get(3, 4), 12);
        assert!(!g.designer.monster.original);
        assert!(g.designer.monster.watabou);
        assert_eq!(g.designer.monster.severity, 4);
        assert_eq!(g.custom_monsters[0].name, "SOURCE");
        assert_eq!(g.designer.load_index, 0);
        assert_eq!(g.designer.template_index, slot);
        assert!(g.designer.selected_path.is_some());
        assert!(g.designer.message.contains("EDITING"));
    }

    #[test]
    fn multiframe_saved_monster_uses_one_template_slot() {
        let mut source = CustomMonster::blank("WALKER");
        assert!(source.add_frame());
        assert!(source.add_frame());
        source.set_frame(0, 4, 4, 14);
        source.set_frame(1, 8, 8, 12);
        source.set_frame(2, 12, 12, 10);
        assert_eq!(source.frame_count(), 3);

        let mut g = Game::new();
        g.custom_monsters = vec![source.clone()];
        g.open_designer();
        let count = designer_template_count(g.custom_monsters.len());
        assert_eq!(count, BUILTIN_MONSTER_COUNT + 1);

        let slot = BUILTIN_MONSTER_COUNT;
        let (tx, ty) = designer_template_cell(slot);
        assert_eq!(designer_template_at(tx + 6.0, ty + 6.0, count), Some(slot));
        let stride = DESIGNER_TEMPLATE_CELL + DESIGNER_TEMPLATE_GAP;
        assert_eq!(
            designer_template_at(tx + 6.0 + stride, ty + 6.0, count),
            None,
            "extra animation frames must not become extra template thumbnails"
        );

        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some((tx + 6.0, ty + 6.0)),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.designer.monster.frame_count(), 3);
        assert_eq!(designer_template_count(g.custom_monsters.len()), count);
        assert_eq!(g.designer.template_index, slot);
    }

    #[test]
    fn designer_sound_control_opens_the_generator() {
        let mut g = Game::new();
        g.open_designer();
        let before = g.designer.monster.sound;
        let sound = designer_action_center(DesignerAction::Sound);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(sound),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert_eq!(g.mode, Mode::SoundDesigner);
        assert!(g.sound_designer.return_to_designer);
        assert_eq!(g.designer.monster.sound, before);
    }

    #[test]
    fn sound_generator_assigns_builtin_and_custom_voices() {
        let mut g = Game::new();
        g.open_designer();
        g.designer.monster.sound = Sfx::Spell as u8;
        g.designer.monster.custom_sound = Some("OLD_VOICE".to_string());
        g.open_sound_designer(true);
        g.sound_designer.target = SoundTarget::Signature;

        g.sound_designer.selection = Sfx::Shot as usize;
        g.sound_designer_assign_selected();
        assert_eq!(g.designer.monster.sound, Sfx::Shot as u8);
        assert_eq!(g.designer.monster.custom_sound, None);

        g.sound_designer_assign(Some("NEW_VOICE".to_string()), Sfx::Shot as u8);
        assert_eq!(
            g.designer.monster.custom_sound.as_deref(),
            Some("NEW_VOICE")
        );
        assert_eq!(g.designer.monster.sound, Sfx::Shot as u8);

        g.sound_designer.target = SoundTarget::Detect;
        g.sound_designer_assign(Some("DETECT_VOICE".to_string()), Sfx::TagMon as u8);
        assert_eq!(
            g.designer.monster.detect_custom_sound.as_deref(),
            Some("DETECT_VOICE")
        );
    }

    #[test]
    fn sound_generator_preview_queues_a_raw_score() {
        let mut g = Game::new();
        g.open_sound_designer(false);
        g.sounds.clear();
        g.sound_designer.draft.score = "A4:4, -:2, C5:8".to_string();
        g.sound_designer_compile().unwrap();
        g.sound_designer_preview();
        assert_eq!(
            g.sounds,
            vec![PlaySound::Raw {
                priority: g.sound_designer.draft.priority,
                samples: g.sound_designer.draft.samples,
                data: g.sound_designer.draft.data.clone(),
            }]
        );
    }

    #[test]
    fn designer_image_button_requests_a_file_dialog() {
        let mut g = Game::new();
        g.open_designer();
        let image = designer_action_center(DesignerAction::Image);
        step(
            &mut g,
            1,
            &Input {
                mouse_pos: Some(image),
                mouse_left: true,
                mouse_pressed: true,
                ..Default::default()
            },
        );
        assert!(g.designer.import_requested);
        assert_eq!(g.designer.message, "CHOOSE AN IMAGE FILE");
    }

    #[test]
    fn dropped_image_becomes_an_editable_monster() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "CATACOMB_DROP_{}_{}.ppm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut data = b"P6\n16 16\n255\n".to_vec();
        for y in 0..16 {
            for x in 0..16 {
                let corner = matches!((x, y), (0, 0) | (15, 0) | (0, 15) | (15, 15));
                let color = if corner { [0, 0, 0] } else { [255, 255, 255] };
                data.extend_from_slice(&color);
            }
        }
        std::fs::write(&path, data).unwrap();

        let mut g = Game::new();
        g.open_designer();
        let dropped = Input {
            dropped_file: Some(path.clone()),
            ..Default::default()
        };
        assert!(dropped.any_pressed(), "drop counts as real input");
        step(&mut g, 1, &dropped);
        assert_eq!(g.designer.monster.get(8, 8), 15);
        assert!(
            g.designer.message.starts_with("IMPORTED"),
            "unexpected message: {}",
            g.designer.message
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn image_import_fills_the_selected_frame_without_replacing_the_monster() {
        let last = MONSTER_GRID - 1;
        let path = write_test_ppm(
            "CATACOMB_FRAME_IMPORT",
            MONSTER_GRID,
            MONSTER_GRID,
            |x, y| {
                if (x == 0 || x == last) && (y == 0 || y == last) {
                    [0, 0, 0]
                } else {
                    [255, 255, 255]
                }
            },
        );

        let mut g = Game::new();
        g.open_designer();
        g.designer.monster.name = "KEEP".to_string();
        g.designer.monster.base_kind = 4;
        g.designer.monster.original = true;
        g.designer.monster.severity = 4;
        g.designer.monster.frame_speed = 7;
        g.designer.monster.set(3, 3, 12);
        assert!(g.designer.monster.add_frame());
        g.designer.monster.set_frame(1, 10, 10, 10);
        g.designer.frame_index = 1;

        step(
            &mut g,
            1,
            &Input {
                dropped_file: Some(path.clone()),
                ..Default::default()
            },
        );

        assert_eq!(g.designer.frame_index, 1);
        assert_eq!(g.designer.monster.frame_count(), 2);
        assert_eq!(g.designer.monster.name, "KEEP");
        assert_eq!(g.designer.monster.base_kind, 4);
        assert!(g.designer.monster.original);
        assert_eq!(g.designer.monster.severity, 4);
        assert_eq!(g.designer.monster.frame_speed, 7);
        assert_eq!(g.designer.monster.get_frame(0, 3, 3), 12);
        assert_eq!(
            g.designer.monster.get_frame(1, 10, 10),
            15,
            "the old frame-1 pixel is replaced by the imported art"
        );
        assert_eq!(
            g.designer
                .monster
                .get_frame(1, MONSTER_GRID / 2, MONSTER_GRID / 2),
            15
        );
        assert_eq!(g.designer.monster.get_frame(1, 0, 0), TRANSPARENT);
        assert_eq!(
            g.designer.message, "IMPORTED 1 FRAME AT FRAME 2",
            "unexpected message: {}",
            g.designer.message
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn spritesheet_import_starts_at_the_selected_frame_and_adds_frames() {
        let last = MONSTER_GRID - 1;
        let path = write_test_ppm(
            "CATACOMB_SHEET_IMPORT",
            MONSTER_GRID * 2,
            MONSTER_GRID,
            |x, y| {
                let local_x = x % MONSTER_GRID;
                let corner = (local_x == 0 || local_x == last) && (y == 0 || y == last);
                if corner {
                    [0, 0, 0]
                } else if x < MONSTER_GRID {
                    [255, 255, 255]
                } else {
                    [255, 0, 0]
                }
            },
        );

        let mut g = Game::new();
        g.open_designer();
        assert!(g.designer.monster.add_frame());
        g.designer.monster.set(1, 1, 14);
        g.designer.frame_index = 1;

        step(
            &mut g,
            1,
            &Input {
                dropped_file: Some(path.clone()),
                ..Default::default()
            },
        );

        assert_eq!(g.designer.frame_index, 1);
        assert_eq!(g.designer.monster.frame_count(), 3);
        assert_eq!(g.designer.monster.get_frame(0, 1, 1), 14);
        assert_eq!(
            g.designer
                .monster
                .get_frame(1, MONSTER_GRID / 2, MONSTER_GRID / 2),
            15
        );
        let red = custom_monster::PALETTE
            .iter()
            .position(|(_, color)| *color == crate::art::RED)
            .unwrap() as i8;
        assert_eq!(
            g.designer
                .monster
                .get_frame(2, MONSTER_GRID / 2, MONSTER_GRID / 2),
            red
        );
        assert_eq!(
            g.designer.message, "IMPORTED 2 FRAMES AT FRAME 2",
            "unexpected message: {}",
            g.designer.message
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn checked_original_monster_spawns_in_every_original_level() {
        let mut g = Game::new();
        let mut monster = CustomMonster::blank("BIG_ORIGINAL");
        monster.base_kind = 2;
        monster.original = true;
        monster.severity = 4;
        let mut huge = CustomMonster::blank("HUGE_ORIGINAL");
        huge.base_kind = 4;
        huge.original = true;
        huge.severity = 5;
        g.custom_monsters = vec![monster, huge];

        for i in 0..level::LEVEL_COUNT {
            let mut lvl = level::load_level(i).unwrap();
            let before = lvl.monsters.len();
            g.inject_source_monsters(&mut lvl, EditorSource::Original, i);
            assert!(
                lvl.monsters.len() > before,
                "original level {} did not receive the checked monster",
                i + 1
            );
            assert!(lvl.monsters.iter().any(|m| m.custom == Some(0)));
            assert!(
                lvl.monsters.iter().any(|m| m.custom == Some(1)),
                "severity 5 should still appear on dense original level {}",
                i + 1
            );
        }
    }

    #[test]
    fn original_checkbox_is_visible_after_returning_and_toggling_mode() {
        let mut g = Game::new();
        let mut monster = CustomMonster::blank("ORIGINAL_PREVIEW");
        monster.base_kind = 2;
        monster.original = true;
        monster.severity = 4;
        g.custom_monsters = vec![monster];

        // Returning from the designer rebuilds the title backdrop.
        g.open_designer();
        g.close_designer();
        assert_eq!(g.mode, Mode::Title);
        assert!(
            g.level.monsters.iter().any(|m| m.custom == Some(0)),
            "title backdrop should show the saved ORIGINAL monster"
        );

        // Switching sources rebuilds it again, so a monster checked only for
        // ORIGINAL disappears in WATABOU and comes back when toggled to ORIGINAL.
        g.watabou = true;
        step(
            &mut g,
            1,
            &Input {
                menu_toggle: true,
                ..Default::default()
            },
        );
        assert!(!g.watabou);
        assert!(
            g.level.monsters.iter().any(|m| m.custom == Some(0)),
            "switching back to ORIGINAL should refresh the monster preview"
        );

        g.start_new_game(g.title_choice);
        assert!(
            g.monsters.iter().any(|m| m.custom == Some(0)),
            "starting an ORIGINAL run should spawn the checked monster"
        );
    }

    #[test]
    fn designer_delete_refuses_originals_and_removes_saved_monsters() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "GAME_DELETE_TEST_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut monster = CustomMonster::blank(&name);
        monster.set(6, 6, 9);
        let path = custom_monster::save_custom_monster(&monster).unwrap();

        let mut g = Game::new();
        g.custom_monsters = custom_monster::load_custom_monsters();
        let index = g
            .custom_monsters
            .iter()
            .position(|m| m.name == name)
            .expect("newly saved monster should be in the pool");

        let delete = designer_action_center(DesignerAction::Delete);
        assert_eq!(
            designer_action_at(delete.0, delete.1),
            Some(DesignerAction::Delete)
        );

        g.open_designer();
        g.designer.template_index = 0;
        g.designer_activate(DesignerAction::Delete);
        assert_eq!(g.designer.message, "ORIGINAL MONSTERS CANNOT BE DELETED");
        assert!(
            path.exists(),
            "built-in deletion must not touch saved files"
        );

        g.designer.template_index = BUILTIN_MONSTER_COUNT + index;
        g.designer.selected_path = Some(path.clone());
        g.designer_activate(DesignerAction::Delete);
        assert!(
            g.designer.message.starts_with("DELETED"),
            "unexpected message: {}",
            g.designer.message
        );
        assert!(!path.exists(), "saved monster file should be removed");
        assert!(g.custom_monsters.iter().all(|m| m.name != name));
        let _ = std::fs::remove_file(path);
    }
}
