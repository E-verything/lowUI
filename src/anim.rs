/// Timing curves, same definitions as CSS `transition-timing-function`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    /// CSS `linear`.
    Linear,
    /// CSS `ease`.
    Ease,
    /// CSS `ease-in`.
    EaseIn,
    /// CSS `ease-out`.
    EaseOut,
    /// CSS `ease-in-out`.
    EaseInOut,
    /// CSS `cubic-bezier(x1, y1, x2, y2)`.
    Cubic(f32, f32, f32, f32),
}

impl Ease {
    /// Eased progress for linear progress `t` (clamped to 0..=1).
    #[must_use]
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Ease::Linear => t,
            Ease::Ease => cubic_bezier(0.25, 0.1, 0.25, 1.0, t),
            Ease::EaseIn => cubic_bezier(0.42, 0.0, 1.0, 1.0, t),
            Ease::EaseOut => cubic_bezier(0.0, 0.0, 0.58, 1.0, t),
            Ease::EaseInOut => cubic_bezier(0.42, 0.0, 0.58, 1.0, t),
            Ease::Cubic(a, b, c, d) => cubic_bezier(a, b, c, d, t),
        }
    }
}

/// Solves a CSS cubic-bezier for progress `x` (Newton steps with a bisection fallback).
#[must_use]
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let bez = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let d_bez = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let mut t = x;
    for _ in 0..8 {
        let err = bez(t, x1, x2) - x;
        if err.abs() < 1e-5 {
            return bez(t, y1, y2);
        }
        let d = d_bez(t, x1, x2);
        if d.abs() < 1e-6 {
            break;
        }
        t -= err / d;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    t = x;
    for _ in 0..30 {
        let v = bez(t, x1, x2);
        if (v - x).abs() < 1e-5 {
            break;
        }
        if v < x {
            lo = t;
        } else {
            hi = t;
        }
        t = f32::midpoint(lo, hi);
    }
    bez(t, y1, y2)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Transition {
    pub from: f32,
    pub to: f32,
    pub start: f32,
    pub secs: f32,
    pub ease: Ease,
}

impl Transition {
    pub(crate) fn value(&self, now: f32) -> f32 {
        if self.secs <= 0.0 {
            return self.to;
        }
        let p = ((now - self.start) / self.secs).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * self.ease.apply(p)
    }

    pub(crate) fn running(&self, now: f32) -> bool {
        now - self.start < self.secs
    }
}
