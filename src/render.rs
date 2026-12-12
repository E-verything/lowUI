use crate::font::Fonts;
use crate::paint::{Brush, Filter, Shadow};
use crate::ui::{Blend, Cmd, Item};
use crate::{Rect, Rgba};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform,
};

/// Above this many separate regions one bounding box is cheaper than many small paints.
const MAX_REGIONS: usize = 6;
/// Shadow masks kept between frames; shadows rarely change, so a small cache avoids re-blurring.
const SHADOW_CACHE_MAX: usize = 256;

/// Areas whose draw commands appeared or disappeared since the previous frame.
pub(crate) fn dirty_regions(old: &[Item], new: &[Item]) -> Vec<Rect> {
    let olds: HashSet<u64> = old.iter().map(|i| i.hash).collect();
    let news: HashSet<u64> = new.iter().map(|i| i.hash).collect();
    let mut rects: Vec<Rect> = new
        .iter()
        .filter(|i| !olds.contains(&i.hash))
        .chain(old.iter().filter(|i| !news.contains(&i.hash)))
        .map(|i| i.bounds)
        .collect();
    'merge: loop {
        for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                if rects[i].intersects(&rects[j].expand(8.0)) {
                    rects[i] = rects[i].union(&rects[j]);
                    rects.swap_remove(j);
                    continue 'merge;
                }
            }
        }
        break;
    }
    if rects.len() > MAX_REGIONS {
        let all = rects.iter().skip(1).fold(rects[0], |a, r| a.union(r));
        rects = vec![all];
    }
    rects
}

/// tiny-skia writes RGBA byte order; swapping R and B makes its output the DIB's BGRA.
fn color(c: Rgba) -> Color {
    Color::from_rgba8(c.2, c.1, c.0, c.3)
}

/// CSS interpolates gradients in premultiplied space; a transparent stop takes its neighbours' hue.
fn css_stops(stops: &[(f32, Rgba)]) -> Vec<GradientStop> {
    let mut out = Vec::with_capacity(stops.len() + 2);
    for (i, (p, c)) in stops.iter().enumerate() {
        if c.3 != 0 {
            out.push(GradientStop::new(*p, color(*c)));
            continue;
        }
        let prev = stops[..i].iter().rev().find(|s| s.1.3 != 0).map(|s| s.1);
        let next = stops[i + 1..].iter().find(|s| s.1.3 != 0).map(|s| s.1);
        for n in [prev, next].into_iter().flatten() {
            out.push(GradientStop::new(*p, color(Rgba(n.0, n.1, n.2, 0))));
        }
        if prev.is_none() && next.is_none() {
            out.push(GradientStop::new(*p, color(*c)));
        }
    }
    out
}

fn shader(b: &Brush) -> Shader<'static> {
    match b {
        Brush::Solid(c) => Shader::SolidColor(color(*c)),
        Brush::Linear { area, angle, stops } => {
            let a = angle.to_radians();
            let (dx, dy) = (a.sin(), -a.cos());
            let len = (area.w * a.sin()).abs() + (area.h * a.cos()).abs();
            let (cx, cy) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
            let start = Point::from_xy(cx - dx * len / 2.0, cy - dy * len / 2.0);
            let end = Point::from_xy(cx + dx * len / 2.0, cy + dy * len / 2.0);
            LinearGradient::new(
                start,
                end,
                css_stops(stops),
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap_or(Shader::SolidColor(color(stops[0].1)))
        }
        Brush::Radial {
            cx,
            cy,
            radius,
            stops,
        } => {
            let c = Point::from_xy(*cx, *cy);
            RadialGradient::new(
                c,
                0.0,
                c,
                *radius,
                css_stops(stops),
                SpreadMode::Pad,
                Transform::identity(),
            )
            .unwrap_or(Shader::SolidColor(color(stops[0].1)))
        }
    }
}

fn paint(b: &Brush, blend: Blend) -> Paint<'static> {
    Paint {
        shader: shader(b),
        anti_alias: true,
        blend_mode: match blend {
            Blend::Normal => BlendMode::SourceOver,
            Blend::Screen => BlendMode::Screen,
        },
        ..Paint::default()
    }
}

fn rrect(r: &Rect, radius: f32) -> Option<Path> {
    let k = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    if k == 0.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(
            x, y, w, h,
        )?));
    }
    // Cubic quarter-circles (kappa) match browsers' rounded corners better than quadratics.
    let c = k * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + k, y);
    pb.line_to(x + w - k, y);
    pb.cubic_to(x + w - k + c, y, x + w, y + k - c, x + w, y + k);
    pb.line_to(x + w, y + h - k);
    pb.cubic_to(x + w, y + h - k + c, x + w - k + c, y + h, x + w - k, y + h);
    pb.line_to(x + k, y + h);
    pb.cubic_to(x + k - c, y + h, x, y + h - k + c, x, y + h - k);
    pb.line_to(x, y + k);
    pb.cubic_to(x, y + k - c, x + k - c, y, x + k, y);
    pb.close();
    pb.finish()
}

#[derive(Hash, PartialEq, Eq)]
struct ShadowKey([i32; 10]);

struct ShadowMask {
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
    alpha: Vec<u8>,
}

/// Render state that survives between frames.
#[derive(Default)]
pub(crate) struct Cache {
    shadows: HashMap<ShadowKey, Rc<ShadowMask>>,
}

/// Box sizes whose three passes approximate a Gaussian of `sigma`.
fn box_sizes(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let w_ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = w_ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n)
        / (-4.0 * wl as f32 - 4.0);
    let m = m_ideal.round() as i32;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = if (i as i32) < m {
            wl.max(1) as usize
        } else {
            wu.max(1) as usize
        };
    }
    out
}

/// In-place Gaussian blur of an alpha buffer; samples outside the buffer repeat the edge.
fn blur_alpha(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma < 0.3 {
        return;
    }
    let mut tmp = vec![0f32; a.len()];
    for size in box_sizes(sigma) {
        let r = (size / 2) as isize;
        box_pass(a, &mut tmp, w, h, w, 1, r);
        box_pass(&tmp, a, h, w, 1, w, r);
    }
}

/// One box-filter pass along rows (`step` 1) or columns (`step` = width).
fn box_pass(
    src: &[f32],
    dst: &mut [f32],
    len: usize,
    lines: usize,
    stride: usize,
    step: usize,
    r: isize,
) {
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        let base = line * stride;
        let at = |i: isize| src[base + (i.clamp(0, len as isize - 1) as usize) * step];
        let mut sum: f32 = (-r..=r).map(at).sum();
        for i in 0..len as isize {
            dst[base + i as usize * step] = sum * norm;
            sum += at(i + r + 1) - at(i - r);
        }
    }
}

fn coverage(path: &Path, ox: i32, oy: i32, w: i32, h: i32) -> Vec<f32> {
    let mut m = Mask::new(w as u32, h as u32).expect("mask size");
    m.fill_path(
        path,
        FillRule::Winding,
        true,
        Transform::from_translate(-ox as f32, -oy as f32),
    );
    m.data().iter().map(|&v| v as f32 / 255.0).collect()
}

fn make_shadow(r: Rect, radius: f32, s: &Shadow) -> Option<ShadowMask> {
    let sigma = s.blur / 2.0;
    let pad = (sigma * 3.0).ceil() as i32 + 2;
    let box_path = rrect(&r, radius)?;
    let (ox, oy, w, h, mut a) = if s.inset {
        let ox = r.x.floor() as i32 - pad;
        let oy = r.y.floor() as i32 - pad;
        let (w, h) = (
            r.w.ceil() as i32 + 2 * pad + 1,
            r.h.ceil() as i32 + 2 * pad + 1,
        );
        let inner = Rect::new(
            r.x + s.dx + s.spread,
            r.y + s.dy + s.spread,
            r.w - 2.0 * s.spread,
            r.h - 2.0 * s.spread,
        );
        let a: Vec<f32> = match rrect(&inner, (radius - s.spread).max(0.0)) {
            Some(p) => coverage(&p, ox, oy, w, h)
                .into_iter()
                .map(|v| 1.0 - v)
                .collect(),
            None => vec![1.0; (w * h) as usize],
        };
        (ox, oy, w, h, a)
    } else {
        let shape = Rect::new(
            r.x + s.dx - s.spread,
            r.y + s.dy - s.spread,
            r.w + 2.0 * s.spread,
            r.h + 2.0 * s.spread,
        );
        let ox = shape.x.floor() as i32 - pad;
        let oy = shape.y.floor() as i32 - pad;
        let (w, h) = (
            shape.w.ceil() as i32 + 2 * pad + 1,
            shape.h.ceil() as i32 + 2 * pad + 1,
        );
        let p = rrect(&shape, radius + s.spread)?;
        (ox, oy, w, h, coverage(&p, ox, oy, w, h))
    };
    blur_alpha(&mut a, w as usize, h as usize, sigma);
    let boxc = coverage(&box_path, ox, oy, w, h);
    let alpha = a
        .iter()
        .zip(&boxc)
        .map(|(v, b)| {
            // Outer shadows are clipped out of the element's box, inset ones into it (CSS).
            let k = if s.inset { *b } else { 1.0 - b };
            (v * k * 255.0).round() as u8
        })
        .collect();
    Some(ShadowMask {
        ox,
        oy,
        w,
        h,
        alpha,
    })
}

impl Cache {
    fn shadow(&mut self, r: Rect, radius: f32, s: &Shadow) -> Option<Rc<ShadowMask>> {
        let q = |v: f32| (v * 4.0).round() as i32;
        let (fx, fy) = (r.x - r.x.floor(), r.y - r.y.floor());
        let key = ShadowKey([
            q(r.w),
            q(r.h),
            q(radius),
            q(s.blur),
            q(s.spread),
            q(s.dx),
            q(s.dy),
            s.inset as i32,
            q(fx),
            q(fy),
        ]);
        if let Some(m) = self.shadows.get(&key) {
            return Some(m.clone());
        }
        // Built at the origin's fractional offset so one mask serves every integer position.
        let local = Rect::new(fx, fy, r.w, r.h);
        let m = Rc::new(make_shadow(local, radius, s)?);
        if self.shadows.len() >= SHADOW_CACHE_MAX {
            self.shadows.clear();
        }
        self.shadows.insert(key, m.clone());
        Some(m)
    }
}

fn blend_mask(pm: &mut Pixmap, m: &ShadowMask, at_x: i32, at_y: i32, c: Rgba) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let data = pm.data_mut();
    let bgr = [c.2 as f32, c.1 as f32, c.0 as f32];
    let ca = c.3 as f32 / 255.0;
    for row in 0..m.h {
        let y = at_y + m.oy + row;
        if y < 0 || y >= ph {
            continue;
        }
        for col in 0..m.w {
            let x = at_x + m.ox + col;
            if x < 0 || x >= pw {
                continue;
            }
            let v = m.alpha[(row * m.w + col) as usize];
            if v == 0 {
                continue;
            }
            let a = v as f32 / 255.0 * ca;
            let i = ((y * pw + x) * 4) as usize;
            for k in 0..3 {
                data[i + k] = (bgr[k] * a + data[i + k] as f32 * (1.0 - a)).round() as u8;
            }
            data[i + 3] = (255.0 * a + data[i + 3] as f32 * (1.0 - a)).round() as u8;
        }
    }
}

/// Applies CSS saturate/brightness/contrast to premultiplied BGRA pixels under `path` (only its bounding box is visited).
fn apply_filter(pm: &mut Pixmap, path: &Path, tf: Transform, f: &Filter) {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let Some(b) = path.clone().transform(tf).map(|p| p.bounds()) else {
        return;
    };
    let bx0 = (b.left().floor() as i32).clamp(0, pw);
    let by0 = (b.top().floor() as i32).clamp(0, ph);
    let bx1 = (b.right().ceil() as i32).clamp(0, pw);
    let by1 = (b.bottom().ceil() as i32).clamp(0, ph);
    let (mw, mh) = (bx1 - bx0, by1 - by0);
    let Some(mut mask) = Mask::new(mw.max(0) as u32, mh.max(0) as u32) else {
        return;
    };
    mask.fill_path(
        path,
        FillRule::Winding,
        true,
        tf.post_translate(-bx0 as f32, -by0 as f32),
    );
    let s = f.saturate;
    let m = [
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ];
    let data = pm.data_mut();
    for my in 0..mh {
        for mx in 0..mw {
            let cov = mask.data()[(my * mw + mx) as usize];
            if cov == 0 {
                continue;
            }
            let p = (((by0 + my) * pw + bx0 + mx) * 4) as usize;
            let a = data[p + 3] as f32;
            if a == 0.0 {
                continue;
            }
            let rgb = [data[p + 2] as f32, data[p + 1] as f32, data[p] as f32];
            let t = cov as f32 / 255.0;
            for (k, idx) in [p + 2, p + 1, p].into_iter().enumerate() {
                let v = (m[k][0] * rgb[0] + m[k][1] * rgb[1] + m[k][2] * rgb[2]) * f.brightness;
                let o = ((v - 0.5 * a) * f.contrast + 0.5 * a).clamp(0.0, a);
                data[idx] = (data[idx] as f32 + (o - data[idx] as f32) * t).round() as u8;
            }
        }
    }
}

/// Bilinear magnification of `small` (whose pixel (1,1) maps to `dst` (0,0), `d`× larger), written over `dst`.
/// Only used for the leading layer, so `dst` holds just the base colour and is overwritten (base must be transparent).
fn upscale_into(small: &Pixmap, dst: &mut Pixmap, d: f32) {
    let sw = small.width() as usize;
    let sh = small.height() as usize;
    let dw = dst.width() as usize;
    let src = small.data();
    let cols: Vec<(usize, u32)> = (0..dw)
        .map(|x| {
            let f = ((x as f32 + 0.5) / d + 0.5).max(0.0);
            let i = (f.floor() as usize).min(sw - 2);
            (i * 4, ((f - i as f32).clamp(0.0, 1.0) * 256.0) as u32)
        })
        .collect();
    for (y, orow) in dst.data_mut().chunks_exact_mut(dw * 4).enumerate() {
        let f = ((y as f32 + 0.5) / d + 0.5).max(0.0);
        let j = (f.floor() as usize).min(sh - 2);
        let wy = ((f - j as f32).clamp(0.0, 1.0) * 256.0) as u32;
        let top = &src[j * sw * 4..(j + 1) * sw * 4];
        let bot = &src[(j + 1) * sw * 4..(j + 2) * sw * 4];
        for (o, &(i, wx)) in orow.chunks_exact_mut(4).zip(&cols) {
            let (t, b) = (&top[i..i + 8], &bot[i..i + 8]);
            for k in 0..4 {
                let tv = t[k] as u32 * (256 - wx) + t[k + 4] as u32 * wx;
                let bv = b[k] as u32 * (256 - wx) + b[k + 4] as u32 * wx;
                o[k] = ((tv * (256 - wy) + bv * wy + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

/// Browsers paint box backgrounds, borders and shadows on whole device pixels: x = round(x), right = round(x + w).
fn snap(r: &Rect, scale: f32) -> Rect {
    let (x0, y0) = ((r.x * scale).round(), (r.y * scale).round());
    let (x1, y1) = ((r.right() * scale).round(), (r.bottom() * scale).round());
    Rect::new(x0 / scale, y0 / scale, (x1 - x0) / scale, (y1 - y0) / scale)
}

thread_local! {
    /// Microseconds per command kind (lowres, fill, stroke, circle, text, image, shadow, backdrop, copy) for LOWUI_STATS.
    pub(crate) static PROFILE: std::cell::RefCell<[u128; 9]> = const { std::cell::RefCell::new([0; 9]) };
}

fn prof(k: usize, t: std::time::Instant) {
    PROFILE.with(|p| p.borrow_mut()[k] += t.elapsed().as_micros());
}

pub(crate) struct Target<'a> {
    pub dib: &'a mut [u8],
    pub w: i32,
    pub h: i32,
}

/// Pixel-space clip box: left, top, right, bottom.
type PxRect = (i32, i32, i32, i32);
/// One cached clip mask: its logical rect, the mask, and its pixel box in the region.
type ClipMask = (Rect, Mask, PxRect);

/// Paints one region (logical `area`) into the window bitmap using a scratch buffer of just that size.
#[expect(
    clippy::too_many_arguments,
    reason = "hot per-frame path; borrows split across Ui and window state"
)]
pub(crate) fn paint_region(
    items: &[Item],
    fonts: &mut Fonts,
    images: &[(Pixmap, u32)],
    cache: &mut Cache,
    scale: f32,
    area: Rect,
    base: Rgba,
    t: &mut Target<'_>,
) -> Option<PxRect> {
    let x0 = ((area.x * scale).floor() as i32).clamp(0, t.w);
    let y0 = ((area.y * scale).floor() as i32).clamp(0, t.h);
    let x1 = ((area.right() * scale).ceil() as i32).clamp(0, t.w);
    let y1 = ((area.bottom() * scale).ceil() as i32).clamp(0, t.h);
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut pm = Pixmap::new(w as u32, h as u32)?;
    pm.fill(color(base));
    let tf = Transform::from_scale(scale, scale).post_translate(-x0 as f32, -y0 as f32);
    let clip = Rect::new(
        x0 as f32 / scale,
        y0 as f32 / scale,
        w as f32 / scale,
        h as f32 / scale,
    );
    let mut stroke = Stroke::default();
    let phys = |r: &Rect| Rect::new(r.x * scale, r.y * scale, r.w * scale, r.h * scale);
    // Leading low-resolution layer: rasterise small, then upscale once into the region.
    // The low-res layer overwrites the region, so it only applies on a transparent base (glass windows).
    let lead = if base.3 == 0 {
        items.iter().take_while(|i| i.low > 1).count()
    } else {
        0
    };
    let t0 = std::time::Instant::now();
    if lead > 0 {
        let d = items[0].low as f32;
        let (sw, sh) = (
            (w as f32 / d).ceil() as u32 + 2,
            (h as f32 / d).ceil() as u32 + 2,
        );
        if let Some(mut small) = Pixmap::new(sw, sh) {
            let stf = Transform::from_scale(scale / d, scale / d)
                .post_translate(-x0 as f32 / d + 1.0, -y0 as f32 / d + 1.0);
            for it in items[..lead].iter().filter(|i| i.bounds.intersects(&clip)) {
                if let Cmd::Fill {
                    r,
                    radius,
                    brush,
                    blend,
                } = &it.cmd
                {
                    if let Some(p) = rrect(r, *radius) {
                        small.fill_path(&p, &paint(brush, *blend), FillRule::Winding, stf, None);
                    }
                }
            }
            prof(3, t0);
            let t1 = std::time::Instant::now();
            upscale_into(&small, &mut pm, d);
            prof(0, t1);
        }
    }
    // Clip masks for this region, one per distinct clip rectangle.
    let mut masks: Vec<ClipMask> = Vec::new();
    for it in items[lead..].iter().filter(|i| i.bounds.intersects(&clip)) {
        let t0 = std::time::Instant::now();
        let (mask, text_clip) = match it.clip {
            None => (None, (0, 0, w, h)),
            Some(c) => {
                if !masks.iter().any(|m| m.0 == c) {
                    let s = snap(&c, scale);
                    let px = (
                        ((s.x * scale).round() as i32 - x0).clamp(0, w),
                        ((s.y * scale).round() as i32 - y0).clamp(0, h),
                        ((s.right() * scale).round() as i32 - x0).clamp(0, w),
                        ((s.bottom() * scale).round() as i32 - y0).clamp(0, h),
                    );
                    let mut m = Mask::new(w as u32, h as u32)?;
                    if let Some(r) = tiny_skia::Rect::from_ltrb(
                        px.0 as f32,
                        px.1 as f32,
                        px.2 as f32,
                        px.3 as f32,
                    ) {
                        m.fill_path(
                            &PathBuilder::from_rect(r),
                            FillRule::Winding,
                            false,
                            Transform::identity(),
                        );
                    }
                    masks.push((c, m, px));
                }
                let m = masks.iter().find(|m| m.0 == c).expect("mask just inserted");
                (Some(&m.1), m.2)
            }
        };
        let kind = match &it.cmd {
            Cmd::Fill { .. } | Cmd::Hole { .. } => 1,
            Cmd::Stroke { .. } => 2,
            Cmd::Circle { .. } => 3,
            Cmd::Text { .. } => 4,
            Cmd::Image { .. } => 5,
            Cmd::Shadow { .. } => 6,
            Cmd::Backdrop { .. } => 7,
        };
        match &it.cmd {
            Cmd::Fill {
                r,
                radius,
                brush,
                blend,
            } => {
                if let Some(p) = rrect(&snap(r, scale), *radius) {
                    pm.fill_path(&p, &paint(brush, *blend), FillRule::Winding, tf, mask);
                }
            }
            Cmd::Hole {
                outer,
                inner,
                radius,
                color,
            } => {
                let mut pb = PathBuilder::new();
                if let Some(o) = tiny_skia::Rect::from_xywh(outer.x, outer.y, outer.w, outer.h) {
                    pb.push_rect(o);
                }
                if let Some(p) = rrect(&snap(inner, scale), *radius) {
                    pb.push_path(&p);
                }
                if let Some(p) = pb.finish() {
                    pm.fill_path(
                        &p,
                        &paint(&Brush::Solid(*color), Blend::Normal),
                        FillRule::EvenOdd,
                        tf,
                        mask,
                    );
                }
            }
            Cmd::Stroke {
                r,
                radius,
                width,
                brush,
                dash,
            } => {
                // Snap the border box (the stroke runs half a line inside it), not the stroke centre line.
                let h = width / 2.0;
                let outer = snap(&r.expand(h), scale);
                if let Some(p) = rrect(&outer.shrink(h), *radius) {
                    stroke.width = *width;
                    stroke.dash = if dash.0 > 0.0 {
                        tiny_skia::StrokeDash::new(vec![dash.0, dash.1], 0.0)
                    } else {
                        None
                    };
                    pm.stroke_path(&p, &paint(brush, Blend::Normal), &stroke, tf, mask);
                }
            }
            Cmd::Circle { cx, cy, r, brush } => {
                if let Some(p) = PathBuilder::from_circle(*cx, *cy, *r) {
                    pm.fill_path(
                        &p,
                        &paint(brush, Blend::Normal),
                        FillRule::Winding,
                        tf,
                        mask,
                    );
                }
            }
            Cmd::Text {
                x,
                baseline,
                style,
                run,
            } => {
                fonts.draw(
                    pm.data_mut(),
                    w,
                    text_clip,
                    style.font,
                    run,
                    x * scale - x0 as f32,
                    baseline * scale - y0 as f32,
                    style.size * scale,
                    style.color,
                );
            }
            Cmd::Image { r, img, opacity } => {
                let src = &images[img.0].0;
                let (sx, sy) = (r.w / src.width() as f32, r.h / src.height() as f32);
                let itf = Transform::from_row(sx, 0.0, 0.0, sy, r.x, r.y).post_concat(tf);
                let exact = (itf.sx - 1.0).abs() < 1e-3
                    && (itf.sy - 1.0).abs() < 1e-3
                    && itf.tx.fract() == 0.0
                    && itf.ty.fract() == 0.0;
                let pp = PixmapPaint {
                    opacity: *opacity,
                    quality: if exact {
                        FilterQuality::Nearest
                    } else {
                        FilterQuality::Bilinear
                    },
                    ..PixmapPaint::default()
                };
                pm.draw_pixmap(0, 0, src.as_ref(), &pp, itf, None);
            }
            Cmd::Shadow { r, radius, s } => {
                let pr = phys(&snap(r, scale));
                let ps = Shadow {
                    dx: s.dx * scale,
                    dy: s.dy * scale,
                    blur: s.blur * scale,
                    spread: s.spread * scale,
                    ..*s
                };
                if let Some(m) = cache.shadow(pr, radius * scale, &ps) {
                    blend_mask(
                        &mut pm,
                        &m,
                        pr.x.floor() as i32 - x0,
                        pr.y.floor() as i32 - y0,
                        s.color,
                    );
                }
            }
            Cmd::Backdrop { r, radius, f } => {
                if let Some(p) = rrect(&snap(r, scale), *radius) {
                    apply_filter(&mut pm, &p, tf, f);
                }
            }
        }
        prof(kind, t0);
    }
    let t0 = std::time::Instant::now();
    let src = pm.data();
    let row = w as usize * 4;
    for y in 0..h as usize {
        let d = ((y0 as usize + y) * t.w as usize + x0 as usize) * 4;
        t.dib[d..d + row].copy_from_slice(&src[y * row..(y + 1) * row]);
    }
    prof(8, t0);
    Some((x0, y0, x1, y1))
}
