//! Everything vim_mouse draws, rendered to tiny-skia pixmaps: the grid with its
//! 3x3 panel, the free-mode pointer HUD, click ripples, toasts and the help sheet.
//! Text is drawn from the bundled DejaVu Sans Bold glyph outlines, so it can be
//! filled and outlined like any other path.

use std::cell::RefCell;
use std::collections::HashMap;

use ab_glyph::{Font, FontRef, OutlineCurve};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect as SkRect, Stroke,
    StrokeDash, Transform,
};

use crate::config::Config;
use crate::controller::{Hud, Kind};
use crate::grid::{FRect, Grid};
use crate::keys::{norm, pretty};
use crate::platform::{Point, Rect};

static FONT_BYTES: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");
/// Liberation Serif (metrics of Times New Roman, SIL OFL), for what is drawn on
/// the grid: its letters and the 3x3 digits.
static GRID_FONT_BYTES: &[u8] = include_bytes!("../assets/LiberationSerif-Regular.ttf");

thread_local! {
    static GRID_TEXT: Text = Text::with_font(GRID_FONT_BYTES);
}

// ---- colours ----------------------------------------------------------------------
/// `a` blended towards `b` by `t` (0 to 1).
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2), m(a.3, b.3))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub fn alpha(self, a: f64) -> Rgba {
        Rgba(self.0, self.1, self.2, a.clamp(0.0, 255.0) as u8)
    }
    fn sk(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, self.3)
    }
}

const WHITE: Rgba = Rgba(255, 255, 255, 255);
/// Letters on the cells around the 3x3 panel breathe between white and this bright
/// green, so they mark where it is.
const AROUND: Rgba = Rgba(60, 255, 110, 255);

/// "#rgb", "#rrggbb", "#aarrggbb" (Qt order) or a few colour names.
pub fn parse_color(s: &str) -> Option<Rgba> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let v = |i: usize, n: usize| u8::from_str_radix(&hex[i..i + n], 16).ok();
        return match hex.len() {
            3 => Some(Rgba(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17, 255)),
            6 => Some(Rgba(v(0, 2)?, v(2, 2)?, v(4, 2)?, 255)),
            8 => Some(Rgba(v(2, 2)?, v(4, 2)?, v(6, 2)?, v(0, 2)?)),
            _ => None,
        };
    }
    Some(match s.to_lowercase().as_str() {
        "black" => Rgba(0, 0, 0, 255),
        "white" => Rgba(255, 255, 255, 255),
        "red" => Rgba(255, 0, 0, 255),
        "green" => Rgba(0, 128, 0, 255),
        "blue" => Rgba(0, 0, 255, 255),
        "yellow" => Rgba(255, 255, 0, 255),
        "orange" => Rgba(255, 165, 0, 255),
        "cyan" => Rgba(0, 255, 255, 255),
        "magenta" => Rgba(255, 0, 255, 255),
        "gray" | "grey" => Rgba(128, 128, 128, 255),
        _ => return None,
    })
}

/// Colours and sizes for everything vim_mouse draws, from the config's theme section.
#[derive(Clone, Debug)]
pub struct Theme {
    pub accent: Rgba,
    pub free: Rgba,
    pub drag: Rgba,
    pub warn: Rgba,
    pub tint: Rgba,
    pub ink: Rgba,
    pub panel: Rgba,
    pub line: Rgba,
    pub label_scale: f64,
    /// Edge around grid letters: its colour (contrasting with `ink`) and width; 0 = none.
    pub halo: Rgba,
    pub outline: f32,
}

impl Theme {
    pub fn new(cfg: &Config) -> Theme {
        let t = &cfg.theme;
        let d = crate::config::Theme::default();
        let color = |v: &str, dv: &str| parse_color(v).or_else(|| parse_color(dv)).unwrap_or(WHITE);
        let dark = t.style.to_lowercase() != "light";
        let dim = if t.dim.is_finite() { t.dim.clamp(0.0, 1.0) } else { d.dim };
        let label_scale = if t.label_size.is_finite() { t.label_size.clamp(0.5, 2.0) } else { 1.0 };
        let a = (255.0 * dim) as u8;
        Theme {
            accent: color(&t.accent, &d.accent),
            free: color(&t.free, &d.free),
            drag: color(&t.drag, &d.drag),
            warn: color(&t.warn, &d.warn),
            tint: if dark { Rgba(0, 0, 0, a) } else { Rgba(255, 255, 255, a) },
            ink: if dark { Rgba(242, 242, 242, 255) } else { Rgba(28, 28, 32, 255) },
            panel: if dark { Rgba(22, 22, 26, 232) } else { Rgba(250, 250, 252, 240) },
            line: if dark { Rgba(255, 255, 255, 26) } else { Rgba(0, 0, 0, 30) },
            label_scale,
            halo: if dark { Rgba(0, 0, 0, 255) } else { Rgba(255, 255, 255, 255) },
            outline: if t.label_outline.is_finite() { t.label_outline.clamp(0.0, 8.0) as f32 } else { d.label_outline as f32 },
        }
    }

    pub fn kind(&self, k: Kind) -> Rgba {
        match k {
            Kind::Grid => self.accent,
            Kind::Free => self.free,
            Kind::Drag => self.drag,
            Kind::Warn => self.warn,
            Kind::Info => self.ink,
        }
    }
}

// ---- text ---------------------------------------------------------------------------
/// Glyph outlines from the bundled font, cached per character at 1 px per em.
pub struct Text {
    font: FontRef<'static>,
    upem: f32,
    cache: RefCell<HashMap<char, Option<Path>>>,
}

impl Text {
    pub fn new() -> Text {
        Text::with_font(FONT_BYTES)
    }

    fn with_font(bytes: &'static [u8]) -> Text {
        let font = FontRef::try_from_slice(bytes).expect("bundled font");
        let upem = font.units_per_em().unwrap_or(2048.0);
        Text { font, upem, cache: RefCell::new(HashMap::new()) }
    }

    fn glyph(&self, c: char) -> Option<Path> {
        if let Some(p) = self.cache.borrow().get(&c) {
            return p.clone();
        }
        let id = self.font.glyph_id(c);
        let k = 1.0 / self.upem;
        let path = self.font.outline(id).and_then(|o| {
            let mut pb = PathBuilder::new();
            let mut last: Option<ab_glyph::Point> = None;
            let pt = |p: ab_glyph::Point| (p.x * k, -p.y * k);
            for curve in &o.curves {
                let start = match curve {
                    OutlineCurve::Line(a, _) | OutlineCurve::Quad(a, _, _) | OutlineCurve::Cubic(a, _, _, _) => *a,
                };
                if last != Some(start) {
                    if last.is_some() {
                        pb.close();
                    }
                    let (x, y) = pt(start);
                    pb.move_to(x, y);
                }
                match curve {
                    OutlineCurve::Line(_, b) => {
                        let (x, y) = pt(*b);
                        pb.line_to(x, y);
                        last = Some(*b);
                    }
                    OutlineCurve::Quad(_, b, c) => {
                        let ((x1, y1), (x, y)) = (pt(*b), pt(*c));
                        pb.quad_to(x1, y1, x, y);
                        last = Some(*c);
                    }
                    OutlineCurve::Cubic(_, b, c, d) => {
                        let ((x1, y1), (x2, y2), (x, y)) = (pt(*b), pt(*c), pt(*d));
                        pb.cubic_to(x1, y1, x2, y2, x, y);
                        last = Some(*d);
                    }
                }
            }
            pb.close();
            pb.finish()
        });
        self.cache.borrow_mut().insert(c, path.clone());
        path
    }

    /// Width of `s` at `px` (em size, like Qt's pixel size).
    pub fn width(&self, s: &str, px: f32) -> f32 {
        let k = px / self.upem;
        let mut w = 0.0;
        let mut prev = None;
        for c in s.chars() {
            let id = self.font.glyph_id(c);
            if let Some(p) = prev {
                w += self.font.kern_unscaled(p, id) * k;
            }
            w += self.font.h_advance_unscaled(id) * k;
            prev = Some(id);
        }
        w
    }

    pub fn ascent(&self, px: f32) -> f32 {
        self.font.ascent_unscaled() * px / self.upem
    }

    /// Positive, like Qt's descent.
    pub fn descent(&self, px: f32) -> f32 {
        -self.font.descent_unscaled() * px / self.upem
    }

    /// `s` as one path, baseline starting at (x, y).
    pub fn path(&self, s: &str, px: f32, x: f32, y: f32) -> Option<Path> {
        let k = px / self.upem;
        let mut pb = PathBuilder::new();
        let mut pen = x;
        let mut prev = None;
        for c in s.chars() {
            let id = self.font.glyph_id(c);
            if let Some(p) = prev {
                pen += self.font.kern_unscaled(p, id) * k;
            }
            if let Some(g) = self.glyph(c).and_then(|g| g.transform(Transform::from_row(px, 0.0, 0.0, px, pen, y))) {
                pb.push_path(&g);
            }
            pen += self.font.h_advance_unscaled(id) * k;
            prev = Some(id);
        }
        pb.finish()
    }

    /// Baseline start so `s` is centred on (cx, cy).
    pub fn centred(&self, s: &str, px: f32, cx: f32, cy: f32) -> (f32, f32) {
        (cx - self.width(s, px) / 2.0, cy + (self.ascent(px) - self.descent(px)) / 2.0)
    }
}

// ---- canvas -------------------------------------------------------------------------
/// A pixmap plus the scale from coordinate units to its pixels.
pub struct Canvas {
    pub pm: Pixmap,
    ts: Transform,
}

pub fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0);
    // quarter circles as cubics (kappa = 0.5523)
    let k = r * 0.447_715;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + k, x + k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    pb.finish()
}

impl Canvas {
    /// A clear canvas `w` x `h` units at `ratio` pixels per unit.
    pub fn new(w: f32, h: f32, ratio: f32) -> Canvas {
        let pw = ((w * ratio).ceil() as u32).max(1);
        let ph = ((h * ratio).ceil() as u32).max(1);
        Canvas { pm: Pixmap::new(pw, ph).expect("canvas size"), ts: Transform::from_scale(ratio, ratio) }
    }

    fn paint(c: Rgba) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(c.sk());
        p.anti_alias = true;
        p
    }

    pub fn fill(&mut self, path: Option<Path>, c: Rgba) {
        if let Some(p) = path {
            self.pm.fill_path(&p, &Canvas::paint(c), FillRule::Winding, self.ts, None);
        }
    }

    pub fn stroke(&mut self, path: Option<Path>, c: Rgba, width: f32) {
        self.stroke_with(path, c, Stroke { width, ..Stroke::default() });
    }

    fn stroke_with(&mut self, path: Option<Path>, c: Rgba, s: Stroke) {
        if let Some(p) = path {
            self.pm.stroke_path(&p, &Canvas::paint(c), &s, self.ts, None);
        }
    }

    pub fn dashed(&mut self, path: Option<Path>, c: Rgba, width: f32) {
        let s = Stroke { width, dash: StrokeDash::new(vec![width * 4.0, width * 2.0], 0.0), ..Stroke::default() };
        self.stroke_with(path, c, s);
    }

    pub fn fill_all(&mut self, c: Rgba) {
        let (w, h) = (self.pm.width() as f32, self.pm.height() as f32);
        if let Some(r) = SkRect::from_xywh(0.0, 0.0, w, h) {
            self.pm.fill_rect(r, &Canvas::paint(c), Transform::identity(), None);
        }
    }

    /// Make a shape (in units) fully transparent again: the screen shows as is.
    pub fn clear(&mut self, path: Option<Path>) {
        if let Some(path) = path {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.blend_mode = tiny_skia::BlendMode::Clear;
            self.pm.fill_path(&path, &p, FillRule::Winding, self.ts, None);
        }
    }

    /// Text filled in one colour, baseline at (x, y).
    pub fn text(&mut self, t: &Text, s: &str, px: f32, x: f32, y: f32, c: Rgba) {
        self.fill(t.path(s, px, x, y), c);
    }

    /// Text over an edge of `halo` colour, `width` px wide; plain text for width 0.
    #[allow(clippy::too_many_arguments)]
    pub fn haloed_text(&mut self, t: &Text, s: &str, px: f32, x: f32, y: f32, fill: Rgba, halo: Rgba, width: f32) {
        let path = t.path(s, px, x, y);
        if width > 0.0 {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
            self.stroke_with(path.clone(), halo, stroke);
        }
        self.fill(path, fill);
    }
}

// ---- grid ---------------------------------------------------------------------------
/// The full-screen grid for `g.screen`. `cursor` is where a drag line ends
/// when there is no target yet. Grid text uses the grid font (`GRID_TEXT`), not `_text`.
/// `pulse` (0 to 1) blends the letters around the 3x3 panel from white to green.
pub fn draw_grid(g: &Grid, theme: &Theme, _text: &Text, ratio: f32, cursor: Point, pulse: f32) -> Pixmap {
    let t = theme;
    let (w, h) = (g.screen.w as f32, g.screen.h as f32);
    let mut cv = Canvas::new(w, h, ratio);
    let (ox, oy) = (g.screen.x as f32, g.screen.y as f32);
    let (cw, ch) = (w / g.cols as f32, h / g.rows as f32);
    cv.fill_all(t.tint);
    if g.hint_mode {
        draw_hints(&mut cv, g, t, cursor);
        return cv.pm;
    }

    let mut pb = PathBuilder::new();
    for c in 1..g.cols {
        let x = (c as f32 * cw).round() + 0.5;
        pb.move_to(x, 0.0);
        pb.line_to(x, h);
    }
    for r in 1..g.rows {
        let y = (r as f32 * ch).round() + 0.5;
        pb.move_to(0.0, y);
        pb.line_to(w, y);
    }
    cv.stroke(pb.finish(), t.line, 1.0);

    let px = 9.0_f32.max((cw / 2.6).min(ch * 0.5) * t.label_scale as f32);
    let big = px * 1.45;
    let row_sel = g.prefix.and_then(|p| g.keys.iter().position(|&k| k == p));
    if let Some(r) = row_sel {
        cv.fill(rounded_rect(2.0, r as f32 * ch + 1.0, w - 4.0, ch - 2.0, 6.0), t.accent.alpha(46.0));
    }

    // your usual targets: before a cell is picked and outside the history; once a row
    // key is typed, only the ones in that row
    let hot_on = g.cell.is_none() && g.marks.is_empty();
    let hot_rank = |r: usize, c: usize| {
        if !hot_on || row_sel.is_some_and(|s| s != r) {
            return None;
        }
        g.hot.iter().position(|&h| h == (r, c))
    };
    // drawn under the letters, so a ring or a button outline never hides them
    for (i, &(r, c)) in g.hot.iter().enumerate() {
        if hot_rank(r, c).is_none() {
            continue;
        }
        let (x, y) = (c as f32 * cw, r as f32 * ch);
        let cell = rounded_rect(x + 1.5, y + 1.5, cw - 3.0, ch - 3.0, 4.0);
        cv.fill(cell.clone(), t.accent.alpha(46.0));
        cv.stroke(cell, t.accent, 2.0);
        // the button or link the accessibility tree found there, which the keys land on
        if let Some(Some(el)) = g.hot_el.get(i) {
            let (ex, ey) = (el.x as f32 - ox, el.y as f32 - oy);
            let outline = rounded_rect(ex + 0.5, ey + 0.5, el.w as f32 - 1.0, el.h as f32 - 1.0, 3.0);
            cv.stroke(outline.clone(), Rgba(0, 0, 0, 150), 3.0);
            cv.stroke(outline, t.accent, 1.5);
            cv.fill(PathBuilder::from_circle(ex + el.w as f32 / 2.0, ey + el.h as f32 / 2.0, 2.5), t.accent);
        }
    }

    let faint = t.ink.alpha(38.0);
    let ink = t.ink.alpha(245.0);
    // the edge fades with its letters: faint rows get a faint edge, not dark smudges
    let edge = |fill: Rgba| t.halo.alpha(fill.3 as f64 * 0.85);
    let around = mix(ink, AROUND, pulse);
    // keep labels out from under the 3x3 panel so the page behind it stays clear
    let clear = g.cell.map(|_| {
        let s = g.sub_rect();
        (s.x as f32 - ox - 4.0, s.y as f32 - oy - 4.0, s.w as f32 + 8.0, s.h as f32 + 8.0)
    });
    for r in 0..g.rows {
        for c in 0..g.cols {
            if g.cell == Some((r, c)) {
                continue;
            }
            let (x, y) = (c as f32 * cw, r as f32 * ch);
            let hits = |(sx, sy, sw, sh): (f32, f32, f32, f32)| x < sx + sw && sx < x + cw && y < sy + sh && sy < y + ch;
            if clear.is_some_and(hits) {
                continue;
            }
            // the ring of cells just around the 3x3 panel: faded green, so the eye finds it
            let near = clear.is_some_and(|(sx, sy, sw, sh)| hits((sx - cw, sy - ch, sw + 2.0 * cw, sh + 2.0 * ch)));
            let a = g.keys[r].to_uppercase().to_string();
            let b = g.keys[c].to_uppercase().to_string();
            let (mx, my) = (x + cw / 2.0, y + ch / 2.0);
            let hot = hot_rank(r, c).is_some();
            match row_sel {
                None if hot => two_tone(&mut cv, px, mx, my, &a, &b, t.accent, edge(t.accent), t.outline),
                None if near => two_tone(&mut cv, px, mx, my, &a, &b, around, edge(around), t.outline),
                None => two_tone(&mut cv, px, mx, my, &a, &b, ink, edge(ink), t.outline),
                Some(sel) if sel == r => {
                    // only the second key matters now
                    GRID_TEXT.with(|text| {
                        let (bx, by) = text.centred(&b, big, mx, my);
                        cv.haloed_text(text, &b, big, bx, by, t.accent, edge(t.accent), t.outline);
                    });
                }
                Some(_) => two_tone(&mut cv, px, mx, my, &a, &b, faint, edge(faint), t.outline),
            }
        }
    }

    if let Some((sx, sy, sw, sh)) = clear {
        // the cells left blank around the 3x3 panel (between it and the green ring):
        // no dim and no lines, the screen shows through untouched
        let c0 = (sx / cw).floor().max(0.0);
        let r0 = (sy / ch).floor().max(0.0);
        let c1 = ((sx + sw) / cw).ceil().min(g.cols as f32);
        let r1 = ((sy + sh) / ch).ceil().min(g.rows as f32);
        // rounded like the panel inside it
        cv.clear(rounded_rect(c0 * cw, r0 * ch, (c1 - c0) * cw, (r1 - r0) * ch, 12.0));
    }

    if let Some((r, c)) = g.cell {
        // outline only: no tint over the target; faint, it sits under the 3x3
        cv.dashed(
            rounded_rect(c as f32 * cw + 1.0, r as f32 * ch + 1.0, cw - 2.0, ch - 2.0, 5.0),
            Rgba(255, 255, 255, 70),
            1.0,
        );
        let s = g.sub_rect();
        let sr = FRect { x: (s.x as f32 - ox) as f64, y: (s.y as f32 - oy) as f64, w: s.w as f64, h: s.h as f64 };
        let mark = if g.drag_from.is_some() { t.drag } else { t.accent };
        let (sx, sy, sw) = (sr.x as f32, sr.y as f32, sr.w as f32);
        // see-through 3x3 panel: hairlines only (dark + light, both faint), nothing hidden;
        // no fill of its own, so the screen under it stays as dim as the rest of the grid
        cv.stroke(rounded_rect(sx, sy, sw, sw, 8.0), Rgba(0, 0, 0, 40), 2.0);
        cv.stroke(rounded_rect(sx, sy, sw, sw, 8.0), Rgba(255, 255, 255, 70), 1.0);
        let step = sw / 3.0;
        for k in [1.0, 2.0] {
            for (col, wd) in [(Rgba(0, 0, 0, 30), 2.0), (Rgba(255, 255, 255, 45), 1.0)] {
                cv.stroke(line(sx + k * step, sy + 3.0, sx + k * step, sy + sw - 3.0), col, wd);
                cv.stroke(line(sx + 3.0, sy + k * step, sx + sw - 3.0, sy + k * step), col, wd);
            }
        }
        let first = g.subs.first().copied();
        let deep = g.max_sub_depth() > 1;
        for i in 0..9 {
            if first == Some(i) && deep {
                continue; // the finer 3x3 is drawn in this box
            }
            let (bx, by) = Grid::sub_box(sr, i).center();
            // the digit sits on its landing point: the pointer goes to its centre
            let picked = first == Some(i);
            let fill = if picked { mark } else { WHITE };
            digit(&mut cv, &g.sub_keys[i], bx as f32, by as f32, 9.0_f32.max(step * 0.42), 3.0, fill, picked);
        }
        // deeper levels: each picked box is split again into a finer 3x3 (same digit layout)
        for depth in 1..=g.subs.len() {
            if depth == g.subs.len() && depth == g.max_sub_depth() {
                break; // deepest pick: nothing finer to show
            }
            let r = g.sub_region(depth);
            let local = FRect { x: r.x - ox as f64, y: r.y - oy as f64, w: r.w, h: r.h };
            draw_zoom(&mut cv, g, local, g.subs.get(depth).copied(), mark);
        }
    }

    if let Some((ax, ay)) = g.drag_from {
        let (ex, ey) = g.target().unwrap_or(cursor);
        let a = (ax as f32 - ox, ay as f32 - oy);
        cv.dashed(line(a.0, a.1, ex as f32 - ox, ey as f32 - oy), t.drag, 2.5);
        cv.fill(PathBuilder::from_circle(a.0, a.1, 5.0), t.drag);
    }
    draw_marks(&mut cv, g, t, px);
    cv.pm
}

/// Hint mode: a label on each clickable element instead of the cells. Your usual
/// targets' labels are in the grid colour; once keys are typed only the labels that
/// go on with them stay, the typed part dimmed; the picked element is outlined.
fn draw_hints(cv: &mut Canvas, g: &Grid, t: &Theme, cursor: Point) {
    let (ox, oy) = (g.screen.x as f32, g.screen.y as f32);
    let px = (13.0 * t.label_scale as f32).floor();
    if let Some(h) = g.hint_sel.and_then(|i| g.hints.get(i)) {
        let r = h.rect;
        let outline = rounded_rect(r.x as f32 - ox - 1.0, r.y as f32 - oy - 1.0, r.w as f32 + 2.0, r.h as f32 + 2.0, 4.0);
        cv.stroke(outline.clone(), Rgba(0, 0, 0, 160), 4.0);
        cv.stroke(outline, t.accent, 2.0);
    }
    for (i, h) in g.hints.iter().enumerate() {
        if !h.label.starts_with(&g.hint_typed) || g.hint_sel.is_some_and(|s| s != i) && !g.hint_typed.is_empty() {
            continue;
        }
        let label = h.label.to_uppercase();
        GRID_TEXT.with(|text| {
            let tw = text.width(&label, px);
            let (bw, bh) = (tw + 8.0, px + 6.0);
            // on the element's top left corner, kept on the screen
            let bx = (h.rect.x as f32 - ox - 2.0).clamp(0.0, (g.screen.w as f32 - bw).max(0.0));
            let by = (h.rect.y as f32 - oy - 2.0).clamp(0.0, (g.screen.h as f32 - bh).max(0.0));
            let picked = g.hint_sel == Some(i);
            let (bg, ink) = if h.usual || picked { (t.accent, Rgba(0, 0, 0, 255)) } else { (Rgba(20, 20, 24, 235), WHITE) };
            cv.fill(rounded_rect(bx, by, bw, bh, 4.0), bg);
            cv.stroke(rounded_rect(bx, by, bw, bh, 4.0), Rgba(0, 0, 0, 180), 1.0);
            let (lx, ly) = text.centred(&label, px, bx + bw / 2.0, by + bh / 2.0);
            let n = g.hint_typed.len();
            if n == 0 {
                cv.text(text, &label, px, lx, ly, ink);
            } else {
                // the typed keys faint, the ones still to type solid
                let (done, rest) = label.split_at(n);
                cv.text(text, done, px, lx, ly, ink.alpha(110.0));
                cv.text(text, rest, px, lx + text.width(done, px), ly, ink);
            }
        });
    }
    if let Some((ax, ay)) = g.drag_from {
        let (ex, ey) = cursor;
        cv.dashed(line(ax as f32 - ox, ay as f32 - oy, ex as f32 - ox, ey as f32 - oy), t.drag, 2.5);
        cv.fill(PathBuilder::from_circle(ax as f32 - ox, ay as f32 - oy, 5.0), t.drag);
    }
}

/// The history key's past actions: a numbered disc where each lands (the browsed one
/// in the grid colour, on top) and a dashed line to a drag's drop point.
fn draw_marks(cv: &mut Canvas, g: &Grid, t: &Theme, px: f32) {
    let (ox, oy) = (g.screen.x as f32, g.screen.y as f32);
    let r = 14.0_f32.max(px * 1.05);
    let order = g.marks.iter().rev().filter(|m| !m.selected).chain(g.marks.iter().filter(|m| m.selected));
    for m in order {
        let (x, y) = (m.at.0 as f32 - ox, m.at.1 as f32 - oy);
        let color = if m.selected { t.accent } else { WHITE };
        if let Some((tx, ty)) = m.to {
            let (tx, ty) = (tx as f32 - ox, ty as f32 - oy);
            cv.dashed(line(x, y, tx, ty), t.drag.alpha(if m.selected { 255.0 } else { 150.0 }), 2.0);
            cv.fill(PathBuilder::from_circle(tx, ty, 4.0), t.drag);
        }
        cv.fill(PathBuilder::from_circle(x, y, r + 2.0), Rgba(0, 0, 0, 200));
        cv.fill(PathBuilder::from_circle(x, y, r), color);
        GRID_TEXT.with(|text| {
            let size = (r * 1.4).floor();
            let (lx, ly) = text.centred(&m.label, size, x, y);
            cv.text(text, &m.label, size, lx, ly, Rgba(0, 0, 0, 255));
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn two_tone(cv: &mut Canvas, px: f32, cx: f32, cy: f32, a: &str, b: &str, ink: Rgba, halo: Rgba, width: f32) {
    GRID_TEXT.with(|text| {
        let (x, y) = text.centred(&format!("{a}{b}"), px, cx, cy);
        cv.haloed_text(text, &format!("{a}{b}"), px, x, y, ink, halo, width);
    });
}

#[allow(clippy::too_many_arguments)]
/// A 3x3 digit, in the grid font. See-through so the page shows under the
/// panel; the picked one is drawn solid.
#[allow(clippy::too_many_arguments)]
fn digit(cv: &mut Canvas, label: &str, cx: f32, cy: f32, px: f32, outline: f32, fill: Rgba, picked: bool) {
    let px = px.max(6.0).floor();
    let (fill, halo) = if picked { (fill, Rgba(0, 0, 0, 200)) } else { (fill.alpha(170.0), Rgba(0, 0, 0, 110)) };
    GRID_TEXT.with(|text| {
        let (x, y) = text.centred(label, px, cx, cy);
        cv.haloed_text(text, label, px, x, y, fill, halo, outline);
    });
}

/// A finer 3x3 inside the picked box r: thin lines and a small digit on each
/// landing point (lines only once the boxes are too small for digits).
fn draw_zoom(cv: &mut Canvas, g: &Grid, r: FRect, chosen: Option<usize>, mark: Rgba) {
    let (x, y, w) = (r.x as f32, r.y as f32, r.w as f32);
    let step = w / 3.0;
    for k in [1.0, 2.0] {
        for (col, wd) in [(Rgba(0, 0, 0, 30), 2.0), (Rgba(255, 255, 255, 50), 1.0)] {
            cv.stroke(line(x + k * step, y, x + k * step, y + w), col, wd);
            cv.stroke(line(x, y + k * step, x + w, y + k * step), col, wd);
        }
    }
    if step < 8.0 {
        return; // too tight for digits; the lines show it
    }
    for i in 0..9 {
        let (bx, by) = Grid::sub_box(r, i).center();
        let picked = chosen == Some(i);
        let fill = if picked { mark } else { WHITE };
        digit(cv, &g.sub_keys[i], bx as f32, by as f32, step * 0.85, 1.6, fill, picked);
    }
}

// ---- pointer HUD ----------------------------------------------------------------------
pub const HUD_R: f32 = 15.0;
pub const HUD_PAD: f32 = 6.0;
pub const HUD_W: f32 = 200.0;
pub const HUD_H: f32 = 2.0 * (HUD_R + HUD_PAD) + 26.0;

/// Where the ring centre sits inside the HUD (units, before ui scale): the chip
/// goes left of / above the ring near screen edges.
pub fn hud_ring_center(flip: (bool, bool)) -> (f32, f32) {
    let off = HUD_R + HUD_PAD;
    (if flip.0 { HUD_W - off } else { off }, if flip.1 { HUD_H - off } else { off })
}

/// Which way the HUD flips for a pointer at `c` on `screen` (scale = ui scale).
pub fn hud_flip(c: Point, screen: Rect, scale: f32) -> (bool, bool) {
    let off = (HUD_R + HUD_PAD) * scale;
    (
        c.0 as f32 - off + HUD_W * scale > screen.right() as f32,
        c.1 as f32 - off + HUD_H * scale > screen.bottom() as f32,
    )
}

/// Free mode: a ring around the pointer and chips with mode, speed and held buttons.
pub fn draw_hud(h: &Hud, flip: (bool, bool), theme: &Theme, text: &Text, scale: f32, ratio: f32) -> Pixmap {
    let mut cv = Canvas::new(HUD_W * scale, HUD_H * scale, ratio);
    let s = scale;
    let color = theme.kind(h.kind);
    let (cx, cy) = hud_ring_center(flip);
    let (cx, cy, r) = (cx * s, cy * s, HUD_R * s);
    cv.fill(PathBuilder::from_circle(cx, cy, r), color.alpha(40.0));
    cv.stroke(PathBuilder::from_circle(cx, cy, r), Rgba(0, 0, 0, 120), 4.5 * s);
    cv.stroke(PathBuilder::from_circle(cx, cy, r), color, 2.5 * s);

    let px = 12.0 * s;
    let mut chips = vec![(h.label.clone(), color, Rgba(20, 20, 20, 255))];
    chips.extend(h.buttons.iter().map(|b| (b.clone(), theme.panel, theme.ink)));
    let total: f32 = chips.iter().map(|(t, _, _)| text.width(t, px) + 18.0 * s).sum::<f32>() - 4.0 * s;
    let mut x = if flip.0 { cx - r + 2.0 * s - total } else { cx + r - 2.0 * s };
    let y = if flip.1 { cy - r - 18.0 * s } else { cy + r - 2.0 * s };
    for (label, bg, fg) in chips {
        let wd = text.width(&label, px) + 14.0 * s;
        let box_ = rounded_rect(x, y, wd, 20.0 * s, 10.0 * s);
        cv.fill(box_.clone(), bg);
        if bg == theme.panel {
            cv.stroke(box_, color, 1.2 * s);
        }
        let (tx, ty) = text.centred(&label, px, x + wd / 2.0, y + 10.0 * s);
        cv.text(text, &label, px, tx, ty, fg);
        x += wd + 4.0 * s;
    }
    cv.pm
}

// ---- ripples --------------------------------------------------------------------------
pub const RIPPLE_SIZE: f32 = 70.0;
pub const RIPPLE_MS: u64 = 380;

/// A ring that grows and fades where a click landed; `t` runs 0..1.
pub fn draw_ripple(color: Rgba, t: f32, scale: f32, ratio: f32) -> Pixmap {
    let size = RIPPLE_SIZE * scale;
    let mut cv = Canvas::new(size, size, ratio);
    let e = 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3); // ease out
    let r = (5.0 + (RIPPLE_SIZE / 2.0 - 7.0) * e) * scale;
    cv.stroke(PathBuilder::from_circle(size / 2.0, size / 2.0, r), color.alpha(230.0 * (1.0 - e) as f64), 3.0 * scale);
    cv.pm
}

// ---- toasts ---------------------------------------------------------------------------
/// A rounded banner: a coloured dot, then the text. Returns the image and its size in units.
pub fn draw_toast(msg: &str, kind: Kind, theme: &Theme, text: &Text, scale: f32, ratio: f32) -> (Pixmap, (f32, f32)) {
    let s = scale;
    let px = 14.0 * s;
    let dot_w = 10.0 * s + 12.0 * s;
    let (pad_x, pad_y) = (16.0 * s, 8.0 * s);
    let line_h = text.ascent(px) + text.descent(px);
    let w = pad_x * 2.0 + dot_w + text.width(msg, px);
    let h = pad_y * 2.0 + line_h;
    let mut cv = Canvas::new(w, h, ratio);
    let color = theme.kind(kind);
    cv.fill(rounded_rect(1.0, 1.0, w - 2.0, h - 2.0, 15.0 * s), theme.panel);
    cv.stroke(rounded_rect(1.0, 1.0, w - 2.0, h - 2.0, 15.0 * s), color.alpha(200.0), 2.0 * s);
    cv.fill(PathBuilder::from_circle(pad_x + 5.0 * s, h / 2.0, 5.0 * s), color);
    let base = h / 2.0 + (text.ascent(px) - text.descent(px)) / 2.0;
    cv.text(text, msg, px, pad_x + dot_w, base, theme.ink);
    (cv.pm, (w, h))
}

// ---- help sheet -----------------------------------------------------------------------
pub struct Section {
    pub title: String,
    pub kind: Kind,
    pub rows: Vec<(String, String)>,
}

/// The ? help sheet, built from the config so remapped keys show up.
pub fn help_sections(cfg: &Config) -> (Vec<Section>, String) {
    let (g, f, hk) = (&cfg.grid, &cfg.free, &cfg.hotkeys);
    let up = |k: &str| pretty(&norm(k));
    let mut grid = vec![
        ("two letters".to_string(), "pick a cell: row, then column".to_string()),
        (
            format!("{} ...", g.subgrid_keys.chars().take(3).map(String::from).collect::<Vec<_>>().join(" ")),
            "refine inside the cell (3x3); more digits zoom in".into(),
        ),
        (up(&g.click), "left click  (again quickly: double / triple)".into()),
        (format!("{}+{}", up(&g.right_click_modifier), up(&g.click)), "right click".into()),
        (
            format!("{}+{}", up(&g.drag_modifier), up(&g.click)),
            format!("start a drag; pick the drop point; {} drops", up(&g.click)),
        ),
        (format!("tap {} mid-drag", up(&hk.free)), "carry the drag into free mode (scroll, fine-tune)".into()),
        (up(&g.undo), "undo the last key".into()),
        (
            format!("{}  /  3 {}", up(&g.repeat), up(&g.repeat)),
            "repeat the last action  /  3 times".into(),
        ),
        (
            format!("{}  /  {} {}", up(&g.history), up(&g.history), up(&g.history)),
            format!("the action before the last  /  all {}, numbered: digit runs one", g.history_size),
        ),
        (format!("tap {}", up(&g.move_only)), "keep the pointer here, close".into()),
        (format!("tap {}", up(&g.next_monitor)), "next monitor".into()),
    ];
    if !g.hints.trim().is_empty() {
        let row = (up(&g.hints), "hints: label the window's buttons; type one to go there (Linux)".to_string());
        grid.push(row);
    }
    if !hk.grid_toggle.trim().is_empty() {
        grid.push((format!("tap {}", up(&hk.grid_toggle)), "close the grid, keep the pointer here".into()));
    }
    grid.push((up(&g.cancel), "close, pointer back where it was".into()));
    let join = |ks: &[&String], sep: &str| ks.iter().map(|k| up(k)).collect::<Vec<_>>().join(sep);
    let free = vec![
        (format!("{}  or arrows", join(&[&f.left, &f.down, &f.up, &f.right], " ")), "move (hold)".to_string()),
        (
            format!("digits, then {} / arrows", join(&[&f.left, &f.down, &f.up, &f.right], " ")),
            format!("jump that many {} px steps (speed keys scale it)", f.count_step),
        ),
        (
            format!("{}  /  {}", f.boost.iter().map(|k| up(k)).collect::<Vec<_>>().join(" "), up(&f.slow)),
            "faster (stack) / slower".into(),
        ),
        (format!("{} + {}", up(&f.slow), up(&f.slower)), "slower still".into()),
        (
            join(&[&f.click_left, &f.click_right, &f.click_middle], " / "),
            "left / right / middle button (hold to drag)".into(),
        ),
        (
            join(&[&f.scroll_up, &f.scroll_down, &f.scroll_left, &f.scroll_right], " "),
            "scroll up, down, left, right".into(),
        ),
        (format!("{} or tap {}", up(&f.exit), up(&hk.free)), "back to normal typing".into()),
    ];
    (
        vec![
            Section { title: format!("GRID  (tap left {})", up(&hk.grid)), kind: Kind::Grid, rows: grid },
            Section { title: format!("FREE  (tap left {})", up(&hk.free)), kind: Kind::Free, rows: free },
        ],
        format!("{} or Esc closes this sheet", hk.help),
    )
}

/// The key help sheet, its size, and where its close button is (sheet coordinates).
/// `close`: draw the button (only where the platform can make it clickable).
pub fn draw_help(cfg: &Config, theme: &Theme, text: &Text, scale: f32, ratio: f32, close: bool) -> (Pixmap, (f32, f32), Option<Rect>) {
    let s = scale;
    let (sections, foot) = help_sections(cfg);
    let (px, title_px) = (14.0 * s, 15.0 * s);
    let row_h = 22.0 * s;
    let (pad_x, pad_y) = (26.0 * s, 18.0 * s);
    let gap = 14.0 * s;
    let key_w = sections
        .iter()
        .flat_map(|sec| sec.rows.iter())
        .map(|(k, _)| text.width(k, px))
        .fold(0.0, f32::max);
    let desc_w = sections
        .iter()
        .flat_map(|sec| sec.rows.iter())
        .map(|(_, d)| text.width(d, px))
        .chain(sections.iter().map(|sec| text.width(&sec.title, title_px) - key_w - gap))
        .fold(0.0, f32::max);
    let rows: usize = sections.iter().map(|sec| sec.rows.len()).sum();
    let w = pad_x * 2.0 + key_w + gap + desc_w;
    let h = pad_y * 2.0 + sections.len() as f32 * (row_h + 12.0 * s) + rows as f32 * row_h + row_h + 8.0 * s;
    let mut cv = Canvas::new(w, h, ratio);
    cv.fill(rounded_rect(1.0, 1.0, w - 2.0, h - 2.0, 16.0 * s), theme.panel.alpha(245.0));
    cv.stroke(rounded_rect(1.0, 1.0, w - 2.0, h - 2.0, 16.0 * s), theme.accent.alpha(180.0), 2.0 * s);
    let mut y = pad_y;
    let baseline = |top: f32, size: f32| top + row_h / 2.0 + (text.ascent(size) - text.descent(size)) / 2.0;
    for (n, sec) in sections.iter().enumerate() {
        if n > 0 {
            y += 12.0 * s;
        }
        cv.text(text, &sec.title, title_px, pad_x, baseline(y, title_px), theme.kind(sec.kind));
        y += row_h;
        for (k, d) in &sec.rows {
            cv.text(text, k, px, pad_x, baseline(y, px), theme.ink);
            cv.text(text, d, px, pad_x + key_w + gap, baseline(y, px), theme.ink.alpha(215.0));
            y += row_h;
        }
    }
    y += 8.0 * s;
    cv.text(text, &foot, px, pad_x, baseline(y, px), theme.ink.alpha(150.0));
    let button = close.then(|| {
        // a round ✕ in the top right corner, drawn as two strokes (fonts may lack the sign)
        let d = 28.0 * s;
        let (bx, by) = (w - d - 10.0 * s, 10.0 * s);
        let (cx, cy, r) = (bx + d / 2.0, by + d / 2.0, d / 2.0);
        cv.fill(PathBuilder::from_circle(cx, cy, r), theme.ink.alpha(30.0));
        cv.stroke(PathBuilder::from_circle(cx, cy, r - 0.5 * s), theme.ink.alpha(90.0), 1.0 * s);
        let k = r * 0.38;
        cv.stroke(line(cx - k, cy - k, cx + k, cy + k), theme.ink, 2.0 * s);
        cv.stroke(line(cx + k, cy - k, cx - k, cy + k), theme.ink, 2.0 * s);
        // whole pixels covering the circle, antialiased edge included
        let (x0, y0) = (bx.floor() as i32 - 1, by.floor() as i32 - 1);
        Rect::new(x0, y0, (bx + d).ceil() as i32 + 1 - x0, (by + d).ceil() as i32 + 1 - y0)
    });
    (cv.pm, (w, h), button)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::Hud;

    fn grid(cfg: &Config) -> Grid {
        let mut g = Grid::new(cfg);
        g.show_on(Rect::new(0, 0, 1280, 720));
        g
    }

    fn painted(pm: &Pixmap) -> usize {
        pm.pixels().iter().filter(|p| p.alpha() > 0).count()
    }

    #[test]
    fn colours_parse() {
        assert_eq!(parse_color("#ffd400"), Some(Rgba(255, 212, 0, 255)));
        assert_eq!(parse_color("#80ff0000"), Some(Rgba(255, 0, 0, 128)));
        assert_eq!(parse_color("#fff"), Some(WHITE));
        assert_eq!(parse_color("nope"), None);
    }

    #[test]
    fn theme_falls_back_on_bad_values() {
        let mut cfg = Config::default();
        cfg.theme.accent = "not a colour".into();
        cfg.theme.dim = f64::NAN;
        cfg.theme.label_size = 9.0;
        let t = Theme::new(&cfg);
        assert_eq!(t.accent, Rgba(255, 212, 0, 255));
        assert_eq!(t.tint.3, (255.0 * 0.3) as u8);
        assert_eq!(t.label_scale, 2.0);
    }

    #[test]
    fn history_marks_draw_a_numbered_disc_in_the_grid_colour_when_picked() {
        let (cfg, text) = (Config::default(), Text::new());
        let theme = Theme::new(&cfg);
        let mut g = grid(&cfg);
        let accent = |pm: &Pixmap, x: u32, y: u32| {
            let c = pm.pixel(x, y).unwrap().demultiply();
            (c.red(), c.green(), c.blue()) == (theme.accent.0, theme.accent.1, theme.accent.2)
        };
        let plain = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        let mark = |sel| crate::grid::Mark { label: "2".into(), at: (400, 300), to: Some((700, 500)), selected: sel };
        g.set_marks(vec![mark(true)]);
        let marked = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        assert!(accent(&marked, 400 + 9, 300) && !accent(&plain, 409, 300));
        g.set_marks(vec![mark(false)]);
        assert!(!accent(&draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0), 409, 300));
    }

    #[test]
    fn usual_targets_are_ringed_until_a_cell_is_picked() {
        let (cfg, text) = (Config::default(), Text::new());
        let theme = Theme::new(&cfg);
        let mut g = grid(&cfg);
        let accent = |pm: &Pixmap, x: u32, y: u32| {
            let c = pm.pixel(x, y).unwrap().demultiply();
            (c.red(), c.green(), c.blue()) == (theme.accent.0, theme.accent.1, theme.accent.2)
        };
        // cell (3, 5): its ring's left side runs down x = 247
        let edge = |g: &Grid| accent(&draw_grid(g, &theme, &text, 1.0, (0, 0), 0.0), 247, 97);
        assert!(!edge(&g));
        g.set_hot(vec![((3, 5), (260, 100))]);
        assert!(edge(&g));
        // the letters stay on top: a button outline and dot through the middle of the
        // cell leave every pixel of the label as it was
        let bare = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        let (cx, cy) = g.cell_center(3, 5);
        g.set_hot_els(vec![((3, 5), (cx, cy), Some(Rect::new(cx - 12, cy - 3, 24, 6)))]);
        let over = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        let yellow = |pm: &Pixmap, x: i32, y: i32| {
            let c = pm.pixel(x as u32, y as u32).unwrap().demultiply();
            c.red() > 200 && c.green() > 160 && c.blue() < 90
        };
        let mut label_px = 0;
        // inside the ring (its own edge is yellow either way)
        for y in (cy - 9)..(cy + 9) {
            for x in (cx - 20)..(cx + 20) {
                if yellow(&bare, x, y) {
                    label_px += 1;
                    assert!(yellow(&over, x, y), "label hidden at {x},{y}");
                }
            }
        }
        assert!(label_px > 5, "found the yellow letters: {label_px}");
        // no rank badge in its top right corner (it was there up to v1.3.0)
        assert!(!accent(&draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0), 287, 92));
        g.type_key('d'); // its row
        assert!(edge(&g));
        g.reset();
        g.type_key('a'); // another row
        assert!(!edge(&g));
        g.type_key('b'); // a cell picked: the 3x3 takes over
        assert!(!edge(&g));
        // a snapped ring outlines its element too
        g.show_on(g.screen);
        g.set_hot_els(vec![((3, 5), (300, 100), Some(Rect::new(280, 90, 40, 20)))]);
        assert!(accent(&draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0), 280, 100));
    }

    #[test]
    fn hint_mode_draws_labels_instead_of_cells() {
        let (cfg, text) = (Config::default(), Text::new());
        let theme = Theme::new(&cfg);
        let mut g = grid(&cfg);
        let px = |pm: &Pixmap, x: u32, y: u32| {
            let c = pm.pixel(x, y).unwrap().demultiply();
            (c.red(), c.green(), c.blue())
        };
        let hint = |x, label: &str, usual| crate::hints::Hint {
            rect: Rect::new(x, 300, 40, 20),
            elem: None,
            label: label.into(),
            usual,
        };
        g.set_hint_mode(true);
        let empty = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        g.set_hints(vec![hint(400, "a", true), hint(700, "bc", false)]);
        let drawn = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        let accent = (theme.accent.0, theme.accent.1, theme.accent.2);
        let dark = |(r, g, b): (u8, u8, u8)| r < 30 && g < 30 && b < 30;
        // a usual target's label is in the grid colour, the others dark; no cell letters
        assert_eq!(px(&drawn, 400, 301), accent);
        assert!(dark(px(&drawn, 700, 301)));
        // no cell letters: an empty hint screen is just the dim
        let mut plain = grid(&cfg);
        plain.set_hint_mode(false);
        assert_ne!(empty.data(), draw_grid(&plain, &theme, &text, 1.0, (0, 0), 0.0).data());
        assert!(empty.pixels().iter().all(|p| *p == empty.pixels()[0]));
        // typed "b": only labels going on with it stay
        g.type_hint('b');
        let typed = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        assert_ne!(px(&typed, 400, 301), accent);
        assert!(dark(px(&typed, 700, 301)));
        // picked: outlined in the grid colour
        g.type_hint('c');
        let picked = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        assert_eq!(px(&picked, 735, 299), accent);
    }

    #[test]
    fn grid_states_render_dark_and_light() {
        let text = Text::new();
        for style in ["dark", "light"] {
            let mut cfg = Config::default();
            cfg.theme.style = style.into();
            let theme = Theme::new(&cfg);
            let mut g = grid(&cfg);
            let all = draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0);
            assert_eq!((all.width(), all.height()), (1280, 720));
            g.type_key('b');
            draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0);
            g.type_key('c');
            draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0);
            for i in [4, 5, 0, 8] {
                g.select_sub(i);
                draw_grid(&g, &theme, &text, 2.0, (0, 0), 1.0); // zoomed, Retina-sized
            }
            g.drag_from = Some((5, 5));
            draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0);
            g.reset();
            draw_grid(&g, &theme, &text, 1.0, (300, 300), 1.0); // drag line to the pointer
        }
    }

    #[test]
    fn letter_outline_draws_a_dark_edge_and_0_turns_it_off() {
        let text = Text::new();
        let dark_px = |outline: f64| {
            let cfg = Config { theme: crate::config::Theme { dim: 0.0, label_outline: outline, ..Default::default() }, ..Default::default() };
            let pm = draw_grid(&grid(&cfg), &Theme::new(&cfg), &text, 1.0, (0, 0), 1.0);
            pm.pixels().iter().filter(|p| p.alpha() > 120 && p.demultiply().red() < 60).count()
        };
        assert_eq!(dark_px(0.0), 0, "no edge when off");
        let (thin, thick) = (dark_px(2.0), dark_px(5.0));
        assert!(thin > 5_000 && thick > thin, "{thin} {thick}");
        // out-of-range values are clamped
        let mut cfg = Config::default();
        cfg.theme.label_outline = 99.0;
        assert_eq!(Theme::new(&cfg).outline, 8.0);
        cfg.theme.label_outline = -1.0;
        assert_eq!(Theme::new(&cfg).outline, 0.0);
    }

    #[test]
    fn ring_around_the_3x3_breathes_from_white_to_green() {
        assert_eq!(mix(WHITE, AROUND, 0.0), WHITE);
        assert_eq!(mix(WHITE, AROUND, 1.0), AROUND);
        assert_eq!(mix(Rgba(0, 0, 0, 0), Rgba(200, 100, 50, 255), 0.5), Rgba(100, 50, 25, 128));
        let cfg = Config { theme: crate::config::Theme { dim: 0.0, label_outline: 0.0, ..Default::default() }, ..Default::default() };
        let text = Text::new();
        let mut g = grid(&cfg);
        g.type_key('m');
        g.type_key('m'); // the number grid is up, in the middle of the screen
        let green = |pm: &Pixmap| pm.pixels().iter().filter(|p| { let c = p.demultiply(); c.alpha() > 200 && c.green() > 200 && c.red() < 120 }).count();
        let theme = Theme::new(&cfg);
        let white = draw_grid(&g, &theme, &text, 1.0, (0, 0), 0.0);
        let lit = draw_grid(&g, &theme, &text, 1.0, (0, 0), 1.0);
        assert_eq!(green(&white), 0, "at rest the ring is white");
        assert!(green(&lit) > 200, "{}", green(&lit));
        // the space between the ring and the panel is fully transparent (no dim)...
        let dimmed = Config { theme: crate::config::Theme { dim: 0.5, ..Default::default() }, ..Default::default() };
        let pm = draw_grid(&g, &Theme::new(&dimmed), &text, 1.0, (0, 0), 0.0);
        let s = g.sub_rect();
        let (ox, oy) = (g.screen.x, g.screen.y);
        let gap = pm.pixel((s.x - ox - 6) as u32, (s.y - oy + s.h / 2) as u32).unwrap();
        assert_eq!(gap.alpha(), 0, "gap left of the panel");
        // ...while the rest of the screen keeps its dim, and the panel its lines
        assert!(pm.pixel(5, 5).unwrap().alpha() > 100);
        assert!(painted(&pm) > 20_000);
    }

    #[test]
    fn grid_labels_are_drawn() {
        let cfg = Config { theme: crate::config::Theme { dim: 0.0, ..Default::default() }, ..Default::default() };
        let text = Text::new();
        let g = grid(&cfg);
        let pm = draw_grid(&g, &Theme::new(&cfg), &text, 1.0, (0, 0), 1.0);
        // grid lines plus 676 two-letter labels: a good share of pixels has ink
        assert!(painted(&pm) > 20_000, "{}", painted(&pm));
    }

    #[test]
    fn hud_help_ripple_and_toasts_render() {
        let cfg = Config::default();
        let theme = Theme::new(&cfg);
        let text = Text::new();
        let hud = Hud { label: "DRAG · fast".into(), kind: Kind::Drag, buttons: vec!["L".into(), "R".into()] };
        for flip in [(false, false), (true, true)] {
            assert!(painted(&draw_hud(&hud, flip, &theme, &text, 1.0, 1.0)) > 500);
        }
        assert!(painted(&draw_ripple(theme.accent, 0.3, 1.0, 1.0)) > 50);
        let (pm, (w, h)) = draw_toast("vim_mouse ready", Kind::Info, &theme, &text, 1.0, 1.0);
        assert!(w > 100.0 && h > 20.0 && painted(&pm) > 1000);
        let (pm, (w, h), none) = draw_help(&cfg, &theme, &text, 1.0, 1.0, false);
        assert!(w > 300.0 && h > 300.0 && painted(&pm) > 10_000);
        assert_eq!(none, None);
    }

    #[test]
    fn help_sheet_has_a_close_button_in_its_top_right_corner_where_clicks_work() {
        let (cfg, text) = (Config::default(), Text::new());
        let theme = Theme::new(&cfg);
        let (plain, ..) = draw_help(&cfg, &theme, &text, 1.0, 1.0, false);
        let (with, (w, _), button) = draw_help(&cfg, &theme, &text, 1.0, 1.0, true);
        let b = button.expect("a close button");
        assert!(b.right() as f32 <= w && b.x as f32 > w - 60.0 && b.y < 20 && b.w >= 24 && b.h >= 24);
        // the cross runs through its centre
        let (cx, cy) = ((b.x + b.w / 2) as u32, (b.y + b.h / 2) as u32);
        assert_ne!(with.pixel(cx, cy), plain.pixel(cx, cy));
        // and nothing else of the sheet changed
        let outside: Vec<(u32, u32)> = (0..with.height())
            .flat_map(|y| (0..with.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| with.pixel(x, y) != plain.pixel(x, y) && !b.contains((x as i32, y as i32)))
            .take(5)
            .collect();
        assert!(outside.is_empty(), "the button stays inside its square {b:?}: {outside:?}");
    }

    #[test]
    fn hud_flips_near_screen_edges() {
        let screen = Rect::new(0, 0, 1280, 720);
        assert_eq!(hud_flip((100, 100), screen, 1.0), (false, false));
        assert_eq!(hud_flip((1270, 710), screen, 1.0), (true, true));
    }

    #[test]
    fn help_sheet_lists_remapped_keys() {
        let mut cfg = Config::default();
        cfg.free.left = "y".into();
        cfg.grid.click = "enter".into();
        let (sections, _) = help_sections(&cfg);
        let all: Vec<String> = sections.iter().flat_map(|s| s.rows.iter().map(|r| r.0.clone())).collect();
        assert!(all.iter().any(|k| k.starts_with("y j k l")));
        assert!(all.iter().any(|k| k == "Enter"));
    }

    #[test]
    fn text_measures_and_centres() {
        let t = Text::new();
        assert!(t.width("MM", 20.0) > t.width("M", 20.0));
        let (x, _) = t.centred("A", 20.0, 100.0, 100.0);
        assert!((x + t.width("A", 20.0) / 2.0 - 100.0).abs() < 0.01);
    }
}
