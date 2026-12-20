//! Behaviour tests for every mode, with a fake pointer and a simulated clock.

use super::*;
use crate::platform::Rect;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    Move(i32, i32),
    Down(Button),
    Up(Button),
    Click(Button),
    Scroll(i32, i32),
}

struct FakeIo {
    pos: Point,
    calls: Vec<Call>,
    grab: bool,
    fail: bool,
    screens: Vec<Rect>,
    /// Grab state at each click: a right click must come after the grab is let go.
    grab_at_click: Vec<bool>,
    /// The focused app and its window, for the usual targets.
    focus: Option<(String, Rect)>,
    /// Accessibility questions asked: (id, targets), and (id, point).
    snaps: Vec<(u64, Vec<(Point, Option<Elem>)>)>,
    idents: Vec<(u64, Point)>,
    /// Hint questions asked; `no_hints`: the platform can't answer them.
    hint_asks: Vec<u64>,
    no_hints: bool,
    /// Menu questions asked; `menus`: the platform can answer them.
    menu_asks: Vec<u64>,
    menus: bool,
}

impl Io for FakeIo {
    fn cursor(&self) -> Point {
        self.pos
    }
    fn move_to(&mut self, x: i32, y: i32) {
        self.pos = (x, y);
        self.calls.push(Call::Move(x, y));
    }
    fn button(&mut self, b: Button, down: bool) {
        self.calls.push(if down { Call::Down(b) } else { Call::Up(b) });
    }
    fn click(&mut self, b: Button) {
        self.grab_at_click.push(self.grab);
        self.calls.push(Call::Click(b));
    }
    fn scroll(&mut self, dx: i32, dy: i32) {
        self.calls.push(Call::Scroll(dx, dy));
    }
    fn monitors(&self) -> Vec<Rect> {
        self.screens.clone()
    }
    fn set_grab(&mut self, on: bool) -> bool {
        if on && self.fail {
            return false;
        }
        self.grab = on;
        true
    }
    fn focus(&self) -> Option<(String, Rect)> {
        self.focus.clone()
    }
    fn snap(&mut self, id: u64, targets: Vec<(Point, Option<Elem>)>) {
        self.snaps.push((id, targets));
    }
    fn identify(&mut self, id: u64, point: Point) {
        self.idents.push((id, point));
    }
    fn hints(&mut self, id: u64) -> bool {
        self.hint_asks.push(id);
        !self.no_hints
    }
    fn menu_open(&mut self, id: u64) -> bool {
        self.menu_asks.push(id);
        self.menus
    }
}

struct T {
    ctl: Controller,
    io: FakeIo,
    now: Instant,
    cfg: Config,
}

impl T {
    fn new() -> T {
        T::with(|_| {})
    }

    /// animate_ms = 0 (instant grid jumps) unless the test changes it.
    fn with(f: impl FnOnce(&mut Config)) -> T {
        let mut cfg = Config::default();
        cfg.theme.animate_ms = 0;
        f(&mut cfg);
        let now = Instant::now();
        T {
            ctl: Controller::new(&cfg, now),
            io: FakeIo {
                pos: (10, 10),
                calls: vec![],
                grab: false,
                fail: false,
                screens: vec![Rect::new(0, 0, 1280, 720)],
                grab_at_click: vec![],
                focus: None,
                snaps: vec![],
                idents: vec![],
                hint_asks: vec![],
                no_hints: false,
                menu_asks: vec![],
                menus: false,
            },
            now,
            cfg,
        }
    }

    fn press(&mut self, k: &str) {
        self.key(k, None, true);
    }
    fn release(&mut self, k: &str) {
        self.key(k, None, false);
    }
    fn key(&mut self, k: &str, phys: Option<u32>, pressed: bool) {
        self.ctl.on_key(Some(k), phys, pressed, self.now, &mut self.io);
    }
    fn tap(&mut self, k: &str) {
        self.press(k);
        self.release(k);
    }
    fn typ(&mut self, keys: &[&str]) {
        for k in keys {
            self.tap(k);
        }
    }
    /// Let `ms` pass, running timers as they come due (like QTest.qWait).
    fn wait(&mut self, ms: u64) {
        let end = self.now + Duration::from_millis(ms);
        loop {
            match self.ctl.next_deadline() {
                Some(d) if d <= end => {
                    self.now = self.now.max(d);
                    self.ctl.poll(self.now, &mut self.io);
                }
                _ => break,
            }
        }
        self.now = end;
        self.ctl.poll(self.now, &mut self.io);
    }
    fn moves(&self, from: usize) -> Vec<Point> {
        self.io.calls[from..]
            .iter()
            .filter_map(|c| if let Call::Move(x, y) = c { Some((*x, *y)) } else { None })
            .collect()
    }
    fn count(&self, f: impl Fn(&Call) -> bool) -> usize {
        self.io.calls.iter().filter(|c| f(c)).count()
    }
    fn last(&self) -> Call {
        self.io.calls.last().cloned().expect("a call")
    }
    fn mode(&self) -> Mode {
        self.ctl.mode
    }
}

// ---- idle -------------------------------------------------------------------------
#[test]
fn shifted_key_released_under_other_name_does_not_stick() {
    // Shift+minus typed with Shift let go first: X11 reports '_' down, '-' up
    let mut t = T::new();
    t.press("shift");
    t.key("_", Some(20), true);
    t.release("shift");
    t.key("-", Some(20), false);
    assert!(t.ctl.held.is_empty());
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Grid);
}

#[test]
fn starts_idle_and_passes_keys_through() {
    let mut t = T::new();
    t.typ(&["a", "m", "space", "esc"]);
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
    assert!(t.io.calls.is_empty());
}

#[test]
fn shift_tap_opens_grid() {
    let mut t = T::new();
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Grid);
    assert!(t.io.grab);
    assert!(t.ctl.grid.visible);
}

#[test]
fn right_shift_toggles_grid() {
    let mut t = T::new();
    t.tap("shift_r");
    assert_eq!(t.mode(), Mode::Grid);
    t.typ(&["a", "m"]);
    let pos = t.io.pos;
    t.tap("shift_r");
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
    assert_eq!(t.io.pos, pos); // pointer stays put
}

#[test]
fn right_shift_from_free_opens_grid() {
    let mut t = T::new();
    t.tap("ctrl");
    t.tap("shift_r");
    assert_eq!(t.mode(), Mode::Grid);
}

#[test]
fn shift_used_for_typing_is_not_a_tap() {
    let mut t = T::new();
    t.press("shift");
    t.tap("a");
    t.release("shift");
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn long_shift_hold_is_not_a_tap() {
    let mut t = T::new();
    t.press("shift");
    t.wait(t.cfg.tap_threshold_ms + 60);
    t.release("shift");
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn ctrl_tap_toggles_free_mode() {
    let mut t = T::new();
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Free);
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
}

#[test]
fn grab_failure_keeps_idle() {
    let mut t = T::new();
    t.io.fail = true;
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.ctl.grid.visible);
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Idle);
    assert_eq!(t.ctl.ui.toasts.last().map(|x| x.kind), Some(Kind::Warn));
}

#[test]
fn a_click_on_a_panel_button_lets_go_of_the_keyboard_first() {
    // the top bar's tray icon at (1191, 0, 40, 40): its menu takes the keyboard as it opens
    let mut t = hinted();
    t.ctl.panel = vec![Rect::new(1191, 0, 40, 40)];
    t.io.pos = (1210, 20);
    t.tap("space");
    assert_eq!(t.io.grab_at_click, vec![false], "the grab went before the click");
    assert_eq!(t.mode(), Mode::Idle);
    // elsewhere a click keeps the grab, for a double click
    let mut t = hinted();
    t.ctl.panel = vec![Rect::new(1191, 0, 40, 40)];
    t.tap("d");
    t.tap("space");
    assert_eq!(t.io.grab_at_click, vec![true]);
}

#[test]
fn a_free_mode_click_on_a_panel_button_leaves_free_mode_first() {
    let mut t = T::new();
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Free);
    t.ctl.panel = vec![Rect::new(1191, 0, 40, 40)];
    t.io.pos = (1210, 20);
    let click = t.ctl.f_buttons.iter().find(|(_, b)| **b == Button::Left).map(|(k, _)| k.clone()).unwrap();
    t.tap(&click);
    assert_eq!(t.mode(), Mode::Idle);
    assert_eq!(t.io.grab_at_click, vec![false]);
}

#[test]
fn a_failed_grab_says_when_an_open_menu_holds_the_keyboard() {
    let mut t = T::new();
    t.io.fail = true;
    t.io.menus = true;
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Idle);
    assert!(t.ctl.ui.toasts.is_empty(), "waits for the answer");
    let id = *t.io.menu_asks.last().expect("asked about menus");
    t.ctl.on_menu_open(id, true);
    assert!(t.ctl.ui.toasts.last().unwrap().text.contains("a menu is open"));
    // an older answer, or no menu: the general message
    t.tap("shift");
    let id2 = *t.io.menu_asks.last().unwrap();
    t.ctl.on_menu_open(id, true);
    assert_eq!(t.ctl.ui.toasts.len(), 1);
    t.ctl.on_menu_open(id2, false);
    assert!(t.ctl.ui.toasts.last().unwrap().text.contains("Another app"));
}

#[test]
fn disabled_ignores_hotkeys() {
    let mut t = T::new();
    t.ctl.set_enabled(false, &mut t.io);
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn disabling_mid_grid_lets_the_keyboard_go() {
    let mut t = T::new();
    t.tap("shift");
    t.ctl.set_enabled(false, &mut t.io);
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
}

// ---- grid -------------------------------------------------------------------------
fn grid() -> T {
    let mut t = T::new();
    t.tap("shift");
    t
}

#[test]
fn two_letters_move_to_cell_center() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    let (x, y) = t.ctl.grid.cell_center(1, 2);
    assert_eq!(t.last(), Call::Move(x, y));
}

#[test]
fn subgrid_key_refines() {
    let mut t = grid();
    t.typ(&["b", "c", "5"]);
    let (x, y) = t.ctl.grid.sub_center(4);
    assert_eq!(t.last(), Call::Move(x, y));
}

#[test]
fn more_digits_zoom_into_the_picked_box() {
    let mut t = grid();
    t.typ(&["b", "c", "5", "6"]);
    let (cx, cy) = t.ctl.grid.sub_center(4);
    let step = t.ctl.grid.sub_size as f64 / 3.0;
    let Call::Move(x, y) = t.last() else { panic!("expected a move") };
    assert!((x as f64 - (cx as f64 + step / 3.0)).abs() <= 1.0);
    assert!((y - cy).abs() <= 1);
    assert_eq!(t.ctl.grid.subs, vec![4, 5]);
}

#[test]
fn zoom_stops_at_the_deepest_level() {
    let mut t = grid();
    t.typ(&["b", "c", "5", "5", "5", "1"]);
    assert_eq!(t.ctl.grid.subs.len(), 3);
    assert_eq!(t.ctl.grid.subs[2], 0);
}

#[test]
fn backspace_steps_back_one_zoom_level() {
    let mut t = grid();
    t.typ(&["b", "c", "5", "6", "backspace"]);
    assert_eq!(t.ctl.grid.subs, vec![4]);
    let (x, y) = t.ctl.grid.sub_center(4);
    assert_eq!(t.last(), Call::Move(x, y));
}

#[test]
fn backspace_undoes_one_key() {
    let mut t = grid();
    t.typ(&["b", "c", "5", "backspace"]);
    let (x, y) = t.ctl.grid.cell_center(1, 2);
    assert_eq!(t.last(), Call::Move(x, y));
    t.tap("backspace");
    assert_eq!(t.ctl.grid.cell, None);
    assert_eq!(t.ctl.grid.prefix, Some('b'));
    t.tap("d");
    assert_eq!(t.ctl.grid.cell, Some((1, 3)));
}

#[test]
fn space_clicks_and_repeat_is_multi_click() {
    let mut t = grid();
    t.typ(&["b", "c", "space", "space"]);
    assert_eq!(t.count(|c| *c == Call::Click(Button::Left)), 2);
    assert_eq!(t.mode(), Mode::Grid); // still catching repeats
    t.wait(t.cfg.multi_click_ms + 80);
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
}

#[test]
fn shift_space_right_clicks_after_letting_the_keyboard_go() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.press("shift");
    t.tap("space");
    t.release("shift");
    assert!(t.io.calls.contains(&Call::Click(Button::Right)));
    assert_eq!(t.mode(), Mode::Idle);
    assert_eq!(t.io.grab_at_click, vec![false]); // menu can take the keyboard
}

fn start_drag(t: &mut T) {
    t.typ(&["b", "c"]);
    let start = t.io.pos;
    t.press("alt");
    t.tap("space");
    t.release("alt");
    assert!(t.io.calls.contains(&Call::Down(Button::Left)));
    assert!(t.ctl.dragging);
    t.wait(150); // let the start nudge finish
    assert_eq!(t.io.pos, start);
}

fn settle(t: &mut T) {
    let g = &t.cfg.grid;
    t.wait(g.drag_glide_ms + g.drop_wait_ms + 150);
}

#[test]
fn drag_start_nudges_pointer_out_and_back() {
    let mut t = grid();
    start_drag(&mut t);
    let i = t.io.calls.iter().position(|c| *c == Call::Down(Button::Left)).unwrap();
    let start = t.ctl.grid.cell_center(1, 2);
    let xs: Vec<i32> = t.moves(i + 1).iter().map(|p| p.0).collect();
    assert!(xs.iter().max().unwrap() - start.0 >= 10); // past the usual drag threshold
    assert_eq!(*xs.last().unwrap(), start.0);
}

#[test]
fn alt_space_drags_to_second_cell() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    settle(&mut t);
    let (x, y) = t.ctl.grid.cell_center(23, 24);
    assert_eq!(t.last(), Call::Move(x, y));
    t.tap("space");
    assert_eq!(t.mode(), Mode::Grid); // hovering before the drop
    settle(&mut t);
    assert_eq!(t.last(), Call::Up(Button::Left));
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.ctl.dragging);
}

#[test]
fn drag_glides_in_steps_not_one_jump() {
    let mut t = grid();
    start_drag(&mut t);
    let start = t.io.pos;
    let n0 = t.io.calls.len();
    t.typ(&["x", "y"]);
    settle(&mut t);
    let moves = t.moves(n0);
    assert!(moves.len() >= 5);
    let target = t.ctl.grid.cell_center(23, 24);
    assert_eq!(*moves.last().unwrap(), target);
    let full = (target.0 - start.0).abs() + (target.1 - start.1).abs();
    let step = (moves[0].0 - start.0).abs() + (moves[0].1 - start.1).abs();
    assert!(step < full / 2);
}

#[test]
fn drop_wiggles_and_hovers_on_target() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    t.tap("space"); // drop while still gliding
    settle(&mut t);
    let (tx, ty) = t.ctl.grid.cell_center(23, 24);
    let n = t.io.calls.len();
    assert_eq!(
        t.io.calls[n - 4..],
        [Call::Move(tx + 3, ty), Call::Move(tx - 3, ty), Call::Move(tx, ty), Call::Up(Button::Left)]
    );
}

#[test]
fn keys_ignored_while_dropping() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    t.tap("space");
    t.typ(&["a", "a"]); // must not retarget the drop
    settle(&mut t);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(23, 24));
    assert_eq!(t.count(|c| matches!(c, Call::Up(_))), 1);
}

#[test]
fn esc_mid_drag_drops_here() {
    let mut t = grid();
    start_drag(&mut t);
    let here = t.io.pos;
    t.tap("esc");
    settle(&mut t);
    assert_eq!(t.last(), Call::Up(Button::Left));
    assert_eq!(t.io.pos, here); // not restored to the start
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn ctrl_tap_carries_drag_into_free_mode() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Free);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(23, 24));
    assert!(t.ctl.buttons_down.contains(&Button::Left));
    assert!(!t.io.calls.contains(&Call::Up(Button::Left)));
    t.tap(","); // scroll while still holding
    assert!(t.io.calls.contains(&Call::Scroll(0, -1)));
    t.tap("space"); // Space drops
    t.wait(100);
    assert!(t.io.calls.contains(&Call::Up(Button::Left)));
    assert!(!t.ctl.buttons_down.contains(&Button::Left));
}

#[test]
fn esc_restores_pointer() {
    let mut t = grid();
    t.typ(&["b", "c", "esc"]);
    assert_eq!(t.io.pos, (10, 10));
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.ctl.grid.visible);
}

#[test]
fn alt_tap_keeps_pointer() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.tap("alt");
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(1, 2));
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn shift_tap_cycles_monitor() {
    let mut t = T::new();
    t.io.screens.push(Rect::new(1280, 0, 1920, 1080));
    t.tap("shift");
    assert_eq!(t.ctl.screen_idx, 0);
    t.tap("shift");
    assert_eq!(t.mode(), Mode::Grid);
    assert_eq!(t.ctl.screen_idx, 1);
    assert_eq!(t.ctl.grid.screen, Rect::new(1280, 0, 1920, 1080));
    t.tap("shift");
    assert_eq!(t.ctl.screen_idx, 0);
}

#[test]
fn grid_opens_on_the_monitor_under_the_pointer() {
    let mut t = T::new();
    t.io.screens.push(Rect::new(1280, 0, 1920, 1080));
    t.io.pos = (2000, 500);
    t.tap("shift");
    assert_eq!(t.ctl.screen_idx, 1);
}

#[test]
fn ctrl_tap_switches_grid_to_free() {
    let mut t = grid();
    t.tap("ctrl");
    assert_eq!(t.mode(), Mode::Free);
}

// ---- free -------------------------------------------------------------------------
fn free() -> T {
    let mut t = T::with(|c| c.free.tick_ms = 10_000); // drive motion by hand with step()
    t.tap("ctrl");
    t
}

fn run_steps(t: &mut T, n: usize) {
    for _ in 0..n {
        t.ctl.step(0.008, &mut t.io);
    }
}

fn moved_x(t: &T) -> i32 {
    let mut x = 10;
    let mut total = 0;
    for c in &t.io.calls {
        if let Call::Move(nx, _) = c {
            total += nx - x;
            x = *nx;
        }
    }
    total
}

#[test]
fn hold_l_moves_right() {
    let mut t = free();
    t.press("l");
    run_steps(&mut t, 60);
    t.release("l");
    assert!(moved_x(&t) > 100);
}

#[test]
fn boost_keys_stack_and_slow_key_slows() {
    let distance = |mods: &[&str]| {
        let mut t = free();
        for m in mods {
            t.press(m);
        }
        t.press("l");
        run_steps(&mut t, 60);
        moved_x(&t)
    };
    let (plain, one, two, slow) = (distance(&[]), distance(&["s"]), distance(&["s", "d"]), distance(&["a"]));
    assert!(plain < one, "{plain} < {one}");
    assert!(one < two);
    assert!(slow < plain);
    // slower only counts with slow held: half of slow's speed
    let (slower, alone) = (distance(&["a", "w"]), distance(&["w"]));
    assert!((slower - slow / 2).abs() <= 2, "{slower} ≈ {slow} / 2");
    assert_eq!(alone, plain);
}

#[test]
fn space_is_button_down_up() {
    let mut t = free();
    t.press("space");
    assert_eq!(t.last(), Call::Down(Button::Left));
    t.release("space");
    t.wait(80);
    assert_eq!(t.last(), Call::Up(Button::Left));
}

#[test]
fn autorepeat_does_not_reclick() {
    let mut t = free();
    t.press("space");
    t.release("space");
    t.press("space"); // X11 repeat pair
    t.wait(80);
    assert_eq!(t.count(|c| matches!(c, Call::Down(_))), 1);
    assert_eq!(t.count(|c| matches!(c, Call::Up(_))), 0);
}

#[test]
fn scroll_keys() {
    let mut t = free();
    t.tap("m");
    t.tap(",");
    t.press(".");
    run_steps(&mut t, 20);
    t.release(".");
    run_steps(&mut t, 1);
    assert!(t.io.calls.contains(&Call::Scroll(0, 1)));
    assert!(t.io.calls.contains(&Call::Scroll(0, -1)));
    assert!(t.io.calls.iter().any(|c| matches!(c, Call::Scroll(x, 0) if *x < 0)));
}

#[test]
fn esc_exits_and_releases_buttons() {
    let mut t = free();
    t.press("space");
    t.press("esc");
    assert_eq!(t.mode(), Mode::Idle);
    assert!(t.io.calls.contains(&Call::Up(Button::Left)));
    assert_eq!(t.ctl.ui.badge, None);
}

#[test]
fn free_mode_ticks_move_the_pointer_over_time() {
    let mut t = T::new();
    t.tap("ctrl");
    t.press("l");
    t.wait(300);
    assert!(moved_x(&t) > 50);
}

#[test]
fn auto_off_leaves_free_mode_when_idle() {
    let mut t = T::with(|c| c.free.auto_off_s = 0.5);
    t.tap("ctrl");
    t.wait(700);
    assert_eq!(t.mode(), Mode::Idle);
}

// ---- grid glide -----------------------------------------------------------------
fn animated() -> T {
    let mut t = T::with(|c| c.theme.animate_ms = 80);
    t.tap("shift");
    t
}

#[test]
fn grid_jump_glides_with_ease_out() {
    let mut t = animated();
    let n0 = t.io.calls.len();
    t.typ(&["x", "y"]);
    t.wait(200);
    let moves = t.moves(n0);
    let target = t.ctl.grid.cell_center(23, 24);
    assert!(moves.len() >= 5);
    assert_eq!(*moves.last().unwrap(), target);
    let first = moves[0].0 - 10;
    let last = moves[moves.len() - 1].0 - moves[moves.len() - 2].0;
    assert!(first > last); // fast start, slow finish
}

#[test]
fn click_mid_glide_lands_on_target() {
    let mut t = animated();
    t.typ(&["x", "y", "space"]); // Space before the glide is done
    let i = t.io.calls.iter().position(|c| *c == Call::Click(Button::Left)).unwrap();
    let (x, y) = t.ctl.grid.cell_center(23, 24);
    assert_eq!(t.io.calls[i - 1], Call::Move(x, y));
}

#[test]
fn alt_tap_mid_glide_keeps_target() {
    let mut t = animated();
    t.typ(&["x", "y"]);
    t.tap("alt");
    t.wait(150);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(23, 24));
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn esc_mid_glide_restores_start() {
    let mut t = animated();
    t.typ(&["x", "y", "esc"]);
    t.wait(150);
    assert_eq!(t.io.pos, (10, 10));
}

// ---- feedback -----------------------------------------------------------------------
fn hud(t: &T) -> Option<(String, Kind, Vec<String>)> {
    t.ctl.ui.hud.clone().map(|h| (h.label, h.kind, h.buttons))
}

#[test]
fn hud_shows_free_mode_and_clears_on_exit() {
    let mut t = T::new();
    t.tap("ctrl");
    assert_eq!(hud(&t), Some(("FREE".into(), Kind::Free, vec![])));
    t.tap("esc");
    assert_eq!(hud(&t), None);
}

#[test]
fn hud_shows_speed_and_held_buttons() {
    let mut t = T::new();
    t.tap("ctrl");
    t.press("s");
    t.press("d");
    t.ctl.step(0.01, &mut t.io);
    assert_eq!(hud(&t).unwrap().0, "FREE · fast+");
    t.release("s");
    t.release("d");
    t.press("a");
    t.ctl.step(0.01, &mut t.io);
    assert_eq!(hud(&t).unwrap().0, "FREE · slow");
    t.press("w");
    t.ctl.step(0.01, &mut t.io);
    assert_eq!(hud(&t).unwrap().0, "FREE · slower");
    t.release("w");
    t.release("a");
    t.press("r");
    t.ctl.step(0.01, &mut t.io);
    assert_eq!(hud(&t).unwrap().2, vec!["R".to_string()]);
    t.press("space");
    t.ctl.step(0.01, &mut t.io);
    let h = hud(&t).unwrap();
    assert_eq!((h.0.as_str(), h.1), ("DRAG", Kind::Drag));
}

#[test]
fn hud_off_in_theme_shows_nothing() {
    let mut t = T::with(|c| c.theme.hud = false);
    t.tap("ctrl");
    assert_eq!(hud(&t), None);
}

#[test]
fn drag_carried_into_free_mode_shows_drag() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.press("alt");
    t.tap("space");
    t.release("alt");
    t.wait(150);
    t.tap("ctrl");
    assert_eq!(hud(&t).unwrap().0, "DRAG");
}

#[test]
fn clicks_ripple_where_they_land() {
    let mut t = grid();
    t.typ(&["b", "c", "space"]);
    let r = t.ctl.ui.ripples.last().unwrap();
    assert_eq!((r.at, r.kind), (t.ctl.grid.cell_center(1, 2), Kind::Grid));
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.typ(&["d", "e"]);
    t.press("shift");
    t.tap("space");
    t.release("shift");
    assert_eq!(t.ctl.ui.ripples.last().unwrap().kind, Kind::Drag); // right click has its own colour
}

#[test]
fn grid_drag_records_start_for_the_line() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.press("alt");
    t.tap("space");
    t.release("alt");
    assert_eq!(t.ctl.grid.drag_from, Some(t.ctl.grid.cell_center(1, 2)));
    t.typ(&["x", "y"]);
    t.tap("space");
    t.wait(500);
    assert_eq!(t.ctl.grid.drag_from, None);
}

#[test]
fn help_toggles_in_grid_and_esc_closes_only_help() {
    let mut t = grid();
    t.tap("?");
    assert!(t.ctl.ui.help);
    t.tap("esc");
    assert!(!t.ctl.ui.help);
    assert_eq!(t.mode(), Mode::Grid); // Esc closed the sheet, not the grid
    t.tap("?");
    t.tap("?");
    assert!(!t.ctl.ui.help);
}

#[test]
fn help_in_free_mode_and_hidden_on_exit() {
    let mut t = T::new();
    t.tap("ctrl");
    t.tap("?");
    assert!(t.ctl.ui.help);
    t.tap("ctrl"); // leave free mode
    assert!(!t.ctl.ui.help);
}

#[test]
fn shutdown_releases_everything() {
    let mut t = free();
    t.press("space");
    t.ctl.shutdown(&mut t.io);
    assert!(!t.io.grab);
    assert!(t.io.calls.contains(&Call::Up(Button::Left)));
}

// ---- repeat (.) -------------------------------------------------------------------
fn clicks(t: &T, b: Button) -> usize {
    t.count(|c| *c == Call::Click(b))
}

/// Long enough for any replay in these tests to finish.
fn replay_done(t: &mut T) {
    let g = &t.cfg.grid;
    t.wait(4 * (t.cfg.multi_click_ms + 60) + g.drag_glide_ms + g.drop_wait_ms + 300);
}

#[test]
fn dot_with_nothing_to_repeat_says_so() {
    let mut t = grid();
    t.tap(".");
    assert_eq!(clicks(&t, Button::Left), 0);
    assert!(t.ctl.ui.toasts.iter().any(|m| m.text.contains("nothing to repeat")));
    assert_eq!(t.mode(), Mode::Grid);
}

#[test]
fn dot_clicks_the_same_point_again() {
    let mut t = grid();
    t.typ(&["b", "c", "5", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    let target = t.io.pos;
    t.io.pos = (3, 3);
    t.tap("shift");
    t.tap(".");
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Left), 2);
    assert_eq!(t.io.pos, target);
    assert_eq!(t.mode(), Mode::Idle);
    assert!(!t.io.grab);
}

#[test]
fn dot_repeats_a_double_click_as_a_double_click() {
    let mut t = grid();
    t.typ(&["b", "c", "space", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    let before = t.io.calls.len();
    t.tap(".");
    // both clicks of the pair come at once, with no wait between them
    assert_eq!(t.io.calls[before..].iter().filter(|c| **c == Call::Click(Button::Left)).count(), 0);
    t.wait(20);
    assert_eq!(t.io.calls[before..].iter().filter(|c| **c == Call::Click(Button::Left)).count(), 2);
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Left), 4);
}

#[test]
fn count_runs_the_action_that_many_times_apart() {
    let mut t = grid();
    t.typ(&["b", "c", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.typ(&["3", "."]);
    t.wait(20);
    assert_eq!(clicks(&t, Button::Left), 2); // the first repeat only
    t.wait(t.cfg.multi_click_ms); // still inside the gap: no merge into a double click
    assert_eq!(clicks(&t, Button::Left), 2);
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Left), 4);
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn count_digits_stack_and_cap() {
    let mut t = grid();
    t.typ(&["1", "2"]);
    assert_eq!(t.ctl.count, 12);
    t.typ(&["9", "9"]);
    assert_eq!(t.ctl.count, MAX_COUNT);
}

#[test]
fn digits_before_a_pick_do_not_get_in_its_way() {
    let mut t = grid();
    t.typ(&["3", "b", "c", "5"]);
    assert_eq!(t.ctl.count, 0);
    assert_eq!(t.ctl.grid.cell, Some((1, 2)));
    assert_eq!(t.ctl.grid.subs, vec![4]);
}

#[test]
fn dot_mid_pick_is_ignored() {
    let mut t = grid();
    t.typ(&["b", "c", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.typ(&["d", "."]);
    assert_eq!(clicks(&t, Button::Left), 1);
    assert_eq!(t.ctl.grid.prefix, Some('d'));
    assert!(!t.ctl.replaying);
}

#[test]
fn dot_on_another_monitor_hits_the_same_cell_there() {
    let mut t = grid();
    t.io.screens.push(Rect::new(1280, 0, 1920, 1080));
    t.typ(&["b", "c", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.tap("shift"); // next monitor
    assert_eq!(t.ctl.screen_idx, 1);
    t.tap(".");
    replay_done(&mut t);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(1, 2));
    assert!(t.io.pos.0 >= 1280);
}

#[test]
fn dot_repeats_a_right_click_without_the_keyboard() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.press("shift");
    t.tap("space");
    t.release("shift");
    t.tap("shift");
    t.tap(".");
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Right), 2);
    assert_eq!(t.io.grab_at_click, vec![false, false]);
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn dot_repeats_a_drag_between_the_same_cells() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    settle(&mut t);
    t.tap("space");
    settle(&mut t);
    assert_eq!(t.mode(), Mode::Idle);
    t.io.pos = (3, 3);
    t.tap("shift");
    let before = t.io.calls.len();
    t.tap(".");
    replay_done(&mut t);
    let calls = &t.io.calls[before..];
    let down = calls.iter().position(|c| *c == Call::Down(Button::Left)).expect("press");
    let up = calls.iter().position(|c| *c == Call::Up(Button::Left)).expect("release");
    assert!(down < up);
    assert_eq!(calls[down - 1], Call::Move(t.ctl.grid.cell_center(1, 2).0, t.ctl.grid.cell_center(1, 2).1));
    let (x, y) = t.ctl.grid.cell_center(23, 24);
    assert_eq!(calls[up - 1], Call::Move(x, y));
    assert!(calls[down..up].iter().filter(|c| matches!(c, Call::Move(..))).count() > 5); // glided, not jumped
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn esc_stops_a_replay_and_lets_go_of_the_button() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    settle(&mut t);
    t.tap("space");
    settle(&mut t);
    t.tap("shift");
    t.tap(".");
    t.wait(30); // mid-drag
    assert!(t.ctl.replaying);
    t.tap("esc");
    assert_eq!(t.last(), Call::Up(Button::Left));
    assert!(!t.ctl.replaying);
    assert_eq!(t.mode(), Mode::Idle);
    let n = t.io.calls.len();
    t.wait(500);
    assert_eq!(t.io.calls.len(), n); // nothing left queued
}

#[test]
fn dot_repeats_a_move_only() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    t.tap("alt");
    assert_eq!(t.mode(), Mode::Idle);
    t.io.pos = (3, 3);
    t.tap("shift");
    t.tap(".");
    replay_done(&mut t);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(1, 2));
    assert_eq!(clicks(&t, Button::Left), 0);
}

#[test]
fn cancelled_picks_do_not_replace_the_last_action() {
    let mut t = grid();
    t.typ(&["b", "c", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.typ(&["x", "y", "esc"]);
    assert_eq!(t.ctl.last().map(|a| a.pick.as_ref().unwrap().cell), Some((1, 2)));
}

#[test]
fn other_keys_wait_while_a_replay_runs() {
    let mut t = grid();
    t.typ(&["b", "c", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    t.typ(&["2", "."]);
    t.typ(&["x", "y", "alt"]); // ignored: the replay owns the grid
    assert!(t.ctl.replaying);
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Left), 3);
    assert_eq!(t.mode(), Mode::Idle);
}

// ---- history (,) ------------------------------------------------------------------
/// Click cells one after another (each its own grid), then open the grid again.
fn click_cells(t: &mut T, cells: &[(&str, &str)]) {
    for (a, b) in cells {
        t.typ(&[a, b, "space"]);
        t.wait(t.cfg.multi_click_ms + 80);
        assert_eq!(t.mode(), Mode::Idle);
        t.tap("shift");
    }
}

fn history_cells(t: &T) -> Vec<(usize, usize)> {
    t.ctl.history.iter().map(|a| a.pick.as_ref().unwrap().cell).collect()
}

#[test]
fn history_keeps_the_last_five_newest_first() {
    let mut t = grid();
    click_cells(&mut t, &[("a", "a"), ("a", "b"), ("a", "c"), ("a", "d"), ("a", "e"), ("a", "f")]);
    assert_eq!(history_cells(&t), vec![(0, 5), (0, 4), (0, 3), (0, 2), (0, 1)]);
}

#[test]
fn the_same_action_again_moves_up_instead_of_filling_the_history() {
    let mut t = grid();
    click_cells(&mut t, &[("a", "a"), ("a", "b"), ("a", "a")]);
    assert_eq!(history_cells(&t), vec![(0, 0), (0, 1)]);
}

#[test]
fn a_double_click_is_one_history_entry() {
    let mut t = grid();
    click_cells(&mut t, &[("a", "a")]);
    t.typ(&["a", "a", "space", "space"]);
    t.wait(t.cfg.multi_click_ms + 80);
    let kinds: Vec<_> = t.ctl.history.iter().map(|a| a.kind.clone()).collect();
    assert_eq!(kinds, vec![ActionKind::Click(2), ActionKind::Click(1)]);
}

#[test]
fn comma_then_dot_runs_the_action_before_the_last() {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("d", "e")]);
    t.tap(",");
    assert_eq!(t.ctl.hist_sel, Some(1));
    assert!(!t.ctl.hist_panel);
    // only the browsed one is marked, numbered 2, on its cell
    let at = t.ctl.grid.cell_center(1, 2);
    assert_eq!(t.ctl.grid.marks, vec![Mark { label: "2".into(), at, to: None, selected: true }]);
    assert_eq!(t.ctl.ui.panel.len(), 1);
    assert!(t.ctl.ui.panel[0].0.contains("click BC"), "{:?}", t.ctl.ui.panel);
    t.io.pos = (3, 3);
    t.tap(".");
    assert!(t.ctl.grid.marks.is_empty() && t.ctl.ui.panel.is_empty());
    replay_done(&mut t);
    assert_eq!(t.io.pos, at);
    assert_eq!(clicks(&t, Button::Left), 3);
    // it is the last action now: . repeats it
    assert_eq!(history_cells(&t), vec![(1, 2), (3, 4)]);
}

#[test]
fn comma_twice_numbers_the_whole_history_and_a_digit_runs_one() {
    let mut t = grid();
    click_cells(&mut t, &[("a", "a"), ("a", "b"), ("a", "c"), ("a", "d")]);
    t.typ(&[",", ","]);
    assert!(t.ctl.hist_panel);
    assert_eq!(t.ctl.hist_sel, Some(2));
    let labels: Vec<_> = t.ctl.grid.marks.iter().map(|m| (m.label.as_str(), m.selected)).collect();
    assert_eq!(labels, vec![("1", false), ("2", false), ("3", true), ("4", false)]);
    assert_eq!(t.ctl.ui.panel.len(), 5); // a header and the four
    t.tap("4");
    replay_done(&mut t);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(0, 0));
    assert_eq!(history_cells(&t), vec![(0, 0), (0, 3), (0, 2), (0, 1)]);
}

#[test]
fn comma_steps_back_and_wraps_around() {
    let mut t = grid();
    click_cells(&mut t, &[("a", "a"), ("a", "b"), ("a", "c")]);
    t.typ(&[",", ",", ","]);
    assert_eq!(t.ctl.hist_sel, Some(0));
    t.tap(".");
    replay_done(&mut t);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(0, 2));
}

#[test]
fn a_count_before_comma_runs_the_older_action_that_many_times() {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("d", "e")]);
    t.typ(&["2", ",", "."]);
    replay_done(&mut t);
    assert_eq!(clicks(&t, Button::Left), 4);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(1, 2));
}

#[test]
fn esc_closes_the_history_but_not_the_grid() {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("d", "e")]);
    t.typ(&[",", ","]);
    t.tap("esc");
    assert_eq!(t.ctl.hist_sel, None);
    assert!(t.ctl.grid.marks.is_empty() && t.ctl.ui.panel.is_empty());
    assert_eq!(t.mode(), Mode::Grid);
    assert_eq!(clicks(&t, Button::Left), 2);
}

#[test]
fn a_letter_closes_the_history_and_starts_a_pick() {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("d", "e")]);
    t.tap(",");
    t.typ(&["x", "y"]);
    assert_eq!(t.ctl.hist_sel, None);
    assert_eq!(t.ctl.grid.cell, Some((23, 24)));
}

#[test]
fn comma_with_one_action_says_there_is_nothing_older() {
    let mut t = grid();
    t.tap(",");
    assert!(t.ctl.ui.toasts.iter().any(|m| m.text.contains("nothing to repeat")));
    click_cells(&mut t, &[("b", "c")]);
    t.tap(",");
    assert_eq!(t.ctl.hist_sel, None);
    assert!(t.ctl.ui.toasts.iter().any(|m| m.text.contains("no older action")));
}

#[test]
fn a_drag_in_the_history_is_marked_with_its_drop_point() {
    let mut t = grid();
    start_drag(&mut t);
    t.typ(&["x", "y"]);
    settle(&mut t);
    t.tap("space");
    settle(&mut t);
    t.tap("shift");
    click_cells(&mut t, &[("d", "e")]);
    t.tap(",");
    let m = &t.ctl.grid.marks[0];
    assert_eq!((m.at, m.to), (t.ctl.grid.cell_center(1, 2), Some(t.ctl.grid.cell_center(23, 24))));
    assert!(t.ctl.ui.panel[0].0.contains("drag BC → XY"), "{:?}", t.ctl.ui.panel);
}

#[test]
fn history_size_comes_from_the_config() {
    let mut t = T::with(|c| c.grid.history_size = 2);
    t.tap("shift");
    click_cells(&mut t, &[("a", "a"), ("a", "b"), ("a", "c")]);
    assert_eq!(history_cells(&t), vec![(0, 2), (0, 1)]);
}

// ---- usual targets ------------------------------------------------------------------
#[test]
fn cells_picked_twice_are_ringed_next_time_most_picked_first() {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("d", "e"), ("b", "c"), ("d", "e"), ("b", "c"), ("f", "g")]);
    // b c three times, d e twice, f g once: not yet a habit
    assert_eq!(t.ctl.grid.hot, vec![(1, 2), (3, 4)]);
}

#[test]
fn usual_targets_belong_to_the_app_that_had_the_focus() {
    let mut t = grid();
    t.io.focus = Some(("editor".into(), Rect::new(0, 0, 1280, 720)));
    t.tap("esc");
    t.tap("shift");
    click_cells(&mut t, &[("b", "c"), ("b", "c")]);
    assert_eq!(t.ctl.grid.hot, vec![(1, 2)]);
    t.tap("esc");
    t.io.focus = Some(("browser".into(), Rect::new(0, 0, 1280, 720)));
    t.tap("shift");
    assert!(t.ctl.grid.hot.is_empty());
    // the editor moved: its spot moves with the window's nearer edge
    t.tap("esc");
    t.io.focus = Some(("editor".into(), Rect::new(100, 0, 1180, 720)));
    t.tap("shift");
    let at = t.ctl.grid.cell_center(1, 2);
    assert_eq!(t.ctl.grid.hot, vec![t.ctl.grid.cell_at((at.0 + 100, at.1)).unwrap()]);
}

#[test]
fn a_click_without_a_pick_and_a_zero_setting_ring_nothing() {
    let mut t = grid();
    for _ in 0..2 {
        t.tap("space"); // clicks where the pointer is: nothing learnt
        t.wait(t.cfg.multi_click_ms + 80);
        t.tap("shift");
    }
    assert!(t.ctl.grid.hot.is_empty());
    let mut t = T::with(|c| c.grid.hot_spots = 0);
    t.tap("shift");
    click_cells(&mut t, &[("b", "c"), ("b", "c")]);
    assert!(t.ctl.grid.hot.is_empty());
}

#[test]
fn a_ringed_cell_lands_where_you_usually_pick_in_it() {
    let mut t = grid();
    // twice: cell b c, then box 4 of its 3x3, which lies in cell b b
    let mut usual = (0, 0);
    for _ in 0..2 {
        t.typ(&["b", "c", "4"]);
        usual = t.io.pos;
        t.tap("space");
        t.wait(t.cfg.multi_click_ms + 80);
        t.tap("shift");
    }
    let cell = t.ctl.grid.cell_at(usual).unwrap();
    assert_eq!(t.ctl.grid.hot, vec![cell]);
    assert_ne!(usual, t.ctl.grid.cell_center(cell.0, cell.1));
    let keys: Vec<String> = [cell.0, cell.1].iter().map(|&i| t.ctl.grid.keys[i].to_string()).collect();
    t.typ(&[&keys[0], &keys[1]]);
    assert_eq!(t.io.pos, usual);
    // and it lands there again next time, so the spot does not drift
    t.tap("space");
    t.wait(t.cfg.multi_click_ms + 80);
    t.tap("shift");
    assert_eq!(t.ctl.grid.hot_at, vec![usual]);
}

/// A grid with cell b c as a usual target, opened again: the snap question is asked.
fn ringed_bc() -> (T, (u64, Vec<Point>)) {
    let mut t = grid();
    click_cells(&mut t, &[("b", "c"), ("b", "c")]);
    let (id, targets) = t.io.snaps.last().cloned().expect("asked about the rings");
    assert_eq!(targets, vec![(t.ctl.grid.cell_center(1, 2), None)]);
    (t, (id, targets.into_iter().map(|(p, _)| p).collect()))
}

#[test]
fn a_ring_snaps_to_the_button_under_it() {
    let (mut t, (id, at)) = ringed_bc();
    let button = Rect::new(at[0].0 - 4, at[0].1 - 8, 30, 20);
    t.ctl.on_snapped(id, &[Found::At(button)]);
    assert_eq!(t.ctl.grid.hot_el, vec![Some(button)]);
    t.typ(&["b", "c"]);
    assert_eq!(t.io.pos, (button.x + 15, button.y + 10));
}

#[test]
fn snapping_skips_big_elements_stale_answers_and_late_ones() {
    let (mut t, (id, at)) = ringed_bc();
    let centre = at[0];
    // a whole text area is no button: keep your own point
    t.ctl.on_snapped(id, &[Found::At(Rect::new(0, 0, 900, 500))]);
    assert_eq!((t.ctl.grid.hot_el.clone(), t.ctl.grid.hot_at.clone()), (vec![None], vec![centre]));
    let button = Rect::new(centre.0 - 4, centre.1 - 8, 30, 20);
    // an answer about an earlier grid
    t.ctl.on_snapped(id - 1, &[Found::At(button)]);
    assert_eq!(t.ctl.grid.hot_el, vec![None]);
    // after the pick: the pointer is there already
    t.typ(&["b", "c"]);
    t.ctl.on_snapped(id, &[Found::At(button)]);
    assert_eq!(t.io.pos, centre);
}

#[test]
fn snapping_off_asks_nothing() {
    let mut t = T::with(|c| c.grid.snap = false);
    t.tap("shift");
    click_cells(&mut t, &[("b", "c"), ("b", "c")]);
    assert_eq!(t.ctl.grid.hot, vec![(1, 2)]);
    assert!(t.io.snaps.is_empty());
}

fn send() -> Elem {
    Elem { role: 43, name: "Send".into() }
}

/// Click b c twice, the accessibility tree naming the element there each time.
fn picked_send_twice() -> T {
    let mut t = grid();
    for _ in 0..2 {
        t.typ(&["b", "c"]);
        let (id, at) = *t.io.idents.last().expect("asked what is there");
        assert_eq!(at, t.io.pos);
        t.ctl.on_identified(id, at, Some(send()));
        t.tap("space");
        t.wait(t.cfg.multi_click_ms + 80);
        t.tap("shift");
    }
    t
}

#[test]
fn a_pick_remembers_the_element_it_landed_on() {
    let t = picked_send_twice();
    let (_, targets) = t.io.snaps.last().unwrap();
    assert_eq!(targets, &vec![(t.ctl.grid.cell_center(1, 2), Some(send()))]);
}

#[test]
fn a_late_answer_still_names_the_spot() {
    let mut t = grid();
    for _ in 0..2 {
        t.typ(&["b", "c", "space"]);
        t.wait(t.cfg.multi_click_ms + 80); // learnt before the answer
        let (id, at) = *t.io.idents.last().unwrap();
        t.ctl.on_identified(id, at, Some(send()));
        t.tap("shift");
    }
    assert_eq!(t.io.snaps.last().unwrap().1[0].1, Some(send()));
}

#[test]
fn a_moved_element_takes_its_ring_along() {
    let mut t = picked_send_twice();
    let (id, _) = t.io.snaps.last().cloned().unwrap();
    // Send is now near the bottom right, in cell x y
    let moved = t.ctl.grid.cell_center(23, 24);
    let button = Rect::new(moved.0 - 15, moved.1 - 8, 30, 16);
    t.ctl.on_snapped(id, &[Found::At(button)]);
    assert_eq!(t.ctl.grid.hot, vec![(23, 24)]);
    t.typ(&["x", "y"]);
    assert_eq!(t.io.pos, moved);
}

#[test]
fn a_gone_element_hands_its_ring_to_the_next_usual_target() {
    let mut t = T::with(|c| c.grid.hot_spots = 1);
    t.tap("shift");
    click_cells(&mut t, &[("b", "c"), ("b", "c"), ("b", "c"), ("d", "e"), ("d", "e")]);
    assert_eq!(t.ctl.grid.hot, vec![(1, 2)]);
    let (id, targets) = t.io.snaps.last().cloned().unwrap();
    assert_eq!(targets.len(), 2); // one ringed, one spare
    t.ctl.on_snapped(id, &[Found::Gone, Found::Unknown]);
    assert_eq!(t.ctl.grid.hot, vec![(3, 4)]);
    t.typ(&["d", "e"]);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(3, 4));
}

// ---- hint mode (;) -----------------------------------------------------------------
/// Three buttons across the top, and Send at the bottom right.
fn buttons() -> Vec<(Rect, Option<Elem>)> {
    vec![
        (Rect::new(10, 10, 30, 20), None),
        (Rect::new(100, 10, 30, 20), None),
        (Rect::new(200, 10, 30, 20), None),
        (Rect::new(1200, 680, 60, 24), Some(send())),
    ]
}

/// Grid open, `;` pressed and answered with `buttons()`.
fn hinted() -> T {
    let mut t = grid();
    t.tap(";");
    assert!(t.ctl.grid.hint_mode);
    let id = *t.io.hint_asks.last().expect("asked for the buttons");
    t.ctl.on_hints(id, buttons(), true);
    t
}

fn labels(t: &T) -> Vec<String> {
    t.ctl.grid.hints.iter().map(|h| h.label.clone()).collect()
}

#[test]
fn hints_label_the_buttons_and_a_label_goes_to_its_centre() {
    let mut t = hinted();
    assert_eq!(labels(&t), vec!["a", "b", "c", "d"]);
    t.tap("d");
    assert_eq!(t.io.pos, (1230, 692));
    assert_eq!(t.ctl.grid.hint_sel, Some(3));
    t.tap("space");
    assert!(t.io.calls.contains(&Call::Click(Button::Left)));
    t.wait(t.cfg.multi_click_ms + 80);
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn a_hint_clicked_twice_becomes_a_usual_target_with_the_shortest_label() {
    let mut t = grid();
    for _ in 0..2 {
        t.tap(";");
        let id = *t.io.hint_asks.last().unwrap();
        // more buttons than letters, so labels are two keys unless usual
        let mut many: Vec<_> = (0..40).map(|i| (Rect::new(10 + (i % 10) * 60, 100 + (i / 10) * 40, 30, 20), None)).collect();
        many.push((Rect::new(1200, 680, 60, 24), Some(send())));
        t.ctl.on_hints(id, many, true);
        let send_label = t.ctl.grid.hints.iter().find(|h| h.elem == Some(send())).unwrap().label.clone();
        for k in send_label.chars() {
            t.tap(&k.to_string());
        }
        t.tap("space");
        t.wait(t.cfg.multi_click_ms + 80);
        t.tap("shift");
    }
    // a usual target now: ringed on the grid, and one key in hint mode
    assert_eq!(t.ctl.grid.hot, vec![t.ctl.grid.cell_at((1230, 692)).unwrap()]);
    t.tap(";");
    let id = *t.io.hint_asks.last().unwrap();
    t.ctl.on_hints(id, (0..40).map(|i| (Rect::new(10 + (i % 10) * 60, 100 + (i / 10) * 40, 30, 20), None)).chain([(Rect::new(1180, 600, 60, 24), Some(send()))]).collect(), true);
    let h = t.ctl.grid.hints.iter().find(|h| h.elem == Some(send())).unwrap();
    assert_eq!((h.label.as_str(), h.usual), ("a", true)); // found by name, though it moved
}

#[test]
fn esc_takes_back_a_key_then_leaves_hints_and_letters_pick_cells_again() {
    let mut t = grid();
    t.tap(";");
    let id = *t.io.hint_asks.last().unwrap();
    let many: Vec<_> = (0..40).map(|i| (Rect::new(10 + (i % 10) * 60, 100 + (i / 10) * 40, 30, 20), None)).collect();
    t.ctl.on_hints(id, many, true);
    t.tap("a");
    assert_eq!(t.ctl.grid.hint_typed, "a");
    t.tap("esc");
    assert!(t.ctl.grid.hint_mode && t.ctl.grid.hint_typed.is_empty());
    t.tap("esc");
    assert!(!t.ctl.grid.hint_mode);
    assert_eq!(t.mode(), Mode::Grid);
    t.typ(&["b", "c"]);
    assert_eq!(t.io.pos, t.ctl.grid.cell_center(1, 2));
}

#[test]
fn keys_no_label_goes_on_with_are_ignored() {
    let mut t = hinted();
    t.tap("z");
    assert_eq!((t.ctl.grid.hint_typed.as_str(), t.ctl.grid.hint_sel), ("", None));
    assert_eq!(t.io.pos, (10, 10));
}

#[test]
fn a_late_answer_after_leaving_hints_is_dropped() {
    let mut t = grid();
    t.tap(";");
    let id = *t.io.hint_asks.last().unwrap();
    t.tap(";"); // back to the cells
    t.ctl.on_hints(id, buttons(), true);
    assert!(!t.ctl.grid.hint_mode && t.ctl.grid.hints.is_empty());
}

#[test]
fn no_buttons_or_no_accessibility_says_so_and_stays_on_the_cells() {
    let mut t = grid();
    t.tap(";");
    let id = *t.io.hint_asks.last().unwrap();
    t.ctl.on_hints(id, vec![], true);
    assert!(!t.ctl.grid.hint_mode);
    assert!(t.ctl.ui.toasts.iter().any(|x| x.text.contains("no buttons")));
    let mut t = grid();
    t.io.no_hints = true;
    t.tap(";");
    assert!(!t.ctl.grid.hint_mode);
    assert!(t.ctl.ui.toasts.iter().any(|x| x.text.contains("Linux only")));
}

#[test]
fn a_drag_can_drop_on_a_hint() {
    let mut t = grid();
    t.typ(&["b", "c"]);
    let from = t.io.pos;
    t.press("alt");
    t.tap("space");
    t.release("alt");
    assert!(t.ctl.dragging);
    t.tap(";");
    let id = *t.io.hint_asks.last().unwrap();
    t.ctl.on_hints(id, buttons(), true);
    t.tap("c");
    t.wait(1000);
    t.tap("space");
    t.wait(1000);
    assert!(!t.ctl.dragging);
    assert_eq!(t.io.pos, (215, 20));
    assert_ne!(from, t.io.pos);
    assert_eq!(t.count(|c| *c == Call::Up(Button::Left)), 1);
}

// ---- free mode counts ---------------------------------------------------------------
#[test]
fn count_then_l_jumps_that_many_steps() {
    let mut t = free();
    t.tap("5");
    t.press("l");
    assert_eq!(t.io.pos, (10 + 5 * 40, 10));
    // held after the jump: no glide until let go
    run_steps(&mut t, 30);
    assert_eq!(t.io.pos, (210, 10));
    t.release("l");
    assert_eq!(t.ctl.free_count, 0);
    // pressed again later: glides as usual
    t.wait(100);
    t.press("l");
    run_steps(&mut t, 30);
    assert!(t.io.pos.0 > 210);
}

#[test]
fn autorepeat_pairs_after_a_jump_do_not_start_a_glide() {
    let mut t = free();
    t.tap("5");
    t.press("l");
    for _ in 0..10 {
        t.release("l"); // X11 autorepeat: release + press at once
        t.press("l");
        run_steps(&mut t, 3);
    }
    assert_eq!(t.io.pos, (210, 10));
    t.release("l");
    t.wait(100);
    t.press("l"); // a new press later glides
    run_steps(&mut t, 30);
    assert!(t.io.pos.0 > 210);
}

#[test]
fn two_digit_count_and_other_directions() {
    let mut t = free();
    t.io.pos = (500, 500);
    t.tap("1");
    t.tap("2");
    t.tap("h");
    assert_eq!(t.io.pos, (500 - 12 * 40, 500));
    t.tap("3");
    t.tap("j");
    assert_eq!(t.io.pos, (20, 620));
    t.tap("2");
    t.tap("k");
    assert_eq!(t.io.pos, (20, 540));
}

#[test]
fn count_step_scales_with_slow_slower_and_boost() {
    let jump = |mods: &[&str]| {
        let mut t = free();
        for m in mods {
            t.press(m);
        }
        t.tap("4");
        t.tap("l");
        t.io.pos.0 - 10
    };
    assert_eq!(jump(&[]), 160);
    assert_eq!(jump(&["a"]), 40); // × 0.25
    assert_eq!(jump(&["a", "w"]), 20); // × 0.25 × 0.5
    assert_eq!(jump(&["s"]), 400); // × 2.5
}

#[test]
fn slow_key_pressed_between_digits_and_move_keeps_the_count() {
    let mut t = free();
    t.tap("8");
    t.press("a");
    t.tap("l");
    assert_eq!(t.io.pos, (10 + 80, 10));
}

#[test]
fn leading_zero_is_no_count_and_esc_drops_the_count() {
    let mut t = free();
    t.tap("0");
    assert_eq!(t.ctl.free_count, 0);
    t.tap("3");
    t.tap("0");
    assert_eq!(t.ctl.free_count, 30);
    t.tap("esc");
    assert_eq!(t.ctl.free_count, 0);
    assert_eq!(t.mode(), Mode::Free, "Esc with a count only drops it");
    t.tap("l");
    assert_eq!(t.io.pos, (10, 10));
    t.tap("esc");
    assert_eq!(t.mode(), Mode::Idle);
}

#[test]
fn hud_shows_the_count() {
    let mut t = T::new();
    t.tap("ctrl");
    t.tap("7");
    assert_eq!(hud(&t).unwrap().0, "FREE · 7×");
    t.tap("l");
    assert_eq!(hud(&t).unwrap().0, "FREE");
}

#[test]
fn arrow_keys_move_and_take_a_count() {
    let mut t = free();
    t.press("right");
    run_steps(&mut t, 60);
    t.release("right");
    assert!(moved_x(&t) > 100);
    let x = t.io.pos.0;
    t.tap("2");
    t.tap("left");
    assert_eq!(t.io.pos.0, x - 80);
    let y = t.io.pos.1;
    t.tap("down");
    run_steps(&mut t, 1);
    t.tap("3");
    t.tap("up");
    assert!(t.io.pos.1 <= y - 120 + 5);
}

#[test]
fn an_arrow_bound_elsewhere_keeps_its_binding() {
    let mut t = T::with(|c| {
        c.free.tick_ms = 10_000;
        c.free.scroll_down = "down".into();
    });
    t.tap("ctrl");
    t.tap("down");
    assert!(t.io.calls.contains(&Call::Scroll(0, -1)));
}
