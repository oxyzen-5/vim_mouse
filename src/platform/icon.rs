//! The tray icon: a yellow rounded square, edge to edge, with a 3x3 grid. At start-up a pointer
//! arrow glides in from the bottom-right corner and comes to rest on the centre
//! cell (`tray_frame`, driven by the main loop).

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// How long the arrow takes to glide in, and the time between frames.
pub const ANIM_MS: u64 = 1200;
pub const FRAME_MS: u64 = 40;

/// The arrow's outline with its tip at (0, 0), in icon units (the icon is 64 across).
const ARROW: [(f32, f32); 7] = [(0.0, 0.0), (0.0, 27.0), (7.0, 20.5), (11.5, 31.0), (16.5, 29.0), (12.0, 19.0), (20.5, 19.0)];
/// Where the tip starts (off the icon: the whole arrow is hidden) and rests.
const TIP_FROM: (f32, f32) = (66.0, 66.0);
const TIP_TO: (f32, f32) = (30.0, 30.0);

/// The finished icon, arrow at rest. Straight (not premultiplied) RGBA, `size` x `size`.
#[allow(dead_code)]
pub fn tray_rgba(size: u32) -> Vec<u8> {
    tray_frame(size, 1.0)
}

/// One frame of the start-up animation: `t` runs from 0 (no arrow yet) to 1 (at rest).
pub fn tray_frame(size: u32, t: f32) -> Vec<u8> {
    let mut pm = Pixmap::new(size, size).expect("icon size");
    let k = size as f32 / 64.0;
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::from_rgba8(255, 220, 0, 255));
    if let Some(path) = rounded(0.0, 0.0, 64.0 * k, 64.0 * k, 12.0 * k) {
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    paint.set_color(Color::from_rgba8(40, 40, 40, 255));
    let stroke = Stroke { width: 4.0 * k, ..Stroke::default() };
    let mut pb = PathBuilder::new();
    // the square fills the whole icon: trays draw icons small (16 px on GNOME),
    // so a margin would only make it look smaller than its neighbours
    for v in [22.0, 42.0] {
        pb.move_to(v * k, 7.0 * k);
        pb.line_to(v * k, 57.0 * k);
        pb.move_to(7.0 * k, v * k);
        pb.line_to(57.0 * k, v * k);
    }
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    draw_arrow(&mut pm, k, t);
    pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect()
}

fn draw_arrow(pm: &mut Pixmap, k: f32, t: f32) {
    let t = t.clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t).powi(3); // ease out: fast in, gentle stop
    let tx = TIP_FROM.0 + (TIP_TO.0 - TIP_FROM.0) * e;
    let ty = TIP_FROM.1 + (TIP_TO.1 - TIP_FROM.1) * e;
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in ARROW.iter().enumerate() {
        let (px, py) = ((tx + x) * k, (ty + y) * k);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::from_rgba8(255, 255, 255, 255));
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    paint.set_color(Color::from_rgba8(20, 20, 20, 255));
    let stroke = Stroke { width: (3.0 * k).max(1.0), line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let _ = Rect::from_xywh(x, y, w, h)?;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn white_pixels(rgba: &[u8]) -> usize {
        rgba.chunks_exact(4).filter(|p| p[0] > 240 && p[1] > 240 && p[2] > 240 && p[3] > 240).count()
    }

    #[test]
    fn arrow_glides_in_and_rests() {
        let size = 32;
        let first = tray_frame(size, 0.0);
        assert_eq!(first.len(), (size * size * 4) as usize);
        assert_eq!(white_pixels(&first), 0, "no arrow before the animation");
        assert!(white_pixels(&tray_frame(size, 0.3)) > 0, "arrow on its way in");
        let rest = tray_frame(size, 1.0);
        assert!(white_pixels(&rest) > 10);
        assert_eq!(rest, tray_frame(size, 7.0), "past the end it stays at rest");
        assert_eq!(rest, tray_rgba(size));
    }
}
