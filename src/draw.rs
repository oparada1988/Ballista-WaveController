use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};

static BOLD_FONT_BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
static REG_FONT_BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();

fn load_font(bold: bool) -> Option<FontRef<'static>> {
    let lock = if bold { &BOLD_FONT_BYTES } else { &REG_FONT_BYTES };
    let bytes = lock.get_or_init(|| {
        let candidates: &[&str] = if bold {
            &[
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
                "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
                "/usr/share/fonts/noto/NotoSans-Bold.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
                "/usr/share/fonts/truetype/adwaita/AdwaitaSans-Regular.ttf",
            ]
        } else {
            &[
                "/usr/share/fonts/truetype/adwaita/AdwaitaSans-Regular.ttf",
                "/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            ]
        };
        for c in candidates {
            if let Ok(data) = fs::read(c) {
                if FontRef::try_from_slice(&data).is_ok() {
                    return Some(data);
                }
            }
        }
        None
    });
    bytes.as_deref().and_then(|b| FontRef::try_from_slice(b).ok())
}

#[derive(Clone, Copy)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

pub fn rgba_color(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

pub fn parse_hex_rgba(hex: &str) -> Option<[u8; 4]> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).ok()?;
        let g = u8::from_str_radix(&clean[2..4], 16).ok()?;
        let b = u8::from_str_radix(&clean[4..6], 16).ok()?;
        Some([r, g, b, 255])
    } else {
        None
    }
}

pub fn lerp_rgba(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
        (a[3] as f32 + (b[3] as f32 - a[3] as f32) * t).round() as u8,
    ]
}

pub fn blend_rgb(fg: [u8; 4], bg: [u8; 4], alpha: f32) -> [u8; 4] {
    let a = alpha.clamp(0.0, 1.0);
    [
        (fg[0] as f32 * a + bg[0] as f32 * (1.0 - a)).round() as u8,
        (fg[1] as f32 * a + bg[1] as f32 * (1.0 - a)).round() as u8,
        (fg[2] as f32 * a + bg[2] as f32 * (1.0 - a)).round() as u8,
        255,
    ]
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    if w <= 0.1 || h <= 0.1 {
        return None;
    }
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    if r > 0.0 {
        pb.quad_to(x + w, y, x + w, y + r);
    }
    pb.line_to(x + w, y + h - r);
    if r > 0.0 {
        pb.quad_to(x + w, y + h, x + w - r, y + h);
    }
    pb.line_to(x + r, y + h);
    if r > 0.0 {
        pb.quad_to(x, y + h, x, y + h - r);
    }
    pb.line_to(x, y + r);
    if r > 0.0 {
        pb.quad_to(x, y, x + r, y);
    }
    pb.close();
    pb.finish()
}

pub fn fill_rect_masked(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    col: [u8; 4],
    mask: Option<&tiny_skia::Mask>,
) {
    let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    pm.fill_rect(rect, &paint, Transform::identity(), mask);
}

pub fn fill_rounded_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, col: [u8; 4]) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_rounded_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    col: [u8; 4],
    stroke_w: f32,
) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

#[allow(clippy::too_many_arguments)]
pub fn fill_linear_gradient(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    p0: (f32, f32),
    p1: (f32, f32),
    stops: &[(f32, [u8; 4])],
) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let gstops: Vec<GradientStop> = stops
        .iter()
        .map(|(pos, col)| GradientStop::new(*pos, rgba_color(*col)))
        .collect();
    let Some(shader) = LinearGradient::new(
        Point::from_xy(p0.0, p0.1),
        Point::from_xy(p1.0, p1.1),
        gstops,
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    let paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: [u8; 4]) {
    if r <= 0.1 {
        return;
    }
    let Some(path) = PathBuilder::from_circle(cx, cy, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Punches a pure transparent (`alpha == 0`) anti-aliased circle using `BlendMode::Clear`.
pub fn clear_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32) {
    if r <= 0.1 {
        return;
    }
    let Some(path) = PathBuilder::from_circle(cx, cy, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(Color::TRANSPARENT);
    paint.blend_mode = tiny_skia::BlendMode::Clear;
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: [u8; 4], stroke_w: f32) {
    if r <= 0.1 {
        return;
    }
    let Some(path) = PathBuilder::from_circle(cx, cy, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

pub fn fill_polygon(pm: &mut Pixmap, pts: &[(f32, f32)], col: [u8; 4]) {
    if pts.len() < 3 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

pub fn stroke_line(
    pm: &mut Pixmap,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    col: [u8; 4],
    width: f32,
) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y1);
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

pub fn stroke_polyline(pm: &mut Pixmap, pts: &[(f32, f32)], col: [u8; 4], width: f32) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_arc(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    start_deg: f32,
    sweep_deg: f32,
    col: [u8; 4],
    stroke_w: f32,
) {
    if sweep_deg.abs() < 0.4 || r <= 0.5 {
        return;
    }
    let steps = ((sweep_deg.abs() / 4.0).ceil() as usize).clamp(4, 96);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let rad = (start_deg + sweep_deg * t).to_radians();
        let x = cx + r * rad.cos();
        let y = cy + r * rad.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

pub fn fill_semicircle_top(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, col: [u8; 4]) {
    if r <= 0.5 {
        return;
    }
    let steps = 48usize;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let deg = 180.0 + 180.0 * (i as f32 / steps as f32);
        let rad = deg.to_radians();
        let x = cx + r * rad.cos();
        let y = cy + r * rad.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(rgba_color(col));
    paint.anti_alias = true;
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn measure_text(font: &FontRef<'_>, text: &str, px_size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let mut w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, gid);
        }
        w += scaled.h_advance(gid);
        prev = Some(gid);
    }
    w
}

pub fn measure_text_px(text: &str, px_size: f32, bold: bool) -> f32 {
    load_font(bold)
        .or_else(|| load_font(!bold))
        .map(|f| measure_text(&f, text, px_size))
        .unwrap_or_else(|| text.len() as f32 * px_size * 0.56)
}

pub fn fit_font_size(text: &str, max_px: f32, min_px: f32, max_w: f32, bold: bool) -> f32 {
    let mut sz = max_px;
    while sz > min_px && measure_text_px(text, sz, bold) > max_w {
        sz -= 1.0;
    }
    sz.max(min_px)
}

fn clip_text(font: &FontRef<'_>, text: &str, px_size: f32, max_w: f32) -> String {
    if measure_text(font, text, px_size) <= max_w {
        return text.to_string();
    }
    let scaled = font.as_scaled(PxScale::from(px_size));
    let ell = "…";
    let ell_w = measure_text(font, ell, px_size);
    let mut out = String::new();
    let mut w = 0.0f32;
    for ch in text.chars() {
        let adv = scaled.h_advance(font.glyph_id(ch));
        if w + adv + ell_w > max_w {
            break;
        }
        out.push(ch);
        w += adv;
    }
    if out.is_empty() {
        text.chars().take(1).collect()
    } else {
        out.push_str(ell);
        out
    }
}

fn blend_rgba8(pm: &mut Pixmap, x: i32, y: i32, r: u8, g: u8, b: u8, alpha: f32) {
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    if x < 0 || y < 0 || x >= pw || y >= ph || alpha <= 0.004 {
        return;
    }
    let idx = (y as usize * pm.width() as usize + x as usize) * 4;
    let data = pm.data_mut();
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    let new_a = (255.0 * a + data[idx + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    data[idx] = (r as f32 * a + data[idx] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
    data[idx + 1] =
        (g as f32 * a + data[idx + 1] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
    data[idx + 2] =
        (b as f32 * a + data[idx + 2] as f32 * inv).round().clamp(0.0, new_a as f32) as u8;
    data[idx + 3] = new_a;
}

#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    pm: &mut Pixmap,
    text: &str,
    x: f32,
    y_baseline: f32,
    px_size: f32,
    max_w: f32,
    bold: bool,
    align: TextAlign,
    rgba: [u8; 4],
    shadow: bool,
) {
    let Some(font) = load_font(bold).or_else(|| load_font(!bold)) else {
        return;
    };
    let clipped = clip_text(&font, text, px_size, max_w);
    let total_w = measure_text(&font, &clipped, px_size);
    let start_x = match align {
        TextAlign::Left => x,
        TextAlign::Center => x - total_w * 0.5,
        TextAlign::Right => x - total_w,
    };

    let scaled = font.as_scaled(PxScale::from(px_size));

    let render_pass = |pm: &mut Pixmap, ox: f32, oy: f32, col: [u8; 4]| {
        let mut cursor_x = start_x + ox;
        let mut prev = None;
        let base_alpha = col[3] as f32 / 255.0;
        for ch in clipped.chars() {
            let gid = font.glyph_id(ch);
            if let Some(p) = prev {
                cursor_x += scaled.kern(p, gid);
            }
            let glyph = gid.with_scale_and_position(
                PxScale::from(px_size),
                ab_glyph::point(cursor_x, y_baseline + oy),
            );
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let px = bounds.min.x.floor() as i32 + gx as i32;
                    let py = bounds.min.y.floor() as i32 + gy as i32;
                    blend_rgba8(pm, px, py, col[0], col[1], col[2], cov * base_alpha);
                });
            }
            cursor_x += scaled.h_advance(gid);
            prev = Some(gid);
        }
    };

    if shadow {
        render_pass(pm, 0.8, 1.3, [0, 0, 0, ((rgba[3] as f32) * 0.78) as u8]);
    }
    render_pass(pm, 0.0, 0.0, rgba);
}

/// Composites a straight-alpha RGBA buffer `(src_w x src_h)` centered at `(cx, cy)` onto `pm`.
pub fn blit_rgba_centered(pm: &mut Pixmap, src: &[u8], src_w: u32, src_h: u32, cx: f32, cy: f32) {
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let x0 = (cx - src_w as f32 * 0.5).round() as i32;
    let y0 = (cy - src_h as f32 * 0.5).round() as i32;
    let dst = pm.data_mut();
    for sy in 0..src_h as i32 {
        let dy = y0 + sy;
        if dy < 0 || dy >= ph {
            continue;
        }
        let s_row = (sy as usize * src_w as usize) * 4;
        let d_row = (dy as usize * pw as usize) * 4;
        for sx in 0..src_w as i32 {
            let dx = x0 + sx;
            if dx < 0 || dx >= pw {
                continue;
            }
            let si = s_row + (sx as usize) * 4;
            let sa = src[si + 3];
            if sa == 0 {
                continue;
            }
            let alpha = sa as f32 / 255.0;
            let inv = 1.0 - alpha;
            let di = d_row + (dx as usize) * 4;
            let new_a = (255.0 * alpha + dst[di + 3] as f32 * inv).round().clamp(0.0, 255.0) as u8;
            dst[di] = (src[si] as f32 * alpha + dst[di] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[di + 1] = (src[si + 1] as f32 * alpha + dst[di + 1] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[di + 2] = (src[si + 2] as f32 * alpha + dst[di + 2] as f32 * inv)
                .round()
                .clamp(0.0, new_a as f32) as u8;
            dst[di + 3] = new_a;
        }
    }
}

/// Fast 2x2 box-filter downsample from a 2x supersampled premultiplied Pixmap (2W x 2H -> W x H).
pub fn downsample_2x(src: &Pixmap) -> Pixmap {
    let dst_w = (src.width() / 2).max(1);
    let dst_h = (src.height() / 2).max(1);
    let mut dst = Pixmap::new(dst_w, dst_h).unwrap();
    let sw = src.width() as usize;
    let sdata = src.data();
    let ddata = dst.data_mut();
    for y in 0..dst_h as usize {
        let sy = y * 2;
        let row0 = sy * sw * 4;
        let row1 = (sy + 1) * sw * 4;
        let drow = y * dst_w as usize * 4;
        for x in 0..dst_w as usize {
            let sx = x * 2 * 4;
            let i00 = row0 + sx;
            let i01 = i00 + 4;
            let i10 = row1 + sx;
            let i11 = i10 + 4;
            let di = drow + x * 4;
            for c in 0..4 {
                let sum = sdata[i00 + c] as u32
                    + sdata[i01 + c] as u32
                    + sdata[i10 + c] as u32
                    + sdata[i11 + c] as u32;
                ddata[di + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    dst
}

pub fn draw_active_accent_wash(pm: &mut Pixmap, accent: [u8; 4], strength: f32) {
    let w = pm.width() as f32;
    let h = pm.height() as f32;
    let s = strength.clamp(0.0, 0.75);
    let top_a = (255.0 * s).round().clamp(0.0, 255.0) as u8;
    let mid_a = (255.0 * s * 0.34).round().clamp(0.0, 255.0) as u8;
    fill_linear_gradient(
        pm,
        0.0,
        0.0,
        w,
        h,
        18.0,
        (0.0, 0.0),
        (0.0, h),
        &[
            (0.0, [accent[0], accent[1], accent[2], top_a]),
            (0.58, [accent[0], accent[1], accent[2], mid_a]),
            (1.0, [accent[0], accent[1], accent[2], 0]),
        ],
    );
}

pub fn write_png_atomic(cache_dir: &Path, stem: &str, pm: &Pixmap) -> Option<PathBuf> {
    let _ = fs::create_dir_all(cache_dir);
    let safe: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let final_path = cache_dir.join(format!("{safe}.png"));
    let tmp_path = cache_dir.join(format!("{safe}.tmp.png"));
    pm.save_png(&tmp_path).ok()?;
    fs::rename(&tmp_path, &final_path).ok()?;
    Some(final_path)
}
