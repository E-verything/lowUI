/// Rectangle in logical pixels (1.0 = 1 px at 100% display scaling).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// A rectangle from its top-left corner and size.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge (`x + w`).
    #[must_use]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge (`y + h`).
    #[must_use]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Whether point `p` lies inside; the right and bottom edges are excluded.
    #[must_use]
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }

    /// Whether the two rectangles overlap by a non-zero area.
    #[must_use]
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    /// Smallest rectangle containing both.
    #[must_use]
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(
            x,
            y,
            self.right().max(o.right()) - x,
            self.bottom().max(o.bottom()) - y,
        )
    }

    /// Overlap of both rectangles; `None` when they do not overlap.
    #[must_use]
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }

    /// Moves every edge inward by `d`; width and height never go below 0.
    #[must_use]
    pub fn shrink(&self, d: f32) -> Rect {
        Rect::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }

    /// Moves every edge outward by `d`.
    #[must_use]
    pub fn expand(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }

    /// Same top-left corner, new size.
    #[must_use]
    pub fn with_size(&self, w: f32, h: f32) -> Rect {
        Rect::new(self.x, self.y, w, h)
    }

    /// A `w`×`h` rectangle centred in this one.
    #[must_use]
    pub fn center(&self, w: f32, h: f32) -> Rect {
        Rect::new(
            self.x + (self.w - w) / 2.0,
            self.y + (self.h - h) / 2.0,
            w,
            h,
        )
    }

    /// Cuts `a` off the left and returns it; `self` keeps the rest.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "callers may cut only to skip space and ignore the piece"
    )]
    pub fn cut_left(&mut self, a: f32) -> Rect {
        let a = a.min(self.w);
        let r = Rect::new(self.x, self.y, a, self.h);
        self.x += a;
        self.w -= a;
        r
    }

    /// Cuts `a` off the right and returns it; `self` keeps the rest.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "callers may cut only to skip space and ignore the piece"
    )]
    pub fn cut_right(&mut self, a: f32) -> Rect {
        let a = a.min(self.w);
        self.w -= a;
        Rect::new(self.right(), self.y, a, self.h)
    }

    /// Cuts `a` off the top and returns it; `self` keeps the rest.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "callers may cut only to skip space and ignore the piece"
    )]
    pub fn cut_top(&mut self, a: f32) -> Rect {
        let a = a.min(self.h);
        let r = Rect::new(self.x, self.y, self.w, a);
        self.y += a;
        self.h -= a;
        r
    }

    /// Cuts `a` off the bottom and returns it; `self` keeps the rest.
    #[expect(
        clippy::return_self_not_must_use,
        reason = "callers may cut only to skip space and ignore the piece"
    )]
    pub fn cut_bottom(&mut self, a: f32) -> Rect {
        let a = a.min(self.h);
        self.h -= a;
        Rect::new(self.x, self.bottom(), self.w, a)
    }
}

/// Straight (non-premultiplied) sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);
