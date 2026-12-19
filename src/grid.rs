//! Grid mode state and geometry: which keys have been typed and where they point.
//! Drawing lives in `render.rs`; this file only knows positions.

use crate::config::Config;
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
            version: 0,
        }
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    // -- selection state ---------------------------------------------------
    pub fn reset(&mut self) {
        self.prefix = None;
        self.cell = None;
        self.subs.clear();
        self.changed();
    }

    pub fn show_on(&mut self, screen: Rect) {
        self.screen = screen;
        self.visible = true;
        self.reset();
    }

    pub fn hide(&mut self) {
        self.visible = false;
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
                Some(self.cell_center(row, idx))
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
            return Some(self.cell_center(r, c));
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
