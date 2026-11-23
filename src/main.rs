//! Catacomb — a Rust/Vulkan tribute to the 1989 Softdisk classic.

// The Vulkan code follows the pre-2024 style: every `unsafe fn` body is an
// unsafe context. Keep that style rather than wrapping each ash call.
#![allow(unsafe_op_in_unsafe_fn)]

mod art;
mod audio;
mod custom_monster;
mod custom_sound;
mod game;
mod gfx;
mod level;
mod monster_art;
mod player_art;
mod render;
mod shot_art;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

#[derive(Default)]
struct Held {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    strafe: bool,
    fire: bool,
    potion: bool,
    bolt: bool,
    nuke: bool,
    /// Editor camera panning (WASD). Arrow keys stay reserved for menus.
    pan_left: bool,
    pan_right: bool,
    pan_up: bool,
    pan_down: bool,
    mouse_left: bool,
    mouse_right: bool,
}

#[derive(Default)]
struct Edges {
    fire: bool,
    start: bool,
    escape: bool,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    mouse_pressed: bool,
    /// Printable character and Backspace edge used by monster naming.
    typed: Option<char>,
    backspace: bool,
    /// File dropped onto the window, imported by the monster designer.
    dropped_file: Option<PathBuf>,
}

/// Any real input counts as "touching" the title screen. This must include
/// every menu edge, not just gameplay keys, or menu interaction would still
/// let the idle timer expire and launch the demo.
fn input_activity(input: &game::Input) -> bool {
    input.any_pressed()
}

struct State {
    // Fields are dropped in declaration order. `Gfx` owns a Vulkan surface
    // created from the window, so it must be destroyed before the window;
    // otherwise Linux drivers can dereference a dead native handle on exit.
    gfx: gfx::Gfx,
    window: Arc<Window>,
    game: game::Game,
    batch: render::Batch,
    audio: Option<audio::Audio>,
    last: Instant,
    held: Held,
    edges: Edges,
    fullscreen: bool,
    /// Decoration state to restore when leaving fullscreen. Some Linux WMs
    /// keep drawing borders for a borderless fullscreen window unless
    /// decorations are explicitly disabled too.
    decorated_before_fullscreen: bool,
    /// Advance the simulation by a fixed step instead of wall-clock time.
    /// Screenshot runs and headless checks want deterministic frames.
    fixed_step: bool,
    /// Autopilot used by the screenshot tooling: drives the player around,
    /// charges and releases shots so frames show real gameplay.
    demo: bool,
    /// Seconds spent idle on the title screen; starts the attract demo.
    idle: f32,
    frame_no: u32,
    /// Last cursor position in physical window pixels, if inside the window.
    /// Keeping the raw position lets the frame remap it with the current
    /// swapchain extent, so a resize/F11 toggle cannot desync clicks from tiles.
    cursor: Option<PhysicalPosition<f64>>,
}

/// Convert a physical window pixel position to the virtual 640x400 space the
/// renderer draws in. `Gfx` stretches the layout independently over the
/// swapchain, so the inverse is two scale factors. The mapping is done at frame
/// time with the *current* extent, not when the event arrives.
fn virtual_cursor(position: PhysicalPosition<f64>, extent: (u32, u32)) -> (f32, f32) {
    let (w, h) = extent;
    (
        position.x as f32 / w.max(1) as f32 * game::VIRTUAL_W,
        position.y as f32 / h.max(1) as f32 * game::VIRTUAL_H,
    )
}

impl State {
    fn new(window: Arc<Window>) -> State {
        let atlas = art::build_atlas();
        let font = art::build_font();
        if let Ok(dir) = std::env::var("CATACOMB_DUMP_ART") {
            let dir = PathBuf::from(dir);
            let _ = art::dump_ppm(
                &dir.join("atlas.ppm").to_string_lossy(),
                &atlas.texture,
                art::ATLAS_SIZE,
                art::ATLAS_SIZE,
            );
            let _ = art::dump_ppm(
                &dir.join("font.ppm").to_string_lossy(),
                &font.texture,
                font.width,
                font.height,
            );
            std::process::exit(0);
        }
        let gfx = gfx::Gfx::new(
            &window,
            &atlas.texture,
            art::ATLAS_SIZE,
            &font.texture,
            font.width,
            font.height,
        )
        .expect("failed to initialise Vulkan");
        println!(
            "catacomb: {}x{} swapchain, {} original levels loaded",
            gfx.extent().0,
            gfx.extent().1,
            level::LEVEL_COUNT
        );
        let mut game = game::Game::new();
        // Optional scripted entry into Watabou mode: useful for captures and
        // headless checks without having to drive the title menu.
        if std::env::var_os("CATACOMB_WATABOU").is_some()
            || std::env::var_os("CATACOMB_PROCEDURAL").is_some()
        {
            game.watabou = true;
        }
        // Optional scripted paint override, matching the config screen toggle.
        if let Ok(theme) = std::env::var("CATACOMB_THEME") {
            if theme.eq_ignore_ascii_case("forest") {
                game.set_theme(game::PaintTheme::Forest);
            }
        }
        let autoplay = std::env::var("CATACOMB_AUTOPLAY").ok();
        if let Some(v) = &autoplay {
            if let Ok(n) = v.parse::<usize>() {
                game.start_new_game(n.saturating_sub(1).min(game.max_level_index()));
            }
        }
        // Debug tooling: drop the player on an exact tile so captures can show
        // a specific door, cracked wall or teleporter.
        if let Ok(v) = std::env::var("CATACOMB_START") {
            let mut it = v.split(',');
            if let (Some(x), Some(y)) = (it.next(), it.next()) {
                if let (Ok(x), Ok(y)) = (x.trim().parse::<i32>(), y.trim().parse::<i32>()) {
                    if game.mode == game::Mode::Title {
                        game.start_new_game(0);
                    }
                    game.player.x = x as f32 + 0.5;
                    game.player.y = y as f32 + 0.5;
                    game.update_camera(1.0);
                }
            }
        }
        let demo = std::env::var_os("CATACOMB_DEMO").is_some();
        if demo && game.mode == game::Mode::Title {
            game.start_new_game(0);
        }
        // Captures need reproducible timing: the window runs unthrottled and
        // can otherwise tick thousands of times a second.
        let scripted = autoplay.is_some()
            || std::env::var_os("CATACOMB_START").is_some()
            || demo
            || std::env::var_os("CATACOMB_SHOT").is_some()
            || std::env::var_os("CATACOMB_FIXED_DT").is_some();
        let fixed_step = scripted
            || std::env::var_os("CATACOMB_SHOT").is_some()
            || std::env::var_os("CATACOMB_FIXED_DT").is_some();
        // Scripted/screenshot launches go straight to the requested screen. An
        // interactive launch opens on the splash and waits for a click or key.
        if !scripted && game.mode == game::Mode::Title {
            game.splash = true;
        }
        State {
            window,
            gfx,
            game,
            batch: render::Batch::default(),
            audio: audio::Audio::new(),
            last: Instant::now(),
            held: Held::default(),
            edges: Edges::default(),
            fullscreen: false,
            decorated_before_fullscreen: true,
            fixed_step,
            demo,
            idle: 0.0,
            frame_no: 0,
            cursor: None,
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _el: &ActiveEventLoop) {
        let pressed = event.state == ElementState::Pressed;
        if let Key::Named(NamedKey::Escape) = event.logical_key {
            if pressed && !event.repeat {
                self.edges.escape = true;
            }
            return;
        }
        if let Key::Named(NamedKey::F11) = event.logical_key {
            if pressed && !event.repeat {
                if self.fullscreen {
                    self.window.set_fullscreen(None);
                    self.window
                        .set_decorations(self.decorated_before_fullscreen);
                } else {
                    self.decorated_before_fullscreen = self.window.is_decorated();
                    // Borderless fullscreen alone is not enough on every Linux
                    // WM: some keep the server- or client-side border when only
                    // the fullscreen state changes. Disable decorations as
                    // well, then restore them when leaving fullscreen.
                    self.window.set_decorations(false);
                    self.window
                        .set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
                self.fullscreen = !self.fullscreen;
            }
            return;
        }

        // Both designers own typing and their own arrow/Enter shortcuts. Keep
        // them out of the gameplay key map so letters such as N do not fire items.
        if matches!(
            self.game.mode,
            game::Mode::MonsterDesigner | game::Mode::SoundDesigner
        ) {
            if pressed && !event.repeat {
                if let Key::Character(c) = &event.logical_key {
                    self.edges.typed = c.chars().next();
                }
                if matches!(event.logical_key, Key::Named(NamedKey::Backspace)) {
                    self.edges.backspace = true;
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    use winit::keyboard::KeyCode as K;
                    match code {
                        K::ArrowUp => self.edges.up = true,
                        K::ArrowDown => self.edges.down = true,
                        K::ArrowLeft => self.edges.left = true,
                        K::ArrowRight => self.edges.right = true,
                        K::Enter | K::NumpadEnter => self.edges.start = true,
                        _ => {}
                    }
                }
            }
            return;
        }

        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        use winit::keyboard::KeyCode as K;
        match code {
            K::ArrowLeft => {
                self.held.left = pressed;
                if pressed && !event.repeat {
                    self.edges.left = true;
                }
            }
            K::ArrowRight => {
                self.held.right = pressed;
                if pressed && !event.repeat {
                    self.edges.right = true;
                }
            }
            K::ArrowUp => {
                self.held.up = pressed;
                if pressed {
                    self.edges.up = true;
                }
            }
            K::ArrowDown => {
                self.held.down = pressed;
                if pressed {
                    self.edges.down = true;
                }
            }
            K::AltLeft | K::AltRight => self.held.strafe = pressed,
            K::ControlLeft | K::ControlRight => {
                self.held.fire = pressed;
                if pressed {
                    self.edges.fire = true;
                }
            }
            K::KeyP | K::Space => {
                if pressed && !event.repeat {
                    self.held.potion = true;
                }
            }
            K::KeyB => {
                if pressed && !event.repeat {
                    self.held.bolt = true;
                }
            }
            K::KeyN | K::Enter => {
                if pressed && !event.repeat {
                    self.held.nuke = true;
                    self.edges.start = true;
                }
            }
            // Editor panning. These deliberately do not set menu edges, so
            // arrows can still navigate editor rows while WASD moves the view.
            K::KeyA => self.held.pan_left = pressed,
            K::KeyD => self.held.pan_right = pressed,
            K::KeyW => self.held.pan_up = pressed,
            K::KeyS => self.held.pan_down = pressed,
            _ => {}
        }
    }

    fn demo_input(&self, input: game::Input) -> game::Input {
        let f = self.frame_no;
        // Walk a four-way loop, turning early when the way ahead is solid so
        // capture runs always show movement instead of a wall bump.
        let dirs = [(0.0f32, -1.0f32), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
        let mut d = ((f / 45) % 4) as usize;
        let p = &self.game.player;
        let blocked = |d: usize| {
            let (dx, dy) = dirs[d];
            self.game.level.is_solid(
                (p.x + dx * 0.8).floor() as i32,
                (p.y + dy * 0.8).floor() as i32,
            )
        };
        if blocked(d) {
            d = (d + 1) % 4;
        }
        game::Input {
            up: d == 0,
            down: d == 2,
            left: d == 3,
            right: d == 1,
            strafe: false,
            // Charge for a while, release, charge again.
            fire: (f % 96) < 48,
            potion: false,
            bolt: f % 720 == 300,
            nuke: false,
            fire_pressed: false,
            start_pressed: self.game.mode != game::Mode::Playing,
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
            // A dropped image also cancels attract mode; keep the edge so the
            // designer can still import it on the next update.
            dropped_file: input.dropped_file,
            editor_pan_x: 0.0,
            editor_pan_y: 0.0,
        }
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = if self.fixed_step {
            1.0 / 60.0
        } else {
            (now - self.last).as_secs_f32().min(0.1)
        };
        self.last = now;

        let fire_pressed = std::mem::take(&mut self.edges.fire);
        let start_pressed = std::mem::take(&mut self.edges.start);
        let escape_pressed = std::mem::take(&mut self.edges.escape);
        let menu_up = std::mem::take(&mut self.edges.up);
        let menu_down = std::mem::take(&mut self.edges.down);
        let menu_left = std::mem::take(&mut self.edges.left);
        let menu_right = std::mem::take(&mut self.edges.right);
        let mouse_pressed = std::mem::take(&mut self.edges.mouse_pressed);
        let typed = self.edges.typed.take();
        let backspace = std::mem::take(&mut self.edges.backspace);
        let mut input = game::Input {
            up: self.held.up,
            down: self.held.down,
            left: self.held.left,
            right: self.held.right,
            strafe: self.held.strafe,
            fire: self.held.fire,
            potion: std::mem::take(&mut self.held.potion),
            bolt: std::mem::take(&mut self.held.bolt),
            nuke: std::mem::take(&mut self.held.nuke),
            fire_pressed,
            start_pressed,
            menu_up,
            menu_down,
            menu_toggle: menu_left || menu_right,
            menu_delta: menu_right as i32 - menu_left as i32,
            escape_pressed,
            mouse_pos: self
                .cursor
                .map(|position| virtual_cursor(position, self.gfx.extent())),
            mouse_left: self.held.mouse_left,
            mouse_right: self.held.mouse_right,
            mouse_pressed,
            typed,
            backspace,
            dropped_file: self.edges.dropped_file.take(),
            editor_pan_x: self.held.pan_right as i32 as f32 - self.held.pan_left as i32 as f32,
            editor_pan_y: self.held.pan_down as i32 as f32 - self.held.pan_up as i32 as f32,
        };
        // The designer's IMAGE button only raises a request inside the game;
        // opening a native dialog here keeps synchronous OS UI out of the
        // simulation and feeds the chosen path back through the normal input.
        if std::mem::take(&mut self.game.designer.import_requested)
            && self.game.mode == game::Mode::MonsterDesigner
        {
            let picked = rfd::FileDialog::new()
                .add_filter(
                    "Images",
                    &[
                        "png", "jpg", "jpeg", "bmp", "gif", "tga", "webp", "pnm", "ppm",
                    ],
                )
                .pick_file();
            if let Some(path) = picked {
                input.dropped_file = Some(path);
            } else {
                self.game.designer.message = "IMAGE IMPORT CANCELLED".to_string();
            }
        }
        if std::mem::take(&mut self.game.sound_designer.import_requested)
            && self.game.mode == game::Mode::SoundDesigner
        {
            let picked = rfd::FileDialog::new()
                .add_filter("Audio", &["mp3"])
                .pick_file();
            if let Some(path) = picked {
                input.dropped_file = Some(path);
            } else {
                self.game.sound_designer.message = "AUDIO IMPORT CANCELLED".to_string();
            }
        }
        // Record activity before any scripted demo input replaces the real
        // keyboard state, otherwise the demo would keep its own idle timer
        // awake and menu interaction would still be ignored.
        let activity = input_activity(&input);
        let mut input = if self.demo && !self.game.splash {
            self.demo_input(input)
        } else {
            input
        };

        // Title screen: only start the demo after a full minute without input.
        // Editing any title option resets the timer, so the game cannot launch
        // itself while the player is still choosing settings.
        const ATTRACT_DELAY: f32 = 60.0;
        if self.game.splash {
            // The splash is waiting for the first click/key; no attract timer.
            self.idle = 0.0;
        } else if self.game.attract {
            if activity && !self.demo {
                self.game.stop_attract();
                self.idle = 0.0;
                // The key that dismisses the demo should not also change the
                // title menu selection; fire still starts the game below.
                input.menu_up = false;
                input.menu_down = false;
                input.menu_toggle = false;
                input.menu_delta = 0;
                input.escape_pressed = false;
            }
        } else if self.game.mode == game::Mode::Title {
            if activity {
                self.idle = 0.0;
            } else {
                self.idle += dt;
                if self.idle >= ATTRACT_DELAY {
                    self.idle = 0.0;
                    self.game.start_attract();
                }
            }
        } else {
            self.idle = 0.0;
        }

        self.game.update(dt, &input);
        if let Some(audio) = &self.audio {
            if std::mem::take(&mut self.game.custom_sounds_dirty) {
                audio.reload_custom();
            }
            for sound in std::mem::take(&mut self.game.sounds) {
                audio.play(sound);
            }
        }
        self.game.update_camera(dt);
        render::build(&self.game, &mut self.batch);
        if std::env::var_os("CATACOMB_DEBUG").is_some() {
            eprintln!(
                "mode={:?} attract={} player=({:.2},{:.2}) cam=({:.1},{:.1}) lvl={} mon={} shots={} fx={} verts={}+{}",
                self.game.mode,
                self.game.attract,
                self.game.player.x,
                self.game.player.y,
                self.game.cam.0,
                self.game.cam.1,
                self.game.level_index + 1,
                self.game.monsters.len(),
                self.game.shots.len(),
                self.game.effects.len(),
                self.batch.atlas.len(),
                self.batch.font.len(),
            );
        }
        if let Ok(path) = std::env::var("CATACOMB_DUMP_QUADS") {
            if self.frame_no == 89 {
                dump_quads(&path, &self.batch);
            }
        }
        self.frame_no += 1;
        self.gfx.draw(&self.batch.atlas, &self.batch.font);
        if self.game.exit_requested {
            el.exit();
        }
    }
}

/// Dev helper: write every quad in the frame as text so the draw list can be
/// inspected without a working image viewer.
fn dump_quads(path: &str, batch: &render::Batch) {
    use std::io::Write;
    let Ok(mut f) = std::fs::File::create(path) else {
        return;
    };
    let _ = writeln!(f, "# cell x y w h r g b a");
    for v in batch.atlas.chunks_exact(6) {
        let p = v[0].pos;
        let w = v[2].pos[0] - p[0];
        let h = v[2].pos[1] - p[1];
        let cx = (v[0].uv[0] * art::ATLAS_CELLS as f32).round() as u32;
        let cy = (v[0].uv[1] * art::ATLAS_CELLS as f32).round() as u32;
        let c = v[0].color;
        let _ = writeln!(
            f,
            "{} {:.1} {:.1} {:.1} {:.1} {:.2} {:.2} {:.2} {:.2}",
            cy * art::ATLAS_CELLS + cx,
            p[0],
            p[1],
            w,
            h,
            c[0],
            c[1],
            c[2],
            c[3],
        );
    }
}

struct App {
    state: Option<State>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Poll);
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("CATACOMB")
            .with_inner_size(LogicalSize::new(1280, 800))
            .with_min_inner_size(LogicalSize::new(640, 400));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("failed to create window: {e}");
                event_loop.exit();
                return;
            }
        };
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| State::new(window))) {
            Ok(s) => self.state = Some(s),
            Err(_) => {
                eprintln!("Vulkan initialisation failed");
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.gfx.resize(size.width, size.height),
            WindowEvent::KeyboardInput { event, .. } => state.on_key(&event, event_loop),
            WindowEvent::CursorMoved { position, .. } => {
                state.cursor = Some(position);
            }
            WindowEvent::CursorLeft { .. } => {
                state.cursor = None;
            }
            WindowEvent::DroppedFile(path) => {
                state.edges.dropped_file = Some(path);
            }
            WindowEvent::MouseInput {
                state: button_state,
                button,
                ..
            } => {
                if matches!(button, MouseButton::Left | MouseButton::Right) {
                    let pressed = button_state == ElementState::Pressed;
                    if button == MouseButton::Left {
                        state.held.mouse_left = pressed;
                    } else {
                        state.held.mouse_right = pressed;
                    }
                    // Keep the existing click-to-Fire behaviour everywhere
                    // outside the editor; in the editor mouse clicks paint.
                    state.held.fire = state.held.mouse_left || state.held.mouse_right;
                    if pressed {
                        state.edges.fire = true;
                        state.edges.mouse_pressed = true;
                    }
                }
            }
            WindowEvent::RedrawRequested => state.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}

fn main() {
    println!("CATACOMB - Vulkan tribute to the 1989 Softdisk / PC Arcade game");
    println!("Original level grids from assets/original/level1..10.json");
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App { state: None };
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("event loop error: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_and_editor_inputs_count_as_activity() {
        assert!(!input_activity(&game::Input::default()));

        let active = [
            game::Input {
                menu_up: true,
                ..Default::default()
            },
            game::Input {
                menu_down: true,
                ..Default::default()
            },
            game::Input {
                menu_delta: -1,
                ..Default::default()
            },
            game::Input {
                menu_delta: 1,
                ..Default::default()
            },
            game::Input {
                escape_pressed: true,
                ..Default::default()
            },
            game::Input {
                start_pressed: true,
                ..Default::default()
            },
            game::Input {
                mouse_left: true,
                ..Default::default()
            },
            game::Input {
                mouse_right: true,
                ..Default::default()
            },
            game::Input {
                mouse_pressed: true,
                ..Default::default()
            },
            game::Input {
                editor_pan_x: 1.0,
                ..Default::default()
            },
            game::Input {
                editor_pan_y: -1.0,
                ..Default::default()
            },
        ];
        for (i, input) in active.iter().enumerate() {
            assert!(input_activity(input), "configuration input {i} was ignored");
        }
    }

    #[test]
    fn pointer_virtual_coordinate_maps_physical_pixels() {
        // A 1280x800 window and a 125%-scaled 1600x1000 window point at the
        // same virtual pixel. The frame uses the live swapchain extent, so the
        // editor highlights and paints exactly under the cursor.
        assert_eq!(
            virtual_cursor(PhysicalPosition::new(640.0, 400.0), (1280, 800)),
            (320.0, 200.0)
        );
        assert_eq!(
            virtual_cursor(PhysicalPosition::new(800.0, 500.0), (1600, 1000)),
            (320.0, 200.0)
        );
        assert_eq!(
            virtual_cursor(PhysicalPosition::new(0.0, 0.0), (1920, 1080)),
            (0.0, 0.0)
        );
    }
}
