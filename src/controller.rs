//! Modes and key handling.
//!
//! Platform-free: keys come in through `on_key`, time through `poll`, and the
//! pointer / keyboard grab go out through `Io`. Qt timers became deadlines that
//! the main loop waits for (`next_deadline`).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::grid::{Grid, Mark};
use crate::hot::HotMap;
use crate::keys::{modifier_group, norm};
use crate::platform::{Button, Elem, Found, Io, Point, Rect};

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
    /// Lines that stay until taken away, under the badge: the action history.
    pub panel: Vec<(String, Kind)>,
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
            panel: Vec::new(),
            hud_on: cfg.theme.hud,
            ripples_on: cfg.theme.ripples,
            version: 0,
        }
    }

    pub fn toast(&mut self, text: &str, kind: Kind, ms: u64, now: Instant) {
        self.toasts.push(Toast { text: text.into(), kind, until: now + Duration::from_millis(ms) });
        self.version += 1;
    }

    pub fn set_panel(&mut self, lines: Vec<(String, Kind)>) {
        if self.panel != lines {
            self.panel = lines;
            self.version += 1;
        }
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
    // replay only
    Click(Button),
    Button(Button, bool),
    /// Let the keyboard go before a right click (a context menu grabs it as it opens).
    Ungrab,
    EndReplay,
}

/// A grid pick as its keys would make it: the cell and the 3x3 digits after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub cell: (usize, usize),
    pub subs: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// Left click, pressed this many times (2 = double click).
    Click(u32),
    Right,
    /// A drag from the action's pick to this one (None: dropped where it started).
    Drag(Option<Pick>),
    MoveOnly,
}

/// Elements up to this many cells wide and tall are landed on at their centre.
const SNAP_CELLS: f64 = 3.0;
/// Usual targets asked about beyond those ringed, to take the place of gone ones.
const SPARE_RINGS: usize = 3;

/// A finished grid action, for the repeat and history keys. `pick` None = where the pointer was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub pick: Option<Pick>,
    pub kind: ActionKind,
}

/// Most times one repeat may run.
pub const MAX_COUNT: u32 = 99;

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
    g_repeat: String,
    g_history: String,
    g_hints: String,
    g_sub_keys: Vec<String>,
    tap_keys: HashSet<String>,
    f_dir: HashMap<String, (f64, f64)>,
    f_boost: HashSet<String>,
    f_slow: String,
    f_slower: String,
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
    /// Finished grid actions, newest first, at most `grid.history_size`; the repeat
    /// key replays the first, the history key picks an older one.
    pub history: VecDeque<Action>,
    /// A click still waiting for more presses (double / triple click) before it is history.
    pending_click: Option<Action>,
    /// The history entry being browsed (0 = newest); `hist_panel`: all of them are shown.
    pub hist_sel: Option<usize>,
    pub hist_panel: bool,
    /// Where you usually pick, per app; the app fills it from disk and saves it.
    pub hot: HotMap,
    /// The app that had the focus when the grid opened, and its window.
    focus: Option<(String, Rect)>,
    /// Number of the last accessibility question about the rings; older answers are stale.
    snap_id: u64,
    /// The usual targets asked about, best first, a few more than are ringed so one
    /// whose element is gone makes room for the next: cell, point, element.
    hot_cands: Vec<((usize, usize), Point, Option<Elem>)>,
    /// Number of the last "what is at this point" question, and its latest answer.
    ident_id: u64,
    /// Number of the last "is a menu holding the keyboard?" question.
    menu_id: u64,
    /// The desktop panel's buttons, as last found (asked as the grid or free mode
    /// opens). A click on one lets go of the keyboard first: the menu it opens takes
    /// it, and can't while vim_mouse holds it.
    pub panel: Vec<Rect>,
    seen: Option<(Point, Option<Elem>)>,
    /// Number of the last hint-mode question; the hint the pointer went to, to learn
    /// from once it is clicked.
    hint_id: u64,
    hint_pick: Option<(Point, Option<Elem>)>,
    /// Digits typed before a pick: how many times the repeat key runs.
    pub count: u32,
    pub replaying: bool,
    /// The replay holds the left button down (a drag).
    replay_button: bool,
    /// Where the current grid drag started.
    drag_pick: Option<Pick>,

    // free state
    pub vel: [f64; 2],
    move_acc: [f64; 2],
    scroll_acc: [f64; 2],
    pub buttons_down: BTreeSet<Button>,
    /// Digits typed in free mode: the next move key jumps that many steps.
    pub free_count: u32,
    /// Move keys that made a counted jump: they don't glide until let go.
    jumped: HashSet<String>,
    /// A jumped key just let go, and when: X11 autorepeat sends release+press pairs, and
    /// a press right after it is the same hold (still no glide).
    jump_release: Option<(String, Instant)>,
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
        let mut f_dir: HashMap<String, (f64, f64)> = [
            (norm(&f.left), (-1.0, 0.0)),
            (norm(&f.right), (1.0, 0.0)),
            (norm(&f.up), (0.0, -1.0)),
            (norm(&f.down), (0.0, 1.0)),
        ]
        .into();
        // the arrow keys move too, unless free mode binds them to something else
        let bound: HashSet<String> = [
            &f.slow, &f.slower, &f.click_left, &f.click_right, &f.click_middle,
            &f.scroll_up, &f.scroll_down, &f.scroll_left, &f.scroll_right, &f.exit, &hk.help,
        ]
        .into_iter()
        .chain(&f.boost)
        .map(|k| norm(k))
        .collect();
        for (k, d) in [("left", (-1.0, 0.0)), ("right", (1.0, 0.0)), ("up", (0.0, -1.0)), ("down", (0.0, 1.0))] {
            if !bound.contains(k) {
                f_dir.entry(k.to_string()).or_insert(d);
            }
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
            g_repeat: norm(&g.repeat),
            g_history: norm(&g.history),
            g_hints: norm(&g.hints),
            g_sub_keys: g.subgrid_keys.chars().map(|c| norm(&c.to_string())).collect(),
            tap_keys,
            f_dir,
            f_boost: f.boost.iter().map(|k| norm(k)).collect(),
            f_slow: norm(&f.slow),
            f_slower: norm(&f.slower),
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
            history: VecDeque::new(),
            pending_click: None,
            hist_sel: None,
            hist_panel: false,
            hot: HotMap::default(),
            focus: None,
            snap_id: 0,
            hot_cands: Vec::new(),
            ident_id: 0,
            menu_id: 0,
            panel: Vec::new(),
            seen: None,
            hint_id: 0,
            hint_pick: None,
            count: 0,
            replaying: false,
            replay_button: false,
            drag_pick: None,
            vel: [0.0; 2],
            move_acc: [0.0; 2],
            scroll_acc: [0.0; 2],
            buttons_down: BTreeSet::new(),
            free_count: 0,
            jumped: HashSet::new(),
            jump_release: None,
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
            // a desktop menu is the usual holder: ask, and say which once answered
            self.menu_id += 1;
            if !io.menu_open(self.menu_id) {
                self.on_menu_open(self.menu_id, false);
            }
        }
        ok
    }

    /// Why the keyboard could not be taken, once the platform has looked.
    pub fn on_menu_open(&mut self, id: u64, open: bool) {
        if id != self.menu_id {
            return;
        }
        if open {
            let msg = "a menu is open and has the keyboard  ·  arrow keys and Enter pick its item, Esc closes it";
            self.ui.toast(msg, Kind::Warn, 3500, self.now);
        } else {
            self.ui.toast("Another app is holding the keyboard; try again", Kind::Warn, 2500, self.now);
        }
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
        if self.jumped.remove(kid) {
            self.jump_release = Some((kid.to_string(), self.now));
        }
        if self.mode == Mode::Free && self.f_buttons.contains_key(kid) {
            // wait a moment: an autorepeat press for the same key cancels the release
            self.button_checks.push((self.now + Duration::from_millis(40), kid.to_string()));
        }
    }

    fn on_tap(&mut self, kid: &str, io: &mut dyn Io) {
        if self.replaying {
            return; // only Esc acts during a replay
        }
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
                    if let Some(pick) = self.current_pick() {
                        self.record(Action { pick: Some(pick), kind: ActionKind::MoveOnly });
                    }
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
        self.count = 0;
        let here = io.cursor();
        self.saved_pos = Some(here);
        let screens = io.monitors();
        self.screen_idx = screens.iter().position(|s| s.contains(here)).unwrap_or(0);
        // asked before the overlay shows; it never takes the focus anyway
        self.focus = io.focus();
        io.panel();
        if let Some(s) = screens.get(self.screen_idx) {
            self.grid.show_on(*s);
            self.show_hot(io);
        }
    }

    /// Ring your usual targets for the focused app on the grid's screen.
    fn show_hot(&mut self, io: &mut dyn Io) {
        self.snap_id += 1; // whatever was asked before is about another grid
        let n = self.cfg.grid.hot_spots;
        if n == 0 {
            self.grid.set_hot(Vec::new());
            return;
        }
        // per cell: the summed weight (its rank) and its heaviest spot (where it lands:
        // two buttons in one cell land on the one you use more, not between them)
        let mut cells: Vec<((usize, usize), f64, Point, f64, Option<Elem>)> = Vec::new();
        for (p, w, el) in self.hot.spots(self.focus.as_ref()) {
            let Some(cell) = self.grid.cell_at(p) else { continue };
            match cells.iter_mut().find(|(c, ..)| *c == cell) {
                Some((_, sum, at, best, e)) => {
                    *sum += w;
                    if w > *best {
                        (*at, *best, *e) = (p, w, el);
                    }
                }
                None => cells.push((cell, w, p, w, el)),
            }
        }
        cells.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let snap = self.cfg.grid.snap;
        let extra = if snap { SPARE_RINGS } else { 0 };
        self.hot_cands = cells.into_iter().take(n + extra).map(|(c, _, at, _, el)| (c, at, el)).collect();
        self.grid.set_hot(self.hot_cands.iter().take(n).map(|(c, at, _)| (*c, *at)).collect());
        if snap && !self.hot_cands.is_empty() {
            io.snap(self.snap_id, self.hot_cands.iter().map(|(_, at, el)| (*at, el.clone())).collect());
        }
    }

    /// The accessibility tree's answer for the rings. A small element (a button, a
    /// link, a tab) is outlined and its keys land on its centre; a remembered element
    /// that moved takes its ring along to the cell it is in now; one that is not
    /// showing loses its ring to the next usual target. Big elements (a text field, a
    /// page) keep your own point. Too late once a cell is picked: the pointer is there.
    pub fn on_snapped(&mut self, id: u64, found: &[Found]) {
        if id != self.snap_id || !self.grid.visible || self.grid.cell.is_some() {
            return;
        }
        let (cw, ch) = self.grid.cell_size();
        let n = self.cfg.grid.hot_spots;
        let mut rings: Vec<((usize, usize), Point, Option<Rect>)> = Vec::new();
        for (i, &(cell, at, _)) in self.hot_cands.iter().enumerate() {
            let ring = match found.get(i).unwrap_or(&Found::Unknown) {
                Found::Unknown => Some((cell, at, None)),
                Found::Gone => None,
                Found::At(el) => {
                    let el = *el;
                    let centre = (el.x + el.w / 2, el.y + el.h / 2);
                    let small = el.w as f64 <= cw * SNAP_CELLS && el.h as f64 <= ch * SNAP_CELLS;
                    let stayed = el.contains(at);
                    let at = if small || !stayed { centre } else { at };
                    // the ring keeps its cell while the element still covers it
                    let (r, c) = cell;
                    let here = Rect::new(
                        self.grid.screen.x + (c as f64 * cw) as i32,
                        self.grid.screen.y + (r as f64 * ch) as i32,
                        cw.ceil() as i32,
                        ch.ceil() as i32,
                    );
                    let covers = el.x < here.right() && here.x < el.right() && el.y < here.bottom() && here.y < el.bottom();
                    let cell = if covers { Some(cell) } else { self.grid.cell_at(centre) };
                    cell.map(|cell| (cell, at, small.then_some(el)))
                }
            };
            if let Some(ring) = ring.filter(|r| !rings.iter().any(|o| o.0 == r.0)) {
                rings.push(ring);
            }
        }
        rings.truncate(n);
        self.grid.set_hot_els(rings);
    }

    // ---- hint mode ---------------------------------------------------------------
    fn enter_hints(&mut self, io: &mut dyn Io) {
        self.hint_id += 1;
        self.hint_pick = None;
        self.close_history();
        if !io.hints(self.hint_id) {
            self.ui.toast("hints need the accessibility tree: Linux only for now", Kind::Warn, 2500, self.now);
            return;
        }
        self.grid.set_hint_mode(true);
        self.ui.toast("finding buttons…", Kind::Grid, 1500, self.now);
    }

    fn leave_hints(&mut self) {
        self.hint_id += 1; // an answer still on its way is for nothing now
        self.hint_pick = None;
        self.grid.set_hint_mode(false);
    }

    /// A key in hint mode. False: not a hint key, it does what it always does
    /// (Space clicks the picked hint, Shift + Space right-clicks it…).
    fn hint_press(&mut self, kid: &str, io: &mut dyn Io) -> bool {
        if kid == self.g_cancel {
            if !self.grid.untype_hint() {
                self.leave_hints(); // back to the cells
            }
        } else if kid == self.g_hints {
            self.leave_hints();
        } else if kid == self.g_undo {
            self.grid.untype_hint();
        } else {
            let mut chars = kid.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else { return false };
            if !self.grid.keys.contains(&c) {
                return false;
            }
            if let Some(h) = self.grid.type_hint(c).cloned() {
                let at = h.centre();
                self.hint_pick = Some((at, h.elem.clone()));
                self.grid_move(Some(at), io);
            }
        }
        true
    }

    /// The window's clickable elements: label them.
    pub fn on_hints(&mut self, id: u64, targets: Vec<(Rect, Option<Elem>)>, complete: bool) {
        if id != self.hint_id || !self.grid.hint_mode {
            return;
        }
        let screen = self.grid.screen;
        let targets: Vec<_> = targets.into_iter().filter(|(r, _)| screen.contains((r.x + r.w / 2, r.y + r.h / 2))).collect();
        let usual = self.hot.spots(self.focus.as_ref());
        let hints = crate::hints::assign(&self.grid.keys, targets, &usual);
        if hints.is_empty() {
            self.leave_hints();
            let msg = "no buttons found in this window (Chrome, Electron: start with --force-renderer-accessibility)";
            self.ui.toast(msg, Kind::Warn, 3500, self.now);
            return;
        }
        let n = hints.len();
        self.grid.set_hints(hints);
        let more = if complete { "" } else { "  ·  the first part of a big window" };
        let msg = format!("{n} buttons  ·  type a label  ·  {} back to the cells{more}", self.cfg.grid.hints);
        self.ui.toast(&msg, Kind::Grid, 2500, self.now);
    }

    /// The element at the point a grid pick landed on, for the spot it teaches.
    pub fn on_identified(&mut self, id: u64, point: Point, elem: Option<Elem>) {
        if id != self.ident_id {
            return;
        }
        if let Some(e) = &elem {
            // the pick may have been learnt already, before the answer came
            self.hot.name(self.focus.as_ref(), point, e);
        }
        self.seen = Some((point, elem));
    }

    fn next_monitor(&mut self, io: &mut dyn Io) {
        let screens = io.monitors();
        if screens.is_empty() {
            return;
        }
        self.screen_idx = (self.screen_idx + 1) % screens.len();
        self.grid.show_on(screens[self.screen_idx]);
        self.show_hot(io);
    }

    fn grid_press(&mut self, kid: &str, repeat: bool, io: &mut dyn Io) {
        if self.replaying {
            if kid == self.g_cancel && !repeat {
                self.stop_replay(io);
            }
            return;
        }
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
        if self.hist_sel.is_some() && self.history_press(kid, io) {
            return;
        }
        if self.grid.hint_mode && self.hint_press(kid, io) {
            return;
        }
        if !self.g_hints.is_empty() && kid == self.g_hints && self.grid.prefix.is_none() && self.grid.cell.is_none() {
            self.enter_hints(io);
            return;
        }
        // before a pick: digits are a count, the repeat key replays the last action,
        // the history key steps back to older ones
        let picking = self.grid.prefix.is_some() || self.grid.cell.is_some() || self.dragging;
        if !picking {
            if kid == self.g_repeat {
                let n = self.count.max(1);
                self.count = 0;
                self.replay(n, 0, io);
                return;
            }
            if kid == self.g_history {
                self.history_step(io);
                return;
            }
            if let Some(d) = kid.parse::<u32>().ok().filter(|_| kid.len() == 1) {
                if self.count > 0 || d > 0 {
                    self.count = (self.count * 10 + d).min(MAX_COUNT);
                    self.ui.toast(&format!("{} ×  ·  {} repeats the last action", self.count, self.cfg.grid.repeat), Kind::Grid, 1500, self.now);
                }
                return;
            }
        }
        self.count = 0;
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
        if self.cfg.grid.snap && self.cfg.grid.hot_spots > 0 {
            // what is there, so a pick here teaches its spot which element it is
            self.ident_id += 1;
            self.seen = None;
            io.identify(self.ident_id, (x, y));
        }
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
        if self.grid.hint_mode {
            self.grid.set_hint_mode(false); // the hint picked stays in hint_pick
        }
        if self.dragging {
            self.drop(io);
            return;
        }
        self.settle(io);
        if self.held_mod(&self.g_drag_mod.clone()) && !self.post_click {
            let (x, y) = io.cursor();
            self.drag_pick = self.current_pick();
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
        if !self.post_click && self.on_panel(io.cursor()) {
            // a tray icon or top bar button: its menu takes the keyboard as it opens,
            // so let go first (no double click: it would only close the menu again)
            let right = self.held_mod(&self.g_right_mod.clone());
            let kind = if right { ActionKind::Right } else { ActionKind::Click(1) };
            self.record(Action { pick: self.current_pick(), kind });
            self.end_grid(false, io);
            io.click(if right { Button::Right } else { Button::Left });
            self.ui.ripple(io.cursor(), if right { Kind::Drag } else { Kind::Grid }, self.now);
            return;
        }
        if self.held_mod(&self.g_right_mod.clone()) {
            self.record(Action { pick: self.current_pick(), kind: ActionKind::Right });
            // close first: a context menu (GTK) grabs the keyboard as it opens and
            // closes again at once if vim_mouse still holds it
            self.end_grid(false, io);
            io.click(Button::Right);
            self.ui.ripple(io.cursor(), Kind::Drag, self.now);
            return;
        }
        // history only once the clicks are over, so a double click is one entry
        match &mut self.pending_click {
            Some(Action { kind: ActionKind::Click(n), .. }) if self.post_click => *n += 1,
            _ => self.pending_click = Some(Action { pick: self.current_pick(), kind: ActionKind::Click(1) }),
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
        self.motion = self.glide_steps(io.cursor(), (x, y)).into();
        if self.motion_deadline.is_none() {
            self.run_motion(io);
        }
    }

    /// Even steps from `from` to `to` over drag_glide_ms, so apps see a drag.
    fn glide_steps(&self, (sx, sy): Point, (x, y): Point) -> Vec<Step> {
        let n = (self.cfg.grid.drag_glide_ms / STEP_MS).max(1) as i32;
        (1..=n)
            .map(|i| {
                let t = i as f64 / n as f64;
                Step::Move(
                    (sx as f64 + (x - sx) as f64 * t).round() as i32,
                    (sy as f64 + (y - sy) as f64 * t).round() as i32,
                )
            })
            .collect()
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
                Step::Click(b) => {
                    io.click(b);
                    let kind = if b == Button::Left { Kind::Grid } else { Kind::Drag };
                    self.ui.ripple(io.cursor(), kind, self.now);
                }
                Step::Button(b, down) => {
                    io.button(b, down);
                    self.replay_button = down;
                    if !down {
                        self.ui.ripple(io.cursor(), Kind::Drag, self.now);
                    }
                }
                Step::Ungrab => {
                    io.set_grab(false);
                }
                Step::EndReplay => {
                    self.replaying = false;
                    self.end_grid(false, io);
                    return;
                }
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
        let drop = Action { pick: self.drag_pick.take(), kind: ActionKind::Drag(self.current_pick()) };
        self.record(drop);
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
        self.close_history();
        if let Some(click) = self.pending_click.take() {
            self.record(click);
        }
        self.hint_pick = None;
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

    // ---- repeat ------------------------------------------------------------------
    fn current_pick(&self) -> Option<Pick> {
        self.grid.cell.map(|cell| Pick { cell, subs: self.grid.subs.clone() })
    }

    /// Where `pick` lands on the grid as it is now (same geometry as typing its keys).
    /// None if the grid no longer has that cell (rows or columns changed).
    fn resolve(&mut self, pick: &Pick) -> Option<Point> {
        let (r, c) = pick.cell;
        if r >= self.grid.rows || c >= self.grid.cols {
            return None;
        }
        let (cell, subs) = (self.grid.cell, std::mem::take(&mut self.grid.subs));
        self.grid.cell = Some((r, c));
        self.grid.subs = pick.subs.iter().copied().filter(|&i| i < 9).take(self.grid.max_sub_depth()).collect();
        let at = self.grid.target();
        self.grid.cell = cell;
        self.grid.subs = subs;
        at
    }

    /// The newest finished grid action.
    #[cfg(test)]
    pub fn last(&self) -> Option<&Action> {
        self.history.front()
    }

    /// Put `a` first in the history; an older copy of it goes, so entries stay different.
    fn record(&mut self, a: Action) {
        self.learn(&a);
        self.history.retain(|h| *h != a);
        self.history.push_front(a);
        self.history.truncate(self.cfg.grid.history_size.max(1));
    }

    /// Remember where a picked action landed (and a drag dropped), for the usual targets.
    /// Actions on the pointer's own spot (no cell picked) teach nothing.
    fn learn(&mut self, a: &Action) {
        if a.pick.is_none() {
            // a click on a picked hint: its element, where the hint put the pointer
            if let Some((p, el)) = self.hint_pick.take() {
                self.hot.learn(self.focus.as_ref(), p, el.as_ref());
            }
            return;
        }
        let mut at: Vec<Point> = a.pick.clone().and_then(|p| self.resolve(&p)).into_iter().collect();
        if let ActionKind::Drag(Some(to)) = &a.kind {
            at.extend(self.resolve(&to.clone()));
        }
        for p in at {
            let el = self.seen.as_ref().filter(|(sp, _)| *sp == p).and_then(|(_, e)| e.clone());
            self.hot.learn(self.focus.as_ref(), p, el.as_ref());
        }
    }

    /// The history key: first the action before the last, then the whole history, numbered.
    fn history_step(&mut self, io: &mut dyn Io) {
        let n = self.history.len();
        match self.hist_sel {
            None if n == 0 => {
                self.ui.toast("nothing to repeat yet", Kind::Info, 1500, self.now);
                return;
            }
            None if n == 1 => {
                let msg = format!("no older action yet  ·  {} repeats the last one", self.cfg.grid.repeat);
                self.ui.toast(&msg, Kind::Info, 1500, self.now);
                return;
            }
            None => self.hist_sel = Some(1),
            Some(i) => {
                self.hist_panel = true;
                self.hist_sel = Some((i + 1) % n);
            }
        }
        self.show_history(io);
    }

    /// A key while the history is open. False: not ours, the history closed and the
    /// key does what it always does.
    fn history_press(&mut self, kid: &str, io: &mut dyn Io) -> bool {
        let n = self.count.max(1);
        if kid == self.g_history {
            self.history_step(io);
        } else if kid == self.g_repeat {
            let i = self.hist_sel.unwrap_or(0);
            self.count = 0;
            self.replay(n, i, io);
        } else if let Some(d) = kid.parse::<usize>().ok().filter(|_| kid.len() == 1) {
            if (1..=self.history.len()).contains(&d) {
                self.count = 0;
                self.replay(n, d - 1, io);
            }
        } else if kid == self.g_cancel {
            self.count = 0;
            self.close_history();
        } else {
            self.close_history();
            return false;
        }
        true
    }

    /// Draw the browsed entry (or all of them) on the grid and list them under the badge.
    fn show_history(&mut self, io: &mut dyn Io) {
        let Some(sel) = self.hist_sel else { return };
        let here = io.cursor();
        let shown: Vec<usize> = if self.hist_panel { (0..self.history.len()).collect() } else { vec![sel] };
        let mut marks = Vec::new();
        let mut lines = Vec::new();
        let (repeat, history) = (self.cfg.grid.repeat.clone(), self.cfg.grid.history.clone());
        let times = if self.count > 1 { format!("{} ×  ·  ", self.count) } else { String::new() };
        if self.hist_panel {
            let head = format!("{times}1-{} or {repeat} runs  ·  {history} older  ·  Esc closes", self.history.len());
            lines.push((head, Kind::Info));
        }
        for i in shown {
            let a = self.history[i].clone();
            let at = match &a.pick {
                Some(p) => self.resolve(p),
                None => Some(here),
            };
            let to = match &a.kind {
                ActionKind::Drag(to) => Some(to.as_ref().and_then(|p| self.resolve(p)).or(at)),
                _ => None,
            };
            if let Some(at) = at {
                marks.push(Mark { label: (i + 1).to_string(), at, to: to.flatten(), selected: i == sel });
            }
            let mut text = format!("{}  ·  {}", i + 1, self.describe(&a));
            if at.is_none() {
                text += "  (not on this grid)";
            }
            if !self.hist_panel {
                text = format!("{times}{text}  ·  {repeat} runs it  ·  {history} again: all {}", self.history.len());
            }
            lines.push((text, if i == sel { Kind::Grid } else { Kind::Info }));
        }
        self.grid.set_marks(marks);
        self.ui.set_panel(lines);
    }

    fn close_history(&mut self) {
        self.hist_sel = None;
        self.hist_panel = false;
        self.grid.set_marks(Vec::new());
        self.ui.set_panel(Vec::new());
    }

    /// "double click BC5", "drag BC → XY", "right click at the pointer".
    fn describe(&self, a: &Action) -> String {
        let at = |p: &Option<Pick>| p.as_ref().map_or("at the pointer".to_string(), |p| self.grid.label(p.cell, &p.subs));
        match &a.kind {
            ActionKind::Click(1) => format!("click {}", at(&a.pick)),
            ActionKind::Click(2) => format!("double click {}", at(&a.pick)),
            ActionKind::Click(3) => format!("triple click {}", at(&a.pick)),
            ActionKind::Click(n) => format!("{n} clicks {}", at(&a.pick)),
            ActionKind::Right => format!("right click {}", at(&a.pick)),
            ActionKind::MoveOnly => format!("move to {}", at(&a.pick)),
            ActionKind::Drag(to) => match to {
                Some(_) => format!("drag {} → {}", at(&a.pick), at(to)),
                None => format!("drag {} (dropped there)", at(&a.pick)),
            },
        }
    }

    /// Run history entry `idx` (0 = the last action) `n` times, as queued steps
    /// (moves, clicks, waits). It becomes the last action.
    fn replay(&mut self, n: u32, idx: usize, io: &mut dyn Io) {
        let Some(action) = self.history.get(idx).cloned() else {
            self.ui.toast("nothing to repeat yet", Kind::Info, 1500, self.now);
            return;
        };
        let here = io.cursor();
        let from = match &action.pick {
            Some(p) => match self.resolve(p) {
                Some(at) => at,
                None => {
                    let which = if idx == 0 { "the last action's" } else { "that action's" };
                    self.ui.toast(&format!("{which} cell is not on this grid"), Kind::Warn, 2000, self.now);
                    return;
                }
            },
            None => here,
        };
        let mut once: Vec<Step> = vec![Step::Move(from.0, from.1)];
        match &action.kind {
            ActionKind::Click(clicks) => once.extend((0..*clicks).map(|_| Step::Click(Button::Left))),
            ActionKind::Right => once.extend([Step::Ungrab, Step::Click(Button::Right)]),
            ActionKind::MoveOnly => {}
            ActionKind::Drag(to) => {
                let to = to.as_ref().and_then(|p| self.resolve(p)).unwrap_or(from);
                let (x, y) = from;
                once.push(Step::Button(Button::Left, true));
                // the same nudge a live drag starts with, then the glide and the drop hover
                once.extend([4, 8, 12, 8, 4, 0].iter().map(|d| Step::Move(x + d, y)));
                once.extend(self.glide_steps(from, to));
                once.extend([
                    Step::Move(to.0 + 3, to.1),
                    Step::Move(to.0 - 3, to.1),
                    Step::Move(to.0, to.1),
                    Step::Wait(self.cfg.grid.drop_wait_ms),
                    Step::Button(Button::Left, false),
                ]);
            }
        }
        // apart by more than the multi-click time, so repeats never merge into a double click
        let gap = self.cfg.multi_click_ms + 60;
        self.close_history();
        self.record(action.clone());
        self.stop_motion(false, io);
        self.grid.hide();
        self.replaying = true;
        for i in 0..n {
            if i > 0 {
                self.motion.push_back(Step::Wait(gap));
            }
            self.motion.extend(once.iter().copied());
        }
        self.motion.push_back(Step::EndReplay);
        self.run_motion(io);
    }

    /// Esc during a replay (or leaving grid mode): stop, let go of a held button.
    fn stop_replay(&mut self, io: &mut dyn Io) {
        self.stop_motion(false, io);
        if std::mem::take(&mut self.replay_button) {
            io.button(Button::Left, false);
        }
        self.replaying = false;
        self.end_grid(false, io);
    }

    // ---- free mode --------------------------------------------------------------
    pub fn enter_free(&mut self, io: &mut dyn Io) {
        if !self.suppress(true, io) {
            return;
        }
        self.mode = Mode::Free;
        io.panel();
        self.vel = [0.0; 2];
        self.move_acc = [0.0; 2];
        self.scroll_acc = [0.0; 2];
        self.free_count = 0;
        self.jumped.clear();
        self.jump_release = None;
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

    /// `p` is on one of the desktop panel's buttons.
    fn on_panel(&self, p: Point) -> bool {
        self.panel.iter().any(|r| r.contains(p))
    }

    pub fn exit_free(&mut self, io: &mut dyn Io) {
        self.next_tick = None;
        for b in std::mem::take(&mut self.buttons_down) {
            io.button(b, false);
        }
        self.button_checks.clear();
        self.free_count = 0;
        self.jumped.clear();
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
            return;
        }
        if let Some(&(x, y)) = self.f_dir.get(kid) {
            if self.free_count > 0 {
                self.counted_jump(kid, x, y, io);
            } else if let Some((k, at)) = self.jump_release.take() {
                if k == kid && self.now.duration_since(at) <= Duration::from_millis(40) {
                    self.jumped.insert(k); // an autorepeat pair: still the jump's hold
                }
            }
            return;
        }
        if self.is_speed_key(kid) {
            return; // held around a count: it scales the jump
        }
        if let Some(d) = kid.parse::<u32>().ok().filter(|_| kid.len() == 1 && !self.is_free_key(kid)) {
            if self.free_count > 0 || d > 0 {
                self.free_count = (self.free_count * 10 + d).min(MAX_COUNT);
                self.update_hud();
                if !self.cfg.theme.hud {
                    let msg = format!("{} ×  ·  a move key jumps {} steps", self.free_count, self.free_count);
                    self.ui.toast(&msg, Kind::Free, 1500, self.now);
                }
            }
            return;
        }
        if self.free_count > 0 {
            // any other key drops the count; Esc only drops it
            self.free_count = 0;
            self.update_hud();
            if kid == self.f_exit {
                return;
            }
        }
        if kid == self.f_exit && self.ui.help {
            self.ui.hide_help();
        } else if kid == self.f_exit {
            self.exit_free(io);
        } else if let Some(&btn) = self.f_buttons.get(kid).filter(|_| self.on_panel(io.cursor())) {
            // a tray icon or top bar button: leave free mode so its menu gets the keyboard
            self.exit_free(io);
            io.click(btn);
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

    /// Digits, then a move key: jump count steps that way at once, scaled like the
    /// glide by the speed keys held (slow, slower, faster). The key then doesn't glide
    /// until it is let go.
    fn counted_jump(&mut self, kid: &str, x: f64, y: f64, io: &mut dyn Io) {
        let n = std::mem::take(&mut self.free_count);
        let dist = (n as f64 * self.cfg.free.count_step * self.speed_factor()).round().max(1.0);
        let (cx, cy) = io.cursor();
        io.move_to(cx + (x * dist) as i32, cy + (y * dist) as i32);
        self.jumped.insert(kid.to_string());
        self.update_hud();
    }

    fn is_speed_key(&self, kid: &str) -> bool {
        self.f_boost.contains(kid) || kid == self.f_slow || kid == self.f_slower
    }

    /// Bound to something in free mode (a digit bound to a key is that key, not a count).
    fn is_free_key(&self, kid: &str) -> bool {
        self.f_dir.contains_key(kid)
            || self.is_speed_key(kid)
            || self.f_buttons.contains_key(kid)
            || self.f_scroll.contains_key(kid)
            || kid == self.f_exit
            || kid == self.hk_help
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
        if self.slower_held() {
            label += " · slower";
        } else if self.held.contains(&self.f_slow) {
            label += " · slow";
        } else if boosts > 0 {
            label += " · fast";
            label += &"+".repeat(boosts - 1);
        }
        if self.free_count > 0 {
            label += &format!(" · {}×", self.free_count);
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
            if self.slower_held() {
                factor *= self.cfg.free.slower_factor;
            }
        }
        factor
    }

    /// The slower key only counts while the slow key is held too.
    fn slower_held(&self) -> bool {
        self.held.contains(&self.f_slow) && self.held.contains(&self.f_slower)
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
        for k in self.held.iter().filter(|k| !self.jumped.contains(*k)) {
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
                if self.replaying {
                    self.stop_replay(io);
                    return;
                }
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
