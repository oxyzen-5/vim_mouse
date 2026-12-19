//! Grid mode state and geometry: which keys have been typed and where they point.
//! Drawing lives in `render.rs`; this file only knows positions.

use crate::config::Config;
use crate::hints::Hint;
use crate::platform::{Point, Rect};

/// A rectangle in float coordinates (global).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl FRect {
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// A past action drawn on the grid while the history is open: its number, where it
/// lands, and for a drag where it drops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub label: String,
    pub at: Point,
    pub to: Option<Point>,
    pub selected: bool,
}

/// Stop zooming once the next level's boxes would be closer than this.
pub const MIN_SUB_STEP: f64 = 3.0;

pub struct Grid {
    pub rows: usize,
    pub cols: usize,
    pub keys: Vec<char>,
    pub sub_size: i32,
    pub sub_keys: Vec<String>,
    /// The monitor the grid covers.
    pub screen: Rect,
    pub visible: bool,
    /// First key typed.
    pub prefix: Option<char>,
    /// (row, col) once two keys are typed.
    pub cell: Option<(usize, usize)>,
    /// Digits picked so far, 0..8 each; each one zooms into its box.
    pub subs: Vec<usize>,
    /// Global point a grid drag started at, drawn as a line.
    pub drag_from: Option<Point>,
    /// Numbered past actions, while the history key is browsing them.
    pub marks: Vec<Mark>,
    /// Your usual targets on this screen, most picked first: ringed and numbered.
    pub hot: Vec<(usize, usize)>,
    /// For each of `hot`: the exact point you usually pick in that cell, where its
    /// two keys land instead of the cell's centre.
    pub hot_at: Vec<Point>,
    /// For each of `hot`: the clickable element there, once the accessibility tree
    /// has named one small enough to land on its centre; outlined on the grid.
    pub hot_el: Vec<Option<Rect>>,
    /// Hint mode: labels on the window's clickable elements instead of the cells.
    pub hint_mode: bool,
    /// Its labels (empty while they are being found), the keys typed of one, and the
    /// one picked (the pointer is on it).
    pub hints: Vec<Hint>,
    pub hint_typed: String,
    pub hint_sel: Option<usize>,
    /// Bumped on every change, so the renderer knows when to redraw.
    pub version: u64,
}

impl Grid {
    pub fn new(cfg: &Config) -> Grid {
        let g = &cfg.grid;
        Grid {
            rows: g.rows,
            cols: g.cols,
            keys: g.keys.to_lowercase().chars().collect(),
            sub_size: g.subgrid_size as i32,
            sub_keys: g.subgrid_keys.chars().map(|c| c.to_uppercase().to_string()).collect(),
            screen: Rect::new(0, 0, 1920, 1080),
            visible: false,
            prefix: None,
            cell: None,
            subs: Vec::new(),
            drag_from: None,
            marks: Vec::new(),
            hot: Vec::new(),
            hot_at: Vec::new(),
            hot_el: Vec::new(),
            hint_mode: false,
            hints: Vec::new(),
            hint_typed: String::new(),
            hint_sel: None,
            version: 0,
        }
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    // -- selection state ---------------------------------------------------
    pub fn set_marks(&mut self, marks: Vec<Mark>) {
        if self.marks != marks {
            self.marks = marks;
            self.changed();
        }
    }

    /// Usual targets, most picked first: each cell and the exact point picked in it.
    pub fn set_hot(&mut self, hot: Vec<((usize, usize), Point)>) {
        let (cells, at): (Vec<_>, Vec<_>) = hot.into_iter().unzip();
        if self.hot != cells || self.hot_at != at {
            self.hot_el = vec![None; cells.len()];
            self.hot = cells;
            self.hot_at = at;
            self.changed();
        }
    }

    /// Usual targets as the accessibility tree placed them: cell, landing point, and
    /// the element outlined there, if any.
    pub fn set_hot_els(&mut self, rings: Vec<((usize, usize), Point, Option<Rect>)>) {
        let cells: Vec<_> = rings.iter().map(|r| r.0).collect();
        let at: Vec<_> = rings.iter().map(|r| r.1).collect();
        let els: Vec<_> = rings.iter().map(|r| r.2).collect();
        if self.hot != cells || self.hot_at != at || self.hot_el != els {
            (self.hot, self.hot_at, self.hot_el) = (cells, at, els);
            self.changed();
        }
    }

    /// Where a cell's two keys put the pointer: your usual point in a ringed cell,
    /// else its centre.
    pub fn landing(&self, r: usize, c: usize) -> Point {
        match self.hot.iter().position(|&h| h == (r, c)) {
            Some(i) => self.hot_at.get(i).copied().unwrap_or_else(|| self.cell_center(r, c)),
            None => self.cell_center(r, c),
        }
    }

    /// Turn hint mode on (no labels yet) or off.
    pub fn set_hint_mode(&mut self, on: bool) {
        self.hint_mode = on;
        self.hints.clear();
        self.hint_typed.clear();
        self.hint_sel = None;
        self.changed();
    }

    pub fn set_hints(&mut self, hints: Vec<Hint>) {
        self.hints = hints;
        self.hint_typed.clear();
        self.hint_sel = None;
        self.changed();
    }

    /// Type one key of a label. Returns the picked hint once a whole label is typed;
    /// a key no label goes on with is ignored.
    pub fn type_hint(&mut self, k: char) -> Option<&Hint> {
        let mut typed = self.hint_typed.clone();
        typed.push(k);
        if !self.hints.iter().any(|h| h.label.starts_with(&typed)) {
            return None;
        }
        self.changed();
        if let Some(i) = self.hints.iter().position(|h| h.label == typed) {
            self.hint_typed.clear();
            self.hint_sel = Some(i);
            return self.hints.get(i);
        }
        self.hint_typed = typed;
        self.hint_sel = None;
        None
    }

    /// Backspace in hint mode: take back a typed key. False: nothing was typed.
    pub fn untype_hint(&mut self) -> bool {
        let took = self.hint_typed.pop().is_some() || self.hint_sel.take().is_some();
        self.changed();
        took
    }

    /// The cell holding global point `p` on this screen, if it is on it.
    pub fn cell_at(&self, (px, py): Point) -> Option<(usize, usize)> {
        let s = self.screen;
        if !s.contains((px, py)) || s.w <= 0 || s.h <= 0 {
            return None;
        }
        let c = ((px - s.x) as i64 * self.cols as i64 / s.w as i64) as usize;
        let r = ((py - s.y) as i64 * self.rows as i64 / s.h as i64) as usize;
        Some((r.min(self.rows - 1), c.min(self.cols - 1)))
    }

    /// The keys that pick a cell and its 3x3 boxes, e.g. "BC5".
    pub fn label(&self, (r, c): (usize, usize), subs: &[usize]) -> String {
        let key = |i: usize| self.keys.get(i).map_or('?', |k| k.to_ascii_uppercase());
        let mut s = format!("{}{}", key(r), key(c));
        for &i in subs {
            s += self.sub_keys.get(i).map_or("?", |k| k.as_str());
        }
        s
    }

    pub fn reset(&mut self) {
        self.prefix = None;
        self.cell = None;
        self.subs.clear();
        self.changed();
    }

    pub fn show_on(&mut self, screen: Rect) {
        self.screen = screen;
        self.hot.clear();
        self.hot_at.clear();
        self.hot_el.clear();
        self.set_hint_mode(false);
        self.visible = true;
        self.reset();
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.marks.clear();
        // the usual targets stay: a click hides the grid before its action is learnt,
        // and it must be learnt where it landed; the next show_on sets them again
        self.changed();
    }

    /// Feed one grid key. Returns the new pointer position, or None.
    pub fn type_key(&mut self, k: char) -> Option<Point> {
        let idx = self.keys.iter().position(|&c| c == k)?;
        if self.cell.is_some() {
            // start a new selection
            self.cell = None;
            self.subs.clear();
            self.prefix = None;
        }
        match self.prefix {
            None => {
                if idx < self.rows {
                    self.prefix = Some(k);
                }
                self.changed();
                None
            }
            Some(p) => {
                if idx >= self.cols {
                    return None;
                }
                let row = self.keys.iter().position(|&c| c == p).unwrap_or(0);
                self.cell = Some((row, idx));
                self.prefix = None;
                self.changed();
                Some(self.landing(row, idx))
            }
        }
    }

    pub fn max_sub_depth(&self) -> usize {
        let mut depth = 1;
        let mut size = self.sub_size as f64 / 3.0;
        while size / 3.0 >= MIN_SUB_STEP {
            depth += 1;
            size /= 3.0;
        }
        depth
    }

    /// Pick box i of the current 3x3; the next digit refines inside that box.
    /// At the deepest level a digit replaces the last pick instead.
    pub fn select_sub(&mut self, i: usize) -> Option<Point> {
        self.cell?;
        if self.subs.len() < self.max_sub_depth() {
            self.subs.push(i);
        } else if let Some(last) = self.subs.last_mut() {
            *last = i;
        }
        self.changed();
        self.target()
    }

    /// Step back one key. Returns where the pointer should go, or None.
    pub fn undo(&mut self) -> Option<Point> {
        let mut pos = None;
        if !self.subs.is_empty() {
            self.subs.pop();
            pos = self.target();
        } else if let Some((r, _)) = self.cell {
            self.prefix = Some(self.keys[r]);
            self.cell = None;
        } else {
            self.prefix = None;
        }
        self.changed();
        pos
    }

    // -- geometry (global coordinates) ---------------------------------------
    pub fn cell_size(&self) -> (f64, f64) {
        (self.screen.w as f64 / self.cols as f64, self.screen.h as f64 / self.rows as f64)
    }

    pub fn cell_center(&self, r: usize, c: usize) -> Point {
        let (cw, ch) = self.cell_size();
        (
            (self.screen.x as f64 + (c as f64 + 0.5) * cw) as i32,
            (self.screen.y as f64 + (r as f64 + 0.5) * ch) as i32,
        )
    }

    /// The 3x3 panel around the picked cell, kept on the screen.
    pub fn sub_rect(&self) -> Rect {
        let (r, c) = self.cell.unwrap_or((0, 0));
        let (cx, cy) = self.cell_center(r, c);
        let g = self.screen;
        let s = self.sub_size;
        let x = (cx - s / 2).max(g.x).min(g.x + g.w - s);
        let y = (cy - s / 2).max(g.y).min(g.y + g.h - s);
        Rect::new(x, y, s, s)
    }

    pub fn sub_box(r: FRect, i: usize) -> FRect {
        let step = r.w / 3.0;
        FRect { x: r.x + (i % 3) as f64 * step, y: r.y + (i / 3) as f64 * step, w: step, h: step }
    }

    /// The square split by the depth-th 3x3 (0 = the panel), global coordinates.
    pub fn sub_region(&self, depth: usize) -> FRect {
        let s = self.sub_rect();
        let mut r = FRect { x: s.x as f64, y: s.y as f64, w: s.w as f64, h: s.h as f64 };
        for &i in self.subs.iter().take(depth) {
            r = Grid::sub_box(r, i);
        }
        r
    }

    /// Landing point of digit i on the first-level panel.
    #[cfg(test)]
    pub fn sub_center(&self, i: usize) -> Point {
        let (x, y) = Grid::sub_box(self.sub_region(0), i).center();
        (x as i32, y as i32)
    }

    /// Where the pointer goes for the current selection (global), or None.
    pub fn target(&self) -> Option<Point> {
        let (r, c) = self.cell?;
        if self.subs.is_empty() {
            return Some(self.landing(r, c));
        }
        let (x, y) = self.sub_region(self.subs.len()).center();
        Some((x as i32, y as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        let mut g = Grid::new(&Config::default());
        g.show_on(Rect::new(0, 0, 1280, 720));
        g
    }

    #[test]
    fn two_letters_pick_a_cell() {
        let mut g = grid();
        assert_eq!(g.type_key('b'), None);
        assert_eq!(g.prefix, Some('b'));
        let p = g.type_key('c').unwrap();
        assert_eq!(g.cell, Some((1, 2)));
        assert_eq!(p, g.cell_center(1, 2));
    }

    #[test]
    fn digits_refine_and_zoom() {
        let mut g = grid();
        g.type_key('b');
        g.type_key('c');
        assert_eq!(g.select_sub(4), Some(g.sub_center(4)));
        let (cx, cy) = g.sub_center(4);
        let step = g.sub_size as f64 / 3.0;
        let (x, y) = g.select_sub(5).unwrap();
        assert!((x as f64 - (cx as f64 + step / 3.0)).abs() <= 1.0);
        assert!((y - cy).abs() <= 1);
        assert_eq!(g.subs, vec![4, 5]);
    }

    #[test]
    fn zoom_stops_at_the_deepest_level() {
        let mut g = grid();
        g.type_key('b');
        g.type_key('c');
        assert_eq!(g.max_sub_depth(), 3); // 96 px: steps of 32, 10.7, 3.6
        for _ in 0..3 {
            g.select_sub(4);
        }
        g.select_sub(0);
        assert_eq!(g.subs, vec![4, 4, 0]);
    }

    #[test]
    fn a_ringed_cell_lands_on_its_usual_point_and_digits_refine_as_usual() {
        let mut g = grid();
        let usual = (g.cell_center(1, 2).0 + 15, g.cell_center(1, 2).1 - 6);
        g.set_hot(vec![((1, 2), usual)]);
        g.type_key('b');
        assert_eq!(g.type_key('c'), Some(usual));
        // the 3x3 stays around the cell, so a refined pick lands where it always did
        let five = g.sub_center(4);
        assert_eq!(g.select_sub(4), Some(five));
        assert_eq!(g.undo(), Some(usual));
        // other cells still land on their centre
        g.type_key('b');
        assert_eq!(g.type_key('d'), Some(g.cell_center(1, 3)));
        g.show_on(g.screen);
        assert_eq!(g.landing(1, 2), g.cell_center(1, 2));
    }

    #[test]
    fn undo_steps_back_one_key_at_a_time() {
        let mut g = grid();
        g.type_key('b');
        g.type_key('c');
        g.select_sub(4);
        g.select_sub(5);
        assert_eq!(g.undo(), Some(g.sub_center(4)));
        assert_eq!(g.undo(), Some(g.cell_center(1, 2)));
        assert_eq!(g.undo(), None);
        assert_eq!(g.cell, None);
        assert_eq!(g.prefix, Some('b'));
        assert_eq!(g.undo(), None);
        assert_eq!(g.prefix, None);
    }

    #[test]
    fn panel_stays_on_screen_at_corners() {
        let mut g = grid();
        g.type_key('a');
        g.type_key('a');
        let r = g.sub_rect();
        assert_eq!((r.x, r.y), (0, 0));
        g.type_key('z');
        g.type_key('z');
        let r = g.sub_rect();
        assert_eq!((r.right(), r.bottom()), (1280, 720));
    }

    #[test]
    fn a_digit_before_a_cell_does_nothing() {
        let mut g = grid();
        assert_eq!(g.select_sub(4), None);
        assert!(g.subs.is_empty());
    }

    #[test]
    fn a_third_letter_starts_over() {
        let mut g = grid();
        g.type_key('b');
        g.type_key('c');
        g.select_sub(1);
        assert_eq!(g.type_key('d'), None);
        assert_eq!((g.cell, g.prefix, g.subs.len()), (None, Some('d'), 0));
    }
}
