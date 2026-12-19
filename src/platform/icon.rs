//! The tray icon: a yellow rounded square with a 3x3 grid, drawn at start-up.

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

/// Straight (not premultiplied) RGBA, `size` x `size`.
pub fn tray_rgba(size: u32) -> Vec<u8> {
    let mut pm = Pixmap::new(size, size).expect("icon size");
    let k = size as f32 / 64.0;
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(Color::from_rgba8(255, 220, 0, 255));
    if let Some(path) = rounded(4.0 * k, 4.0 * k, 56.0 * k, 56.0 * k, 10.0 * k) {
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    paint.set_color(Color::from_rgba8(40, 40, 40, 255));
    let stroke = Stroke { width: 4.0 * k, ..Stroke::default() };
    let mut pb = PathBuilder::new();
    for v in [23.0, 41.0] {
        pb.move_to(v * k, 10.0 * k);
        pb.line_to(v * k, 54.0 * k);
        pb.move_to(10.0 * k, v * k);
        pb.line_to(54.0 * k, v * k);
    }
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect()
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
