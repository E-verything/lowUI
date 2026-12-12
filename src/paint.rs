use crate::{Rect, Rgba};
use std::hash::{Hash, Hasher};

/// What a shape is filled with. Gradients follow CSS semantics (premultiplied interpolation).
#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    /// One flat colour.
    Solid(Rgba),
    /// CSS `linear-gradient(<angle>deg, ...)` laid out over `area` (usually the element's box).
    Linear {
        /// Box the gradient line is fitted to.
        area: Rect,
        /// Direction in degrees, CSS convention (0 = to top, 90 = to right).
        angle: f32,
        /// Colour stops as (position 0..=1, colour).
        stops: Vec<(f32, Rgba)>,
    },
    /// Circular gradient centred at (`cx`, `cy`) reaching the last stop at `radius`.
    Radial {
        /// Centre x in logical px.
        cx: f32,
        /// Centre y in logical px.
        cy: f32,
        /// Distance in logical px at which the last stop is reached.
        radius: f32,
        /// Colour stops as (position 0..=1, colour).
        stops: Vec<(f32, Rgba)>,
    },
}

impl From<Rgba> for Brush {
    fn from(c: Rgba) -> Self {
        Brush::Solid(c)
    }
}

/// CSS `box-shadow`; `blur` is the CSS blur radius (Gaussian sigma = blur / 2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Horizontal offset in logical px.
    pub dx: f32,
    /// Vertical offset in logical px.
    pub dy: f32,
    /// CSS blur radius in logical px.
    pub blur: f32,
    /// Grows (positive) or shrinks (negative) the shadow before blurring.
    pub spread: f32,
    /// Shadow colour.
    pub color: Rgba,
    /// `true` draws inside the box (CSS `inset`).
    pub inset: bool,
}

impl Shadow {
    /// A drop shadow outside the box, with no spread.
    #[must_use]
    pub const fn outer(dx: f32, dy: f32, blur: f32, color: Rgba) -> Self {
        Self {
            dx,
            dy,
            blur,
            spread: 0.0,
            color,
            inset: false,
        }
    }

    /// A shadow inside the box (CSS `inset`), with no spread.
    #[must_use]
    pub const fn inset(dx: f32, dy: f32, blur: f32, color: Rgba) -> Self {
        Self {
            dx,
            dy,
            blur,
            spread: 0.0,
            color,
            inset: true,
        }
    }
}

/// CSS `backdrop-filter` colour functions applied to what is already drawn underneath.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter {
    /// CSS `saturate()`; 1.0 leaves colours unchanged.
    pub saturate: f32,
    /// CSS `brightness()`; 1.0 leaves colours unchanged.
    pub brightness: f32,
    /// CSS `contrast()`; 1.0 leaves colours unchanged.
    pub contrast: f32,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            saturate: 1.0,
            brightness: 1.0,
            contrast: 1.0,
        }
    }
}

pub(crate) fn hash_f<H: Hasher>(h: &mut H, v: &[f32]) {
    for f in v {
        f.to_bits().hash(h);
    }
}

pub(crate) fn hash_brush<H: Hasher>(h: &mut H, b: &Brush) {
    match b {
        Brush::Solid(c) => {
            0u8.hash(h);
            c.hash(h);
        }
        Brush::Linear { area, angle, stops } => {
            1u8.hash(h);
            hash_f(h, &[area.x, area.y, area.w, area.h, *angle]);
            for (p, c) in stops {
                hash_f(h, &[*p]);
                c.hash(h);
            }
        }
        Brush::Radial {
            cx,
            cy,
            radius,
            stops,
        } => {
            2u8.hash(h);
            hash_f(h, &[*cx, *cy, *radius]);
            for (p, c) in stops {
                hash_f(h, &[*p]);
                c.hash(h);
            }
        }
    }
}

pub(crate) fn fade(c: Rgba, opacity: f32) -> Rgba {
    Rgba(c.0, c.1, c.2, (c.3 as f32 * opacity).round() as u8)
}

pub(crate) fn fade_brush(b: Brush, opacity: f32) -> Brush {
    if opacity >= 1.0 {
        return b;
    }
    match b {
        Brush::Solid(c) => Brush::Solid(fade(c, opacity)),
        Brush::Linear { area, angle, stops } => Brush::Linear {
            area,
            angle,
            stops: stops
                .into_iter()
                .map(|(p, c)| (p, fade(c, opacity)))
                .collect(),
        },
        Brush::Radial {
            cx,
            cy,
            radius,
            stops,
        } => Brush::Radial {
            cx,
            cy,
            radius,
            stops: stops
                .into_iter()
                .map(|(p, c)| (p, fade(c, opacity)))
                .collect(),
        },
    }
}
