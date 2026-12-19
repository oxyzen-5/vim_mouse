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
    assert_eq!(t.ctl.last.as_ref().map(|a| a.pick.as_ref().unwrap().cell), Some((1, 2)));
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
