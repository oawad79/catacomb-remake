# Catacomb — Rust / Vulkan tribute

A playable replica of the 1989 Softdisk / PC Arcade game **Catacomb** by John
Carmack. It is written in Rust, renders through the [ash](https://crates.io/crates/ash)
Vulkan API, and runs the ten original shareware levels from decoded JSON grids
(`assets/original/level1.json` … `level10.json`). WATABOU mode adds a 500+
dungeon campaign built from larger Watabou layouts.

This is the original top-down Catacomb, not first-person Catacomb 3-D: the
arrows walk the player directly through 64x64 source mazes embedded in a
256x256 runtime map, and the original PC-speaker effects from
`assets/audio/sounds.json` play through the default audio device.

## Build and run

```sh
npm install
npx playwright install chromium
npm run build
cargo run --release
```

`npm run build` first refreshes the Watabou dungeon pool (see below), then runs
`cargo build --release`. Requirements: a Vulkan-capable GPU with up-to-date
drivers, Rust stable, Node.js 20+, npm and the `shaders/*.spv` files (already
committed; they are embedded with `include_bytes!`).

A plain `cargo build`/`cargo run` still works: `build.rs` embeds the ten
`assets/original/level*.json` grids and whatever `assets/watabou/*.json` files
are already present. WATABOU mode falls back to the original internal generator
only when its pool is empty.

## Controls

| Key | Action |
| --- | --- |
| Up / Down / Left / Right | Move and face that direction (combine keys for diagonals) |
| Alt + direction | Move without changing which way the player faces |
| Ctrl (hold, release) | Charge and fire the shot; a full charge fires a big shot |
| P / Space | Drink a healing potion |
| B | Cast the bolt spell |
| N / Enter | Cast the nuke spell (also confirms menus) |
| F11 | Toggle borderless fullscreen (also hides/restores window decorations on Linux) |
| Esc | Return to the splash (main menu), ask before returning to the menu (during play), or ask before exiting (on the splash) |
| Any key / mouse click (splash) | Dismiss the splash and show the main menu; Esc opens the exit confirmation |
| Up / Down (title) | Select a menu row |
| Left / Right (title) | Change the selected row (toggle mode or change level) |
| Up / Down (config) | Select `PAINT` or `BACK` |
| Left / Right / Fire (config) | Toggle paint, or return from `BACK` |
| Esc (config) | Return to the main menu |
| Up / Down (editor) | Move through the compact right-side settings panel |
| Left / Right (editor) | Change the focused source, template or size value |
| Enter / Fire (editor) | Activate the focused row (`SAVE`, `PLAY`, `BACK`) |
| Mouse click (editor panel) | Pick a brush from the palette or click a settings/action row |
| Mouse left / right (editor canvas) | Paint the selected brush / erase the tile and its objects |
| WASD (editor) | Pan the level canvas |
| Up / Down / Left / Right (designer) | Change the selected palette colour |
| Name row (designer) | Focus the name field for typing |
| Mouse left / right (designer canvas) | Paint the selected colour / erase a pixel in the current frame |
| Mouse click (designer frames) | Select a frame to edit; `+` duplicates the last frame, `x` removes the selected frame |
| Mouse click (designer speed) | Change animation speed from 1 (1 s/frame) to 8 (30 Hz) |
| Mouse click (designer templates) | Copy an original game monster or a saved monster into a new work-in-progress monster |
| Mouse click (designer options) | Toggle Original/Watabou auto-add or lower/raise severity |
| DELETE row (designer) | Delete the selected saved monster; original game monsters are read-only |
| IMAGE control (designer) | Open a native file dialog and import an image or spritesheet |
| Drop an image file (designer) | Import it directly into the currently selected 64x64 frame |
| Enter (designer) | Save the current monster |
| SOUND row (title / designer) | Open the PC-speaker sound generator |
| PRESET / PITCH / LENGTH (generator) | Pick a friendly preset, then tweak pitch and length without knowing note names |
| APPLY / Name / Advanced score (generator) | Build the preset into the draft, rename it, or edit raw note/divisor score |
| Up / Down (generator) | Select an original, preset, or saved sound from the list |
| Left / Right (generator) | Lower/raise the focused priority or tick count |
| PREVIEW / IMPORT / SAVE / ASSIGN / DELETE (generator) | Hear the draft, import an MP3 and convert it to a PC-speaker sound, store it as a new sound, attach it to the monster, or remove a saved sound |
| Enter (generator) | Save the current sound draft |
| Esc (designer / generator) | Return to the previous screen |
| Esc (editor / playtest) | Close the editor / return from a test run |

An interactive launch opens on an animated splash screen made from the game's
own EGA stone and sprites. Press any key or click a mouse button to dismiss it;
the dismissing input is swallowed, so the main menu appears without starting a
game by accident. Scripted and screenshot launches (see the environment table)
skip the splash.

Movement is direct, like the original: pressing left turns the player west and
walks west, pressing up walks north, and holding two arrows walks diagonally.
Diagonal speed is normalised to match the cardinal directions.

The title screen is a focused menu: Up / Down select a row and Left / Right
change the value on that row. The MODE row switches between `ORIGINAL` (the
bundled original level JSON assets) and `WATABOU` (layouts selected from the bundled
Watabou dungeon pool); the LEVEL row picks the starting level. In `ORIGINAL`
mode it selects one of the ten shipped levels. In `WATABOU` mode it selects any
of the 500+ fetched dungeons directly, so the number can reach `519` or more.
Every Watabou dungeon uses Large density, and its contents are deterministic:
no seed or size field is shown. Select CONFIG and press Fire or Enter to open
the paint settings: `PAINT` toggles between `CATACOMB` (the original stone
catacomb) and `FOREST` (one supplied pixel-art spruce stands over the woodland
floor; its gaps show grass and underbrush instead of stone walls), and `BACK`
returns
here. Paint is cosmetic only: level layouts,
collision, spawning and gameplay never change. Esc also returns here from
configuration. Select MONSTER and press Fire or Enter to open the sprite
designer. Select SOUND to open the PC-speaker sound generator, either to make a
standalone effect or to build a voice for a monster. Select START and press Fire
or Enter to begin.

Select EDITOR and press Fire or Enter to open the level editor. The compact
settings panel is on the right, with its rows stacked vertically in the same
order as Up/Down navigation: SOURCE, LEVEL, WIDTH, HEIGHT, SAVE, PLAY and BACK.
Each row shows its label above its value so long names never overlap. Brushes
are chosen from the clickable palette below those rows; arrow keys no longer
cycle them. It starts from a blank 64x64 level; the NEW source grows or shrinks
the width and height in 16-tile steps up to 256. The SOURCE row also loads copies
of an ORIGINAL level, a WATABOU dungeon or a previously saved CUSTOM level.
Bundled assets are never written to: they are decoded into an owned in-memory
level, and SAVE always writes a fresh file under `assets/custom/`. Mouse-left on
the canvas paints the selected brush (floor, walls, items, player start, goal
tiles, any of the eight monster kinds, or any monster saved in the designer).
Monsters are placed by their visible centre: clicking a tile puts the creature's
sprite there even when its original spawn token has to start several tiles up
and left to hold a large footprint; mouse-right erases the tile together with
any monster or goal on it. WASD pans large maps, and PLAY runs the current level
without advancing the campaign. Custom monsters appear after the built-in brushes
in the palette and are selected by clicking their icon; their artwork is drawn
in the editor and while playtesting, while their gameplay behaviour comes from
the selected base monster. Esc returns from a test run to the editor,
and Esc in the editor returns to this menu.

Select MONSTER on the main menu to open the pixel-art designer. It shows a 64x64
canvas drawn with 4-pixel design cells, so it has sixteen times the detail of the
original 16x16 editor while keeping the same on-screen size. A grid line marks every
eighth cell, transparent pixels show a checkerboard, and a 17-swatch palette
offers X/eraser plus the full 16-colour EGA set. A live preview plays the whole
animation, and a template grid lists the eight original game monsters first,
followed by one slot per saved monster, regardless of its frame count. Controls
are flat terminal-style text with a thin rule under the focused or hovered item;
there are no raised boxes. The name field spans the top, the behavior selector
and DELETE share the next row, the SOUND selector sits just below them, and
SAVE / CLEAR / LOAD / IMAGE / BACK form one tight row near the bottom. Destructive
items are red, and hovering lights up the text instead of a plastic-looking face.
Left-click paints, right-click erases, and the eraser can also be selected from
the palette.

The FRAMES strip below the canvas can hold up to eight frames. Click a thumbnail
to make it the frame you paint; clicking `+` duplicates the last frame and `x`
removes the selected one (at least one frame always remains). The SPEED arrows
set a 1..8 rank: 1 holds each frame for a full second for slow animation,
while 8 switches at the original game's 30 Hz. Duplicating first makes it
easy to draw a walk cycle by moving a limb or changing a colour one frame at a
time. Importing an image writes into the selected frame (and the following
frames for a spritesheet), adding frames as needed while preserving the rest of
the monster. Saved monsters animate with this timing in the level editor and
during play; the original monsters keep their four-direction, four-stage walk art.

The two checkboxes under the canvas control where the saved monster appears:
ORIGINAL adds it automatically to bundled original levels, and WATABOU adds it
to levels drawn from the Watabou pool. Both may be checked. Spawns are injected
into the freshly loaded in-memory level, so the shipped JSON assets are never
rewritten. The `SEVERITY < >` control next to them sets a 1..5 rank: higher
severity means more hit points, more contact damage, faster movement, a larger
collision footprint, a larger rendered sprite, and more injected spawns. These settings
are stored in the monster's JSON file alongside its artwork and behaviour.

Click NAME and type to rename the monster (Enter saves), click BEHAVIOR to cycle
through the eight original monster kinds that supply its speed, damage, shooting
and footprint, and click SOUND to open the generator. The generator can assign
separate sounds for DETECT (monster sees the player), CHASE (monster starts
running after the player), HIT (monster hits the player), or SIGNATURE (legacy
attack/hit voice). Empty state slots fall back to the original event sound.
Click LOAD to cycle through previously saved sprites. Clicking an original
monster template copies it into the canvas under a `*_COPY` name so you can save a
new variant. Clicking a saved custom monster template loads it for editing; change
its configs/art and click SAVE to update that selected monster. Larger originals
are sampled down to the 64x64 designer grid. IMAGE opens a native file dialog (PNG,
JPEG, BMP, GIF, TGA, WebP
and PNM); you can also drag an image file onto the window. Imports replace the
currently selected frame, leaving the name, behaviour, source flags, severity,
speed and other frames intact; a spritesheet fills that frame and the following
ones, adding frames up to eight. Images whose width and height are both multiples
of 64 are sliced into 64x64 cells from left to right and top to bottom; other
images become one frame scaled to 64x64. Resampling is nearest-neighbour and
every pixel maps to the nearest EGA colour. Transparent pixels stay empty, and a
flat, uniform corner colour is also treated as a background so JPEG/BMP sprites
work without an alpha channel. Clicking a saved custom monster template loads it
for editing; SAVE then updates that selected monster file. New monsters (or copies
from original templates) are saved as fresh version-3 JSON files under
`assets/custom/monsters/` without overwriting existing files. The new or updated
monster is immediately available as an editor brush and in the template grid, up to
16 at a time. Older files still load: version-1 16x16 pixels expand 4x and
version-2 32x32 frames expand 2x into the current grid. They are written as
version 3 when saved. Saved monsters use the same EGA colours as the
original artwork and keep transparent pixels empty, so the level floor shows
through them.

The SOUND generator uses the same flat text controls. Its left side draws the
current divisor stream as a pitch waveform; its right side lists the 18 original
`SOUNDS.CAT` effects, friendly PC-speaker presets (including DOOM-style inspired
approximations, not original Doom audio assets), and any saved custom sounds.
Clicking a row loads it into the draft (originals and presets are read-only
templates until saved as a custom sound), and PREVIEW plays the draft without
writing a file. IMPORT opens an MP3 file (or drop an MP3 into the sound designer) and converts
it into a monophonic PC-speaker divisor sequence you can preview, tweak, save, or
assign.

For users who do not know note names, the EASY PRESET row provides ready-made
game sounds. Pick a preset, adjust PITCH and LENGTH, and click APPLY to build a
draft you can preview, rename, save, or assign. Advanced users can still edit the
raw score directly, such as `A4:4, -:2, C#5:8, 1804:2`: note names are
equal-tempered (with `#`/`b`), `-`, `R` or `REST` is silence, a bare number is a
raw PIT divisor, and the number after `:` repeats that step. The generator
compiles each step into a 16-bit 8253 divisor (`1,193,182 / frequency` Hz) and
appends the original `65535` end marker. PRIORITY defaults to 128 and ranges to
255; a higher-priority sound interrupts a quieter one, while TICKS PER DIVISOR
(1..8) controls how long each divisor is held.

SAVE writes a fresh version-1 file under `assets/custom/sounds/` and never
overwrites an existing name (`NAME_2.json`, `NAME_3.json`, …). A file is small and
human-readable:

```json
{"version":1,"title":"MY MONSTER","priority":128,"samples":1,
 "score":"A4:2, -, C5:2","data":[2712,2712,0,2280,2280,65535]}
```

When the generator is opened from the monster designer, use TARGET to choose which
monster slot to edit: DETECT, CHASE, HIT, or SIGNATURE. SAVE assigns the new sound
to the selected target, and ASSIGN can attach any selected original or saved custom
sound. Presets are templates: preview them, APPLY/tweak them, then SAVE to create a
custom sound before assigning. The monster JSON stores the legacy `sound`/`custom_sound`
fields plus optional per-state fields (`detect_*`, `chase_*`, `hit_*`), so assigned
voices survive saving and reloading. If a state slot is empty, the game uses the
original event sound for that state. DELETE removes one exact saved sound file;
original and preset rows cannot be deleted.

Draw custom creatures facing right: during play the renderer mirrors the frame
whenever the monster steps west, so left and right movement visibly turn the
sprite. Vertical movement keeps the unmirrored frame, and editor thumbnails always
show the artwork as drawn.

Click a saved monster in TEMPLATES and then click DELETE to remove it from disk;
the remaining saved monsters shift up and the title/editor previews refresh. The
first eight template slots are the original game monsters and are read-only —
selecting one and clicking DELETE reports that originals cannot be deleted.
Pressing Esc during a run pauses the game and asks `RETURN TO MAIN MENU?`; Enter or
Fire confirms and returns here, Esc cancels. On the main menu Esc returns to the
splash. On the splash Esc asks `EXIT THE GAME?`; Enter or Fire closes the window,
Esc cancels. If the main menu is left untouched for one minute
the game plays a scripted demo; any input cancels it and returns to the title.

## What is implemented

- Original level JSON grids, decoded from the shareware `.CAT` files at export
  time and embedded unchanged at the origin of the larger runtime map.
- WATABOU campaign mode: 500+ unique layouts exported at build time from
  [Watabou's One Page Dungeon Generator](https://watabou.github.io/one-page-dungeon/)
  by `tools/fetch_watabou_dungeons.mjs`. A headless Chromium visits
  `?seed=<N>&export=json` for many seeds, captures the app's own JSON download
  and keeps only dungeons with a distinct room/door/column/water geometry
  fingerprint. The Rust side scales each export by the largest integer factor
  that fits the 256x256 runtime map (2x for the largest layouts, up to 4x for
  compact ones), carves the scaled room interiors and door squares, and leaves
  Watabou doorways open by default. At most one door on the start-to-exit route
  becomes a locked original door run, with exactly one key placed in the start
  room so it is always reachable before the door. It places the exit in the
  `ending` room and starts the player in the farthest room. The start room stays
  free of creatures, and each campaign level uses the same monster count as its
  original counterpart: 15, 30, 39, 37, 42, 42, 34, 58, 38 and 64 enemies.
  Their kinds follow the start-to-exit route: goblins and skeletons first,
  ogres and gargoyles in the middle, and dragons reserved for rooms genuinely
  close to the exit, with a hard cap on heavy spawns. Every dungeon uses Large
  item density; the LEVEL
  row picks the pool entry and its contents are derived only from that index.
  Toggle it from the title screen or set
  `CATACOMB_WATABOU=1` before launch. The previous internal generator is
  retained only as a fallback when no assets have been fetched.
- Source-accurate tile semantics: solid walls, cracked walls destroyed by
  shots, key doors, potions, scrolls, keys, chests, teleporters and secret
  gates.
- Teleporter goals read the two warp digits beneath each portal, exactly as
  the original `levelcleared` does; `0` advances to the next level.
- The original monster kinds with their released-source statistics
  (goblins, skeletons, ogres, gargoyles, dragons, turbo-ogres and two
  stationary gun types) and their **original sprites**, extracted from the
  same `CATACOMB.EXE` character set as the player. Every walking monster has
  four directions x four stages, selected by `dir * 4 + stage` while it walks;
  the guns use their single fixed frame. Monster collision, shots and touch
  damage use the full sprite footprint.
- Player body meter (13 pips), potions, bolt and nuke spells, charge/big
  shot, score and per-level progression. ORIGINAL mode ends after level 10;
  WATABOU mode ends after the whole fetched pool.
- 640x400 virtual framebuffer scaled with nearest-neighbour sampling to fill
  the whole window or fullscreen monitor, so the EGA look survives at any
  resolution without black bars or a frame around the screen.
- Runtime-generated EGA artwork and an `font8x8` bitmap font atlas; HUD,
  title screen, death/level-complete/victory screens and the attract demo.
- The player is drawn with the **original 16x16 sprite**, extracted from the
  EGA character set embedded in `CATACOMB.EXE` (char tiles 256..319): four
  facings (N/E/S/W) and four stages (two walk frames, attack, hurt), exactly
  as `OBJECTS.C` and `CAT_PLAY.C` index them.
- The player's missiles are the original EGA fireballs too: the 8x8 `shot`
  (tiles 154..161) and 2x2 `bigshot` (tiles 448..479), each with four facings
  and two animation frames. Small shots alternate between the wizard's two
  sides on every shot, just like `playshoot()`'s `side ^= 1`. A big shot is not
  an infinite beam: it kills up to five small monsters or two larger ones and
  then vanishes, while a dragon has a 50% chance of dying outright and always
  stops the missile. Monster missiles reuse the same fireball sprites, facings
  and two-frame animation.
- The eight monster types are drawn from the original EGA tiles too: goblin
  (tiles 320..383), skeleton (384..447), ogre (512..655), gargoyle (683..938),
  dragon (987..1386), plus the two guns (504..507 and 508..511). These are the
  shareware `OLDCAT.C` bases that match the bundled original level assets; the
  later `CATACOMB II` bases shift every 3x3+ frame into unrelated tiles and
  assemble the dragon upside down. The shareware set has no turbo-ogre, so that
  compatibility slot reuses the ogre art. Frames are packed into a
  40x40-pixel region of the same texture atlas, so they stay one draw call.
- Monsters take discrete one-tile steps, exactly like the original `walk()`:
  the walk frame flips only when a step succeeds. Dormant monsters no longer
  stand still: they patrol at a slower cadence, usually following a BFS search
  toward the player, so the dungeon feels alive before anything is on screen.
  Like the source's `doinactive`/`doactive`, a monster latches `active` when it
  enters the view and keeps chasing after the player breaks line of sight,
  deactivating only once it leaves the wider scroll window. Alerted monsters
  use the same distance field to route around walls instead of pressing into
  them, with the original greedy direction order kept as a fallback. Step rates
  use 85% of the original 30 Hz cadence while chasing and about 38% while
  searching; gargoyles/dragons fire roughly every 0.35s/0.65s once alerted.
  Large monsters test their whole leading edge, so they cannot squeeze through
  one-tile gaps.
- The player's collision footprint covers the whole 2x2-tile sprite: monsters
  and touch damage hit any part of the wizard, not just his centre tile. The
  narrow wall-collider is kept separate so the original's one-tile gaps and
  doors remain passable.
- The 18 original PC-speaker effects, exported from `SOUNDS.CAT` into
  `assets/audio/sounds.json` and synthesised as square waves with the same
  priorities and timing. Set `CATACOMB_MUTE=1` to silence them.
- An in-game level editor with a selectable 16..256 tile size (in 16-tile steps),
  mouse painting and erasing, all eight monster spawn brushes, player-start and
  goal placement, and templates cloned from original, Watabou or saved custom
  levels. Original and Watabou asset files are read-only; saves go to
  `assets/custom/NAME.json` and never overwrite an existing file (`NAME_2.json`,
  `NAME_3.json`, …). Custom levels use a version-2 JSON format that stores the
  tile bounds, player start, goals, monsters and cell scale.
- A pixel-art monster designer with a 64x64 canvas, transparent eraser, full EGA
  palette, up to eight animation frames with a 1..8 speed control, clear/load/save/delete
  controls, image/spritesheet import and an animated live preview. Imports fill
  the selected frame (and the following frames for a spritesheet) without
  discarding the rest of the monster. The template grid starts with the eight
  original monster sprites (including their original walk frames), followed by
  saved monsters; clicking one creates an editable copy. Saves go to
  `assets/custom/monsters/NAME.json` in a version-3 format that stores every
  frame, the playback speed and the selected signature sound (also
  non-overwriting); legacy version-1 and version-2 files load upscaled with the
  default hit sound. Saved monsters become editor brushes automatically and
  cycle their frames during play; right-facing artwork is mirrored when the
  creature steps west. Selecting a saved thumbnail and clicking DELETE removes
  that file, while the original game monsters remain read-only. A custom monster
  pairs the drawn frames with one of the eight original behaviours and either a
  built-in or a generated PC-speaker voice, played when it attacks or is hit; the
  editor stores the custom sprite index on the spawn token so test plays and
  custom levels keep the artwork. Original and Watabou checkboxes auto-add the
  monster to levels from those sources, and a 1..5 severity raises its damage,
  speed, footprint, sprite size and spawn count.
- A PC-speaker sound generator with flat text controls, a pitch waveform and an
  editable note-score language (`A4:4, -:2, C#5:8, 1804:2`). It compiles notes and
  raw divisors into the original 16-bit PIT stream, previews drafts instantly,
  and saves non-overwriting version-1 JSON files under `assets/custom/sounds/`.
  Priority, tick length, preview, assign and delete are all available; original
  effects can be used as templates but are never modified. Opening it from the
  monster designer lets TARGET assign DETECT, CHASE, HIT, or SIGNATURE sounds;
  empty state slots fall back to the original event sound.

## Project layout

| Path | Contents |
| --- | --- |
| `src/level.rs` | Original JSON grid loader, Watabou scaling/rasterisation, tile predicates, goal/monster parsing, editor JSON and custom-level files |
| `src/game.rs` | Simulation, progression, title/config screens, level-editor, monster-designer and sound-generator state |
| `src/audio.rs` | `sounds.json` loader and PC-speaker mixer (`cpal`), including generated sound ids |
| `src/custom_sound.rs` | Note-score compiler and non-overwriting custom sound JSON files |
| `src/custom_monster.rs` | Custom monster frames, EGA palette, version-3 JSON with legacy loading and non-overwriting saves |
| `src/render.rs` | Virtual-resolution quad builder, screen drawing, editor panel, monster designer and sound generator |
| `src/art.rs` | Procedural EGA tiles, sprites and font atlas |
| `src/player_art.rs` | Original player sprite frames lifted from `CATACOMB.EXE` |
| `src/shot_art.rs` | Original small/big fireball frames from `CATACOMB.EXE` |
| `src/monster_art.rs` | Original monster frames (all eight kinds) from `CATACOMB.EXE` |
| `src/gfx.rs` | Vulkan instance/device/swapchain/pipeline and GPU readback |
| `src/main.rs` | winit event loop, key/mouse mapping, attract-mode timer |
| `tools/fetch_watabou_dungeons.mjs` | Playwright build-time fetcher/deduplicator for Watabou JSON exports |
| `tools/export_original_levels.py` | Converts the shareware `LEVEL*.CAT` files into decoded level JSON |
| `tools/export_sounds.py` | Converts the original `SOUNDS.CAT` SPK table into decoded sound JSON |
| `assets/original/` | Ten `levelN.json` grids with the original 64x64 tile ids |
| `assets/audio/` | `sounds.json` with the 18 decoded PC-speaker effects |
| `assets/watabou/` | 500+ unique `dungeon_<seed>.json` files plus a geometry-hash manifest |
| `assets/custom/` | Runtime home for editor saves (created on first save) |
| `assets/custom/sounds/` | Runtime home for generated PC-speaker sound JSON files |
| `assets/custom/monsters/` | Runtime home for saved 64x64 animated designer monsters (created on first save) |
| `build.rs` | Embeds both JSON asset sets into the binary at compile time |
| `tools/` | Python analysis helpers for the original level data |

## Watabou dungeon pool

The WATABOU campaign does not generate dungeons at runtime. `npm run
fetch-dungeons` downloads at least 512 geometry-unique JSON exports into
`assets/watabou/` and writes `manifest.json` with each file's seed and geometry
fingerprint. The fingerprint covers floor cells, doors, columns and water after
normalising away the generator canvas offset; generated names and stories are
ignored. Large layouts are kept: anything up to 254 cells per side is accepted
and scaled into the 256x256 runtime map by the Rust loader. Re-running the
script is incremental: it scans existing JSON files, removes invalid ones and
only fetches enough new seeds to reach the requested count.

Useful variations:

```sh
npm run fetch-dungeons -- --count 600
npm run fetch-dungeons -- --fresh --concurrency 8
npm run fetch-dungeons:smoke
npm run build
```

Dungeon layouts are generated by Watabou's One Page Dungeon Generator and are
used here as game data. The Catacomb art, audio and gameplay code in this
repository are separate from that generator.

## Notes on the original data

- Original levels are stored as decoded row-major 64x64 tile-id grids in
  `assets/original/levelN.json`. `tools/export_original_levels.py` produced them
  from the shareware `.CAT` RLE stream, where a byte `< 0x80` starts a run of
  `byte + 3` copies of the next byte and a byte `>= 0x80` copies `byte - 0x7F`
  literal bytes. The game no longer reads binary level files.
- Level tiles are row-major 64x64. `0x80` is floor, `0x81..0x87` solid walls,
  `0x88..0x91` cracked walls, `0x92..` object tokens (monsters, items, goals).
- Hidden wall messages (for example “abandon hope / all ye who enter” on level
  one) are lowercase letter tiles embedded in the wall blocks.

The original executable's background tiles are redrawn procedurally in the
16-colour EGA palette. Every character sprite — the player, his missiles and
all eight monster types — is stored byte-for-byte in `src/player_art.rs`,
`src/shot_art.rs` and `src/monster_art.rs`. They live in the EGA character set
embedded in `CATACOMB.EXE` as 8x8 planar tiles (32 bytes each, plane-major,
MSB leftmost); frames are blocks indexed
`firstchar + size * size * ((dir & dirmask) * stages + stage)`. Transparency is
recovered by flood-filling from the frame border through pixels that match the
floor tile `0x80`, because the sprites reuse the floor's EGA colours. The
largest frame is the dragon at 5x5 tiles (40 pixels), so monster frames are
padded into 40x40 cells in a second region of the same 1024x1024 atlas.

## Development helpers

Set these environment variables before running for reproducible captures:

| Variable | Effect |
| --- | --- |
| `CATACOMB_SHOT=path.ppm` | Capture the framebuffer with GPU readback and exit |
| `CATACOMB_SHOT_FRAME=N` | Frame to capture (default 90) |
| `CATACOMB_AUTOPLAY=N` | Start on level `N` with the capture autopilot |
| `CATACOMB_DEMO=1` | Start the scripted gameplay autopilot from the title |
| `CATACOMB_WATABOU=1` | Start the title picker in WATABOU mode (`CATACOMB_PROCEDURAL=1` is a legacy alias) |
| `CATACOMB_THEME=forest` | Start with the FOREST paint selected (`CATACOMB_THEME=catacomb` is the default) |
| `CATACOMB_START=x,y` | Place the player on an exact tile |
| `CATACOMB_FIXED_DT=1` | Run at a fixed 1/60 s simulation step |
| `CATACOMB_DEBUG=1` | Print mode, player/camera, entity and vertex counts |
| `CATACOMB_DUMP_ART=dir` | Dump the generated atlas/font as PPM and exit |
| `CATACOMB_DUMP_QUADS=file` | Write the frame-89 draw list as text |
| `CATACOMB_MUTE=1` | Disable audio output |
| `CATACOMB_VALIDATION=1` | Enable the Vulkan validation layer when available (prints swapchain/pipeline diagnostics; useful on Linux) |

If no hardware Vulkan driver is available, the renderer falls back to a CPU
driver such as Mesa's lavapipe/llvmpipe instead of refusing to start. A plain
`cargo run --release` still prefers discrete, then integrated, GPUs.

Run the test suite with `cargo test`.
