//! Modes and key handling: a port of the Python `Controller`.
//!
//! Platform-free: keys come in through `on_key`, time through `poll`, and the
//! pointer / keyboard grab go out through `Io`. Qt timers became deadlines that
//! the main loop waits for (`next_deadline`).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::grid::Grid;
use crate::keys::{modifier_group, norm};
use crate::platform::{Button, Io, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Grid,
    Free,
}

/// What a message or effect is about; picks its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Info,
    Grid,
    Free,
    Drag,
    Warn,
}

pub struct Toast {
    pub text: String,
    pub kind: Kind,
    pub until: Instant,
}

pub struct Ripple {
    pub at: Point,
    pub kind: Kind,
    pub start: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hud {
    pub label: String,
    pub kind: Kind,
    /// Held buttons: "L", "R", "M".
    pub buttons: Vec<String>,
}

/// Everything drawn besides the grid: toasts, the free-mode badge, the pointer
/// HUD, click ripples and the help sheet. The renderer reads it.
pub struct Ui {
    pub toasts: Vec<Toast>,
    pub badge: Option<(String, Kind)>,
    pub hud: Option<Hud>,
    pub ripples: Vec<Ripple>,
    pub help: bool,
    hud_on: bool,
    ripples_on: bool,
    /// Bumped on every change to toasts, badge, HUD or help.
    pub version: u64,
}

impl Ui {
    fn new(cfg: &Config) -> Ui {
        Ui {
            toasts: Vec::new(),
            badge: None,
            hud: None,
            ripples: Vec::new(),
            help: false,
            hud_on: cfg.theme.hud,
            ripples_on: cfg.theme.ripples,
            version: 0,
        }
    }

    pub fn toast(&mut self, text: &str, kind: Kind, ms: u64, now: Instant) {
        self.toasts.push(Toast { text: text.into(), kind, until: now + Duration::from_millis(ms) });
        self.version += 1;
    }

    pub fn badge(&mut self, b: Option<(String, Kind)>) {
        if self.badge != b {
            self.badge = b;
            self.version += 1;
        }
    }

    fn hud_state(&mut self, h: Option<Hud>) {
        let h = if self.hud_on { h } else { None };
        if self.hud != h {
            self.hud = h;
            self.version += 1;
        }
    }

    fn ripple(&mut self, at: Point, kind: Kind, now: Instant) {
        if self.ripples_on {
            self.ripples.push(Ripple { at, kind, start: now });
        }
    }

    pub fn toggle_help(&mut self) {
        self.help = !self.help;
        self.version += 1;
    }

    pub fn hide_help(&mut self) {
        if self.help {
            self.help = false;
            self.version += 1;
        }
    }

    /// Drop toasts and ripples that are over. Returns true if anything went.
    pub fn expire(&mut self, now: Instant, ripple_ms: u64) -> bool {
        let n = self.toasts.len();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.len() != n {
            self.version += 1;
        }
        let r = self.ripples.len();
        self.ripples.retain(|r| now.duration_since(r.start).as_millis() < ripple_ms as u128);
        self.toasts.len() != n || self.ripples.len() != r
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Move(i32, i32),
    Wait(u64),
    FinishDrop,
}

/// Grid jumps and drags move in steps this far apart.
pub const STEP_MS: u64 = 10;

pub struct Controller {
    cfg: Config,
    pub grid: Grid,
    pub ui: Ui,
    pub mode: Mode,
    pub enabled: bool,
    now: Instant,

    pub held: BTreeSet<String>,
    held_phys: HashMap<u32, String>,
    tap: Option<(String, Instant)>,

    hk_grid: String,
    hk_free: String,
    hk_toggle: Option<String>,
    hk_help: String,
    g_click: String,
    g_undo: String,
    g_cancel: String,
    g_right_mod: String,
    g_drag_mod: String,
    g_move_only: String,
    g_next_mon: String,
    g_sub_keys: Vec<String>,
    tap_keys: HashSet<String>,
    f_dir: HashMap<String, (f64, f64)>,
    f_boost: HashSet<String>,
    f_slow: String,
    f_buttons: HashMap<String, Button>,
    f_scroll: HashMap<String, (i32, i32)>,
    f_exit: String,

    // grid state
    saved_pos: Option<Point>,
    pub screen_idx: usize,
    pub dragging: bool,
    pub dropping: bool,
    post_click: bool,
    post_deadline: Option<Instant>,
    motion: VecDeque<Step>,
    motion_deadline: Option<Instant>,

    // free state
    pub vel: [f64; 2],
    move_acc: [f64; 2],
    scroll_acc: [f64; 2],
    pub buttons_down: BTreeSet<Button>,
    last_activity: Instant,
    last_tick: Instant,
    next_tick: Option<Instant>,
    button_checks: Vec<(Instant, String)>,
}

impl Controller {
    pub fn new(cfg: &Config, now: Instant) -> Controller {
        let g = &cfg.grid;
        let f = &cfg.free;
        let hk = &cfg.hotkeys;
        let hk_toggle = Some(norm(&hk.grid_toggle)).filter(|s| !s.is_empty());
        let mut tap_keys: HashSet<String> =
            [norm(&hk.grid), norm(&hk.free), norm(&g.move_only), norm(&g.next_monitor)].into();
        if let Some(t) = &hk_toggle {
            tap_keys.insert(t.clone());
        }
        Controller {
            cfg: cfg.clone(),
            grid: Grid::new(cfg),
            ui: Ui::new(cfg),
            mode: Mode::Idle,
            enabled: true,
            now,
            held: BTreeSet::new(),
            held_phys: HashMap::new(),
            tap: None,
            hk_grid: norm(&hk.grid),
            hk_free: norm(&hk.free),
            hk_toggle,
            hk_help: norm(&hk.help),
            g_click: norm(&g.click),
            g_undo: norm(&g.undo),
            g_cancel: norm(&g.cancel),
            g_right_mod: norm(&g.right_click_modifier),
            g_drag_mod: norm(&g.drag_modifier),
            g_move_only: norm(&g.move_only),
            g_next_mon: norm(&g.next_monitor),
            g_sub_keys: g.subgrid_keys.chars().map(|c| norm(&c.to_string())).collect(),
            tap_keys,
            f_dir: [
                (norm(&f.left), (-1.0, 0.0)),
                (norm(&f.right), (1.0, 0.0)),
                (norm(&f.up), (0.0, -1.0)),
                (norm(&f.down), (0.0, 1.0)),
            ]
            .into(),
            f_boost: f.boost.iter().map(|k| norm(k)).collect(),
            f_slow: norm(&f.slow),
            f_buttons: [
                (norm(&f.click_left), Button::Left),
                (norm(&f.click_right), Button::Right),
                (norm(&f.click_middle), Button::Middle),
            ]
            .into(),
            f_scroll: [
                (norm(&f.scroll_up), (0, 1)),
                (norm(&f.scroll_down), (0, -1)),
                (norm(&f.scroll_left), (-1, 0)),
                (norm(&f.scroll_right), (1, 0)),
            ]
            .into(),
            f_exit: norm(&f.exit),
            saved_pos: None,
            screen_idx: 0,
            dragging: false,
            dropping: false,
            post_click: false,
            post_deadline: None,
            motion: VecDeque::new(),
            motion_deadline: None,
            vel: [0.0; 2],
            move_acc: [0.0; 2],
            scroll_acc: [0.0; 2],
            buttons_down: BTreeSet::new(),
            last_activity: now,
            last_tick: now,
            next_tick: None,
            button_checks: Vec::new(),
        }
    }

    // ---- grab --------------------------------------------------------------
    /// Start or stop keeping keys from other apps. False = could not grab.
    fn suppress(&mut self, on: bool, io: &mut dyn Io) -> bool {
        self.tap = None;
        let ok = io.set_grab(on);
        if !ok {
            self.ui.toast("Another app is holding the keyboard; try again", Kind::Warn, 2500, self.now);
        }
        ok
    }

    fn held_mod(&self, group: &str) -> bool {
        let names = modifier_group(group);
        if names.is_empty() {
            return self.held.contains(group);
        }
        names.iter().any(|n| self.held.contains(*n))
    }

    // ---- event entry ---------------------------------------------------------
    pub fn on_key(&mut self, id: Option<&str>, phys: Option<u32>, pressed: bool, now: Instant, io: &mut dyn Io) {
        self.now = now;
        if !self.enabled {
            return;
        }
        let mut kid = id.map(str::to_string);
        if !pressed {
            if let Some(name) = phys.and_then(|p| self.held_phys.remove(&p)) {
                kid = Some(name); // release under the name it was pressed as
            }
        }
        let Some(kid) = kid else { return };
        if pressed {
            let repeat = self.held.contains(&kid);
            if !repeat {
                self.tap = if self.tap_keys.contains(&kid) && self.held.is_empty() {
                    Some((kid.clone(), now))
                } else {
                    None
                };
                self.held.insert(kid.clone());
                if let Some(p) = phys {
                    self.held_phys.insert(p, kid.clone());
                }
            }
            self.press(&kid, repeat, io);
        } else {
            if !self.held.remove(&kid) {
                return;
            }
            let mut is_tap = false;
            if let Some((t, at)) = &self.tap {
                if *t == kid {
                    is_tap = now.duration_since(*at).as_millis() as u64 <= self.cfg.tap_threshold_ms;
                    self.tap = None;
                }
            }
            self.release(&kid);
            if is_tap {
                self.on_tap(&kid, io);
            }
        }
    }

    fn press(&mut self, kid: &str, repeat: bool, io: &mut dyn Io) {
        match self.mode {
            Mode::Grid => self.grid_press(kid, repeat, io),
            Mode::Free => self.free_press(kid, repeat, io),
            Mode::Idle => {}
        }
    }

    fn release(&mut self, kid: &str) {
        if self.mode == Mode::Free && self.f_buttons.contains_key(kid) {
            // wait a moment: an autorepeat press for the same key cancels the release
            self.button_checks.push((self.now + Duration::from_millis(40), kid.to_string()));
        }
    }

    fn on_tap(&mut self, kid: &str, io: &mut dyn Io) {
        if self.hk_toggle.as_deref() == Some(kid) {
            match self.mode {
                Mode::Idle => self.enter_grid(io),
                Mode::Free => {
                    self.exit_free(io);
                    self.enter_grid(io);
                }
                Mode::Grid if !(self.dragging || self.dropping) => self.end_grid(false, io),
                Mode::Grid => {}
            }
            return;
        }
        match self.mode {
            Mode::Idle => {
                if kid == self.hk_grid {
                    self.enter_grid(io);
                } else if kid == self.hk_free {
                    self.enter_free(io);
                }
            }
            Mode::Grid if !self.post_click => {
                if kid == self.g_next_mon {
                    self.next_monitor(io);
                } else if kid == self.g_move_only && !self.dragging {
                    self.end_grid(false, io);
                } else if kid == self.hk_free && !self.dropping {
                    if self.dragging {
                        self.drag_to_free(io);
                    } else {
                        self.end_grid(false, io);
                        self.enter_free(io);
                    }
                }
            }
            Mode::Grid => {}
            Mode::Free => {
                if kid == self.hk_free {
                    self.exit_free(io);
                } else if kid == self.hk_grid {
                    self.exit_free(io);
                    self.enter_grid(io);
                }
            }
        }
    }

    // ---- grid mode -------------------------------------------------------------
    pub fn enter_grid(&mut self, io: &mut dyn Io) {
        if !self.suppress(true, io) {
            return;
        }
        self.mode = Mode::Grid;
        let here = io.cursor();
        self.saved_pos = Some(here);
        let screens = io.monitors();
        self.screen_idx = screens.iter().position(|s| s.contains(here)).unwrap_or(0);
        if let Some(s) = screens.get(self.screen_idx) {
            self.grid.show_on(*s);
        }
    }

    fn next_monitor(&mut self, io: &mut dyn Io) {
        let screens = io.monitors();
        if screens.is_empty() {
            return;
        }
        self.screen_idx = (self.screen_idx + 1) % screens.len();
        self.grid.show_on(screens[self.screen_idx]);
    }

    fn grid_press(&mut self, kid: &str, repeat: bool, io: &mut dyn Io) {
        if repeat || self.dropping {
            return;
        }
        if kid == self.hk_help && !self.post_click {
            self.ui.toggle_help();
            return;
        }
        if kid == self.g_cancel && self.ui.help {
            self.ui.hide_help();
            return;
        }
        if self.post_click {
            if kid == self.g_click {
                self.grid_click(io);
            } else {
                self.end_grid(false, io);
            }
            return;
        }
        if kid == self.g_cancel {
            if self.dragging {
                self.drop(io); // Esc drops where the pointer is
            } else {
                self.end_grid(true, io);
            }
        } else if kid == self.g_undo {
            let pos = self.grid.undo();
            self.grid_move(pos, io);
        } else if kid == self.g_click {
            self.grid_click(io);
        } else if let Some(i) = self.g_sub_keys.iter().position(|k| k == kid) {
            let pos = self.grid.select_sub(i);
            self.grid_move(pos, io);
        } else {
            let mut chars = kid.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if self.grid.keys.contains(&c) {
                    let pos = self.grid.type_key(c);
                    self.grid_move(pos, io);
                }
            }
        }
    }

    fn grid_move(&mut self, pos: Option<Point>, io: &mut dyn Io) {
        let Some((x, y)) = pos else { return };
        if self.dragging {
            self.glide(x, y, io);
        } else {
            self.animate_to(x, y, io);
        }
    }

    /// Ease the pointer to a grid target so the eye can follow it (theme.animate_ms).
    fn animate_to(&mut self, x: i32, y: i32, io: &mut dyn Io) {
        let n = self.cfg.theme.animate_ms / STEP_MS;
        let (sx, sy) = io.cursor();
        if n <= 1 || (sx, sy) == (x, y) {
            self.motion_deadline = None;
            self.motion.clear();
            io.move_to(x, y);
            return;
        }
        self.motion = (1..=n)
            .map(|i| {
                let e = 1.0 - (1.0 - i as f64 / n as f64).powi(3);
                Step::Move(
                    (sx as f64 + (x - sx) as f64 * e).round() as i32,
                    (sy as f64 + (y - sy) as f64 * e).round() as i32,
                )
            })
            .collect();
        if self.motion_deadline.is_none() {
            self.run_motion(io);
        }
    }

    /// Finish a running glide at once, so a click lands on the target.
    fn settle(&mut self, io: &mut dyn Io) {
        if !self.motion.is_empty() {
            let (x, y) = self.motion_target(io);
            self.motion_deadline = None;
            self.motion.clear();
            io.move_to(x, y);
        }
    }

    fn grid_click(&mut self, io: &mut dyn Io) {
        if self.dragging {
            self.drop(io);
            return;
        }
        self.settle(io);
        if self.held_mod(&self.g_drag_mod.clone()) && !self.post_click {
            let (x, y) = io.cursor();
            io.button(Button::Left, true);
            self.dragging = true;
            // apps only treat a press as a drag (Chrome: as a text selection) once the
            // pointer moves with the button down; a scroll before that drops it. Nudge
            // out and back so the drag is live at once, even with no move before scrolling.
            self.motion = [4, 8, 12, 8, 4, 0].iter().map(|d| Step::Move(x + d, y)).collect();
            self.run_motion(io);
            self.grid.reset();
            self.grid.drag_from = Some((x, y));
            self.ui.toast(
                "DRAG  ·  pick the drop point  ·  Space drops  ·  tap Ctrl to scroll",
                Kind::Drag,
                2500,
                self.now,
            );
            return;
        }
        if self.held_mod(&self.g_right_mod.clone()) {
            // close first: a context menu (GTK) grabs the keyboard as it opens and
            // closes again at once if vim_mouse still holds it
            self.end_grid(false, io);
            io.click(Button::Right);
            self.ui.ripple(io.cursor(), Kind::Drag, self.now);
            return;
        }
        self.grid.hide();
        io.click(Button::Left);
        self.ui.ripple(io.cursor(), Kind::Grid, self.now);
        // stay in grid mode briefly so a repeated Space becomes a double / triple click
        self.post_click = true;
        self.post_deadline = Some(self.now + Duration::from_millis(self.cfg.multi_click_ms));
    }

    // ---- drag motion ------------------------------------------------------------
    // Apps only recognise a drag from pointer *motion* while the button is held.
    // A single jump puts the pointer on the target in the very event that starts
    // the drag, so the target never sees the drag enter and ignores the drop
    // (file managers, toolbars, other windows). So drags glide in steps, and the
    // drop wiggles and hovers on the target before the button goes up.
    fn glide(&mut self, x: i32, y: i32, io: &mut dyn Io) {
        let (sx, sy) = io.cursor();
        let n = (self.cfg.grid.drag_glide_ms / STEP_MS).max(1) as i32;
        self.motion = (1..=n)
            .map(|i| {
                let t = i as f64 / n as f64;
                Step::Move(
                    (sx as f64 + (x - sx) as f64 * t).round() as i32,
                    (sy as f64 + (y - sy) as f64 * t).round() as i32,
                )
            })
            .collect();
        if self.motion_deadline.is_none() {
            self.run_motion(io);
        }
    }

    fn motion_target(&self, io: &dyn Io) -> Point {
        self.motion
            .iter()
            .rev()
            .find_map(|s| match s {
                Step::Move(x, y) => Some((*x, *y)),
                _ => None,
            })
            .unwrap_or_else(|| io.cursor())
    }

    fn run_motion(&mut self, io: &mut dyn Io) {
        while let Some(step) = self.motion.pop_front() {
            match step {
                Step::Move(x, y) => {
                    io.move_to(x, y);
                    self.motion_deadline = Some(self.now + Duration::from_millis(STEP_MS));
                    return;
                }
                Step::Wait(ms) => {
                    self.motion_deadline = Some(self.now + Duration::from_millis(ms));
                    return;
                }
                Step::FinishDrop => self.finish_drop(io),
            }
        }
        self.motion_deadline = None;
    }

    /// Cancel queued steps; with finish_moves, put the pointer where the glide was going.
    fn stop_motion(&mut self, finish_moves: bool, io: &mut dyn Io) {
        let (x, y) = self.motion_target(io);
        self.motion_deadline = None;
        self.motion.clear();
        if finish_moves {
            io.move_to(x, y);
        }
    }

    fn drop(&mut self, io: &mut dyn Io) {
        self.dropping = true;
        self.grid.hide();
        let (x, y) = self.motion_target(io);
        self.motion.extend([
            Step::Move(x + 3, y),
            Step::Move(x - 3, y),
            Step::Move(x, y),
            Step::Wait(self.cfg.grid.drop_wait_ms),
            Step::FinishDrop,
        ]);
        if self.motion_deadline.is_none() {
            self.run_motion(io);
        }
    }

    fn finish_drop(&mut self, io: &mut dyn Io) {
        io.button(Button::Left, false);
        self.ui.ripple(io.cursor(), Kind::Drag, self.now);
        self.dragging = false;
        self.dropping = false;
        self.end_grid(false, io);
    }

    /// Carry a grid drag into free mode: the button stays down, hjkl move, m , . / scroll.
    fn drag_to_free(&mut self, io: &mut dyn Io) {
        self.stop_motion(true, io);
        self.dragging = false;
        self.end_grid(false, io);
        self.enter_free(io);
        if self.mode == Mode::Free {
            self.buttons_down.insert(Button::Left);
            self.ui.toast(
                "DRAG continues  ·  hjkl move  ·  m , . / scroll  ·  Space drops",
                Kind::Drag,
                2500,
                self.now,
            );
            self.update_hud();
        } else {
            io.button(Button::Left, false);
        }
    }

    fn end_grid(&mut self, restore: bool, io: &mut dyn Io) {
        if !restore {
            self.settle(io); // e.g. tap Alt mid-glide: keep the target
        }
        self.motion_deadline = None;
        self.motion.clear();
        self.grid.drag_from = None;
        self.ui.hide_help();
        self.post_deadline = None;
        self.post_click = false;
        self.grid.hide();
        if restore {
            if let Some((x, y)) = self.saved_pos {
                io.move_to(x, y);
            }
        }
        self.mode = Mode::Idle;
        self.suppress(false, io);
    }

    // ---- free mode --------------------------------------------------------------
    pub fn enter_free(&mut self, io: &mut dyn Io) {
        if !self.suppress(true, io) {
            return;
        }
        self.mode = Mode::Free;
        self.vel = [0.0; 2];
        self.move_acc = [0.0; 2];
        self.scroll_acc = [0.0; 2];
        self.last_activity = self.now;
        self.last_tick = self.now;
        self.next_tick = Some(self.now + Duration::from_millis(self.cfg.free.tick_ms));
        let help = self.cfg.hotkeys.help.clone();
        self.ui.badge(Some((
            format!("FREE  ·  hjkl move  ·  Space click  ·  {help} all keys  ·  Esc exit"),
            Kind::Free,
        )));
        self.update_hud();
    }

    pub fn exit_free(&mut self, io: &mut dyn Io) {
        self.next_tick = None;
        for b in std::mem::take(&mut self.buttons_down) {
            io.button(b, false);
        }
        self.button_checks.clear();
        self.ui.badge(None);
        self.mode = Mode::Idle;
        self.update_hud();
        self.ui.hide_help();
        self.suppress(false, io);
    }

    fn free_press(&mut self, kid: &str, repeat: bool, io: &mut dyn Io) {
        self.last_activity = self.now;
        if repeat {
            return;
        }
        if kid == self.hk_help {
            self.ui.toggle_help();
        } else if kid == self.f_exit && self.ui.help {
            self.ui.hide_help();
        } else if kid == self.f_exit {
            self.exit_free(io);
        } else if let Some(&btn) = self.f_buttons.get(kid) {
            if !self.buttons_down.contains(&btn) {
                // X11 autorepeat sends release+press pairs
                io.button(btn, true);
                self.buttons_down.insert(btn);
                self.ui.ripple(io.cursor(), Kind::Free, self.now);
                self.update_hud();
            }
        } else if let Some(&(sx, sy)) = self.f_scroll.get(kid) {
            // first notch at once, then continuous
            if sy != 0 {
                self.scroll_acc[1] = 0.0;
                io.scroll(0, sy);
            }
            if sx != 0 {
                self.scroll_acc[0] = 0.0;
                io.scroll(sx, 0);
            }
        }
    }

    fn maybe_button_up(&mut self, kid: &str, io: &mut dyn Io) {
        let Some(&btn) = self.f_buttons.get(kid) else { return };
        if self.mode == Mode::Free && !self.held.contains(kid) && self.buttons_down.contains(&btn) {
            io.button(btn, false);
            self.buttons_down.remove(&btn);
            self.update_hud();
        }
    }

    /// Tell the pointer HUD the current free-mode state (None outside free mode).
    fn update_hud(&mut self) {
        if self.mode != Mode::Free {
            self.ui.hud_state(None);
            return;
        }
        let dragging = self.buttons_down.contains(&Button::Left);
        let mut label = String::from(if dragging { "DRAG" } else { "FREE" });
        let boosts = self.held.iter().filter(|k| self.f_boost.contains(*k)).count();
        if self.held.contains(&self.f_slow) {
            label += " · slow";
        } else if boosts > 0 {
            label += " · fast";
            label += &"+".repeat(boosts - 1);
        }
        let buttons = [(Button::Left, "L"), (Button::Right, "R"), (Button::Middle, "M")]
            .iter()
            .filter(|(b, _)| self.buttons_down.contains(b))
            .map(|(_, s)| s.to_string())
            .collect();
        self.ui.hud_state(Some(Hud {
            label,
            kind: if dragging { Kind::Drag } else { Kind::Free },
            buttons,
        }));
    }

    fn speed_factor(&self) -> f64 {
        let n = self.held.iter().filter(|k| self.f_boost.contains(*k)).count() as f64;
        let mut factor = 1.0 + self.cfg.free.boost_factor * n;
        if self.held.contains(&self.f_slow) {
            factor *= self.cfg.free.slow_factor;
        }
        factor
    }

    fn tick(&mut self, io: &mut dyn Io) {
        let dt = self.now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = self.now;
        let off = self.cfg.free.auto_off_s;
        if off > 0.0 && self.now.duration_since(self.last_activity).as_secs_f64() > off {
            self.exit_free(io);
            return;
        }
        self.step(dt.min(0.05), io);
    }

    /// Advance free-mode motion and scrolling by dt seconds.
    pub fn step(&mut self, dt: f64, io: &mut dyn Io) {
        let f = &self.cfg.free;
        let factor = self.speed_factor();
        let (mut dx, mut dy) = (0.0, 0.0);
        for k in &self.held {
            if let Some((x, y)) = self.f_dir.get(k) {
                dx += x;
                dy += y;
            }
        }
        let len = (dx * dx + dy * dy).sqrt();
        let len = if len == 0.0 { 1.0 } else { len };
        let target = [dx / len * f.base_speed * factor, dy / len * f.base_speed * factor];
        for i in 0..2 {
            self.vel[i] += (target[i] - self.vel[i]) * f.easing;
            if target[i] == 0.0 && self.vel[i].abs() < 1.0 {
                self.vel[i] = 0.0;
            }
            self.move_acc[i] += self.vel[i] * dt;
        }
        let (ix, iy) = (self.move_acc[0] as i32, self.move_acc[1] as i32);
        if ix != 0 || iy != 0 {
            self.move_acc[0] -= ix as f64;
            self.move_acc[1] -= iy as f64;
            let (x, y) = io.cursor();
            io.move_to(x + ix, y + iy);
        }
        self.update_hud();

        let (mut sx, mut sy) = (0, 0);
        for k in &self.held {
            if let Some((x, y)) = self.f_scroll.get(k) {
                sx += x;
                sy += y;
            }
        }
        let rate = self.cfg.free.scroll_speed * factor * dt;
        self.scroll_acc[0] += sx as f64 * rate;
        self.scroll_acc[1] += sy as f64 * rate;
        let (nx, ny) = (self.scroll_acc[0] as i32, self.scroll_acc[1] as i32);
        if ny != 0 {
            self.scroll_acc[1] -= ny as f64;
            io.scroll(0, ny);
        }
        if nx != 0 {
            self.scroll_acc[0] -= nx as f64;
            io.scroll(nx, 0);
        }
    }

    // ---- time --------------------------------------------------------------------
    /// Run whatever is due at `now`.
    pub fn poll(&mut self, now: Instant, io: &mut dyn Io) {
        self.now = now;
        if self.post_deadline.is_some_and(|d| d <= now) {
            self.post_deadline = None;
            self.end_grid(false, io);
        }
        if self.motion_deadline.is_some_and(|d| d <= now) {
            self.motion_deadline = None;
            self.run_motion(io);
        }
        if let Some(t) = self.next_tick {
            if t <= now {
                // keep the cadence, but never try to catch up on missed ticks
                let tick = Duration::from_millis(self.cfg.free.tick_ms);
                self.next_tick = Some((t + tick).max(now));
                self.tick(io);
            }
        }
        if !self.button_checks.is_empty() {
            let (due, rest): (Vec<_>, Vec<_>) =
                std::mem::take(&mut self.button_checks).into_iter().partition(|(t, _)| *t <= now);
            self.button_checks = rest;
            for (_, kid) in due {
                self.maybe_button_up(&kid, io);
            }
        }
    }

    /// When `poll` next has something to do.
    pub fn next_deadline(&self) -> Option<Instant> {
        [self.post_deadline, self.motion_deadline, self.next_tick]
            .into_iter()
            .flatten()
            .chain(self.button_checks.iter().map(|(t, _)| *t))
            .min()
    }

    // ---- app control ----------------------------------------------------------
    pub fn leave_mode(&mut self, io: &mut dyn Io) {
        match self.mode {
            Mode::Free => self.exit_free(io),
            Mode::Grid => {
                if self.dragging {
                    self.stop_motion(false, io);
                    io.button(Button::Left, false);
                    self.dragging = false;
                    self.dropping = false;
                }
                self.end_grid(false, io);
            }
            Mode::Idle => {}
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, io: &mut dyn Io) {
        if !enabled {
            self.leave_mode(io);
            self.held.clear();
            self.held_phys.clear();
            self.tap = None;
        }
        self.enabled = enabled;
    }

    pub fn shutdown(&mut self, io: &mut dyn Io) {
        self.leave_mode(io);
        self.next_tick = None;
        io.set_grab(false);
    }
}

#[cfg(test)]
mod tests;
