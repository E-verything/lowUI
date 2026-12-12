use crate::Rgba;
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use harfrust::font::glyph::outline::{ControlBoundsSink, DrawMemory, DrawOptions, PathSink};
use harfrust::font::metrics::LineBox;
use harfrust::{Buffer, Font, GlyphId, ShapeOptions, ShaperFont};
use std::collections::HashMap;

/// Handle to a font loaded with [`crate::Ui::font`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontId(pub(crate) u16);

/// How a run of text looks. `tracking` is CSS `letter-spacing` in logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font to draw with.
    pub font: FontId,
    /// Size in logical px (CSS `font-size`).
    pub size: f32,
    /// Text colour.
    pub color: Rgba,
    /// Extra space between letters in logical px (CSS `letter-spacing`).
    pub tracking: f32,
}

impl TextStyle {
    /// A style with no letter spacing.
    #[must_use]
    pub fn new(font: FontId, size: f32, color: Rgba) -> Self {
        Self {
            font,
            size,
            color,
            tracking: 0.0,
        }
    }

    /// Returns this style with letter spacing set to `px`.
    #[must_use]
    pub fn tracking(mut self, px: f32) -> Self {
        self.tracking = px;
        self
    }

    /// Returns this style with a different colour.
    #[must_use]
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = color;
        self
    }
}

/// Shaped glyph run; positions are in em units so one shaping serves every display scale.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub glyphs: Vec<(u16, f32)>,
    pub width_em: f32,
}

#[derive(Hash, PartialEq, Eq)]
struct GlyphKey {
    font: u16,
    gid: u16,
    px64: u32,
    sub: u8,
}

struct Glyph {
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    cov: Vec<u8>,
}

/// Horizontal sub-pixel positions per glyph, matching browsers' sub-pixel text positioning.
const SUBPIXELS: f32 = 4.0;

pub(crate) struct Fonts {
    faces: Vec<Font>,
    names: HashMap<String, FontId>,
    glyphs: HashMap<GlyphKey, Glyph>,
    /// Coverage → alpha curve; 1.0 is linear, higher draws heavier strokes (browsers boost contrast).
    weight_boost: f32,
    lut: [u8; 256],
}

struct Outline {
    r: Rasterizer,
    scale: f32,
    dx: f32,
    dy: f32,
    last: Point,
    start: Point,
}

impl Outline {
    fn p(&self, x: f32, y: f32) -> Point {
        point(x * self.scale + self.dx, -y * self.scale + self.dy)
    }
}

impl PathSink for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = self.p(x, y);
        self.start = self.last;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.r.draw_line(self.last, p);
        self.last = p;
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (c, p) = (self.p(cx0, cy0), self.p(x, y));
        self.r.draw_quad(self.last, c, p);
        self.last = p;
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.p(cx0, cy0), self.p(cx1, cy1), self.p(x, y));
        self.r.draw_cubic(self.last, c1, c2, p);
        self.last = p;
    }
    fn close(&mut self) {
        if self.last != self.start {
            self.r.draw_line(self.last, self.start);
        }
        self.last = self.start;
    }
}

impl Fonts {
    pub(crate) fn new() -> Self {
        let mut f = Self {
            faces: Vec::new(),
            names: HashMap::new(),
            glyphs: HashMap::new(),
            weight_boost: 1.0,
            lut: [0; 256],
        };
        f.set_weight_boost(1.0);
        f
    }

    pub(crate) fn set_weight_boost(&mut self, k: f32) {
        self.weight_boost = k;
        for (i, v) in self.lut.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *v = ((1.0 - (1.0 - c).powf(k)) * 255.0).round() as u8;
        }
        self.glyphs.clear();
    }

    /// Loads a font file from the system font folder (memory-mapped, so it is not private RAM).
    pub(crate) fn load(&mut self, file: &str) -> Option<FontId> {
        if let Some(id) = self.names.get(file) {
            return Some(*id);
        }
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let path = if file.contains(['\\', '/']) {
            file.to_owned()
        } else {
            format!("{dir}\\Fonts\\{file}")
        };
        let data = crate::platform::map_file(&path)?;
        // Borrows the mapped bytes; tables are parsed on first use, not up front.
        let face = Font::new(data, 0)?;
        let id = FontId(self.faces.len() as u16);
        self.faces.push(face);
        self.names.insert(file.to_owned(), id);
        Some(id)
    }

    /// Shapes `text` with the font's default features; unshapeable input yields no glyphs.
    fn shaped(&self, font: FontId, text: &str) -> Buffer {
        let mut buf = Buffer::new();
        buf.push_str(text);
        buf.guess_segment_properties();
        let shaper = ShaperFont::new(&self.faces[font.0 as usize]);
        if harfrust::shape(&shaper, &mut buf, ShapeOptions::new()).is_err() {
            buf.clear();
        }
        buf
    }

    pub(crate) fn shape(&self, font: FontId, text: &str, size: f32, tracking: f32) -> Run {
        let out = self.shaped(font, text);
        let upem = self.faces[font.0 as usize].units_per_em() as f32;
        let track_em = if size > 0.0 { tracking / size } else { 0.0 };
        let mut x = 0.0;
        let mut glyphs = Vec::with_capacity(out.len());
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            glyphs.push((info.glyph_id as u16, x + pos.x_offset as f32 / upem));
            x += pos.x_advance as f32 / upem + track_em;
        }
        Run {
            glyphs,
            width_em: x,
        }
    }

    /// x (em) of every char boundary of `text`: entry i is where char i starts, the last entry is the run width.
    pub(crate) fn char_stops(
        &self,
        font: FontId,
        text: &str,
        size: f32,
        tracking: f32,
    ) -> Vec<f32> {
        let out = self.shaped(font, text);
        let upem = self.faces[font.0 as usize].units_per_em() as f32;
        let track_em = if size > 0.0 { tracking / size } else { 0.0 };
        let mut at_byte = vec![f32::NAN; text.len() + 1];
        let mut x = 0.0;
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            let c = info.cluster as usize;
            if at_byte[c].is_nan() {
                at_byte[c] = x;
            }
            x += pos.x_advance as f32 / upem + track_em;
        }
        at_byte[text.len()] = x;
        // A char inside a multi-char cluster (ligature) has no glyph of its own; it sits at its cluster's start.
        let mut last = 0.0;
        text.char_indices()
            .map(|(b, _)| b)
            .chain(std::iter::once(text.len()))
            .map(|b| {
                if !at_byte[b].is_nan() {
                    last = at_byte[b];
                }
                last
            })
            .collect()
    }

    /// (ascent, descent) in em from `hhea` (what Chromium uses for line boxes, webfonts and system fonts alike).
    pub(crate) fn metrics(&self, font: FontId) -> (f32, f32) {
        let (line, upem) = self.line_box(font);
        (
            line.ascender.to_f32() / upem,
            line.descender.to_f32().abs() / upem,
        )
    }

    /// `hhea` line gap in em; CSS `line-height: normal` adds it to ascent + descent.
    pub(crate) fn line_gap(&self, font: FontId) -> f32 {
        let (line, upem) = self.line_box(font);
        line.line_gap.to_f32() / upem
    }

    /// `hhea` line metrics, or `OS/2` typo metrics when the font sets `USE_TYPO_METRICS`; and units per em.
    fn line_box(&self, font: FontId) -> (LineBox, f32) {
        let m = self.faces[font.0 as usize].metrics();
        let typo = m.typo_line.filter(|_| m.use_typo_metrics);
        let line = typo.or(m.hhea_line).unwrap_or_default();
        (line, f32::from(m.units_per_em))
    }

    fn glyph(&mut self, font: FontId, gid: u16, px: f32, sub: u8) -> &Glyph {
        let face = &self.faces[font.0 as usize];
        let key = GlyphKey {
            font: font.0,
            gid,
            px64: (px * 64.0).round() as u32,
            sub,
        };
        self.glyphs.entry(key).or_insert_with(|| {
            let scale = px / face.units_per_em() as f32;
            let subx = sub as f32 / SUBPIXELS;
            let empty = Glyph {
                left: 0,
                top: 0,
                w: 0,
                h: 0,
                cov: Vec::new(),
            };
            // Unhinted outline in font units; control-point bounds match the glyf header box.
            let outlines = face.outline_glyphs();
            let Some(outline) = outlines.get(GlyphId::new(u32::from(gid))) else {
                return empty;
            };
            let opts = DrawOptions::new();
            let mut bounds = ControlBoundsSink::new();
            if outline
                .draw(&opts, DrawMemory::Scratch, &mut bounds)
                .is_err()
            {
                return empty;
            }
            let Some(bb) = bounds.bounding_box() else {
                return empty;
            };
            let left = (bb.x_min * scale + subx).floor() as i32 - 1;
            let top = (-bb.y_max * scale).floor() as i32 - 1;
            let w = (bb.x_max * scale + subx).ceil() as i32 - left + 1;
            let h = (-bb.y_min * scale).ceil() as i32 - top + 1;
            let mut o = Outline {
                r: Rasterizer::new(w as usize, h as usize),
                scale,
                dx: subx - left as f32,
                dy: -top as f32,
                last: point(0.0, 0.0),
                start: point(0.0, 0.0),
            };
            if outline.draw(&opts, DrawMemory::Scratch, &mut o).is_err() {
                return empty;
            }
            let mut cov = vec![0u8; (w * h) as usize];
            let lut = &self.lut;
            o.r.for_each_pixel(|i, v| cov[i] = lut[(v.clamp(0.0, 1.0) * 255.0).round() as usize]);
            Glyph {
                left,
                top,
                w,
                h,
                cov,
            }
        })
    }

    /// Blends a run into a premultiplied BGRA buffer, only inside `clip` (x0, y0, x1, y1); `x`/`baseline`/`px` are physical pixels.
    #[expect(
        clippy::too_many_arguments,
        reason = "hot per-glyph blit; a parameter struct adds nothing"
    )]
    pub(crate) fn draw(
        &mut self,
        dst: &mut [u8],
        dw: i32,
        clip: (i32, i32, i32, i32),
        font: FontId,
        run: &Run,
        x: f32,
        baseline: f32,
        px: f32,
        color: Rgba,
    ) {
        let (bgr, alpha) = (
            [color.2 as f32, color.1 as f32, color.0 as f32],
            color.3 as f32 / 255.0,
        );
        let by = baseline.round() as i32;
        for &(gid, gx) in &run.glyphs {
            let pos = x + gx * px;
            let ix = pos.floor();
            let sub = (((pos - ix) * SUBPIXELS).round() as u8).min(SUBPIXELS as u8 - 1);
            let g = self.glyph(font, gid, px, sub);
            let (ox, oy) = (ix as i32 + g.left, by + g.top);
            for row in 0..g.h {
                let py = oy + row;
                if py < clip.1 || py >= clip.3 {
                    continue;
                }
                for col in 0..g.w {
                    let qx = ox + col;
                    if qx < clip.0 || qx >= clip.2 {
                        continue;
                    }
                    let c = g.cov[(row * g.w + col) as usize];
                    if c == 0 {
                        continue;
                    }
                    let a = c as f32 / 255.0 * alpha;
                    let i = ((py * dw + qx) * 4) as usize;
                    for k in 0..3 {
                        dst[i + k] = (bgr[k] * a + dst[i + k] as f32 * (1.0 - a)).round() as u8;
                    }
                    dst[i + 3] = (255.0 * a + dst[i + 3] as f32 * (1.0 - a)).round() as u8;
                }
            }
        }
    }
}
