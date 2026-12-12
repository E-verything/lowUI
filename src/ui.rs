use crate::anim::{Ease, Transition};
use crate::font::{FontId, Fonts, Run, TextStyle};
use crate::paint::{Brush, Filter, Shadow, fade, fade_brush, hash_brush, hash_f};
use crate::{Rect, Rgba, Theme};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use tiny_skia::Pixmap;

pub(crate) type Id = u64;

/// Handle to an image uploaded with [`Ui::add_image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageId(pub(crate) usize);

/// Pointer state of an interactive area for the current frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Response {
    /// The pointer is over the area.
    pub hovered: bool,
    /// The press started on this area and the button is still down.
    pub pressed: bool,
    /// The button was released over the area that it was pressed on.
    pub clicked: bool,
}

/// How a fill combines with what is underneath (CSS `mix-blend-mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Paint over what is underneath (CSS `normal`).
    #[default]
    Normal,
    /// Lighten what is underneath (CSS `screen`).
    Screen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Cursor {
    #[default]
    Arrow,
    Text,
    Hand,
    NotAllowed,
    Crosshair,
    Move,
    ResizeNwse,
    ResizeNesw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowCmd {
    Minimize,
    ToggleMaximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DialogKind {
    Open,
    OpenMany,
    Save,
    Folder,
    Color,
}

/// A native file or folder dialog requested with one of the `Ui::*_dialog` methods.
#[derive(Clone, Debug)]
pub(crate) struct DialogReq {
    pub key: String,
    pub kind: DialogKind,
    /// (description, extensions without dots)
    pub filter: (String, Vec<String>),
    pub default_path: String,
}

#[derive(Clone, Debug)]
pub(crate) enum Key {
    Left,
    Right,
    Home,
    End,
    Up,
    Down,
    Enter,
    Backspace,
    Delete,
    SelectAll,
    Copy,
    Cut,
    Paste(String),
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent per-frame input flags, not a state machine"
)]
pub(crate) struct Input {
    pub pointer: (f32, f32),
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub chars: Vec<char>,
    pub keys: Vec<Key>,
    pub shift: bool,
    /// Wheel scroll this frame in logical px (positive = content moves up).
    pub wheel: f32,
    /// Second click of a double-click on this press.
    pub double: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Cmd {
    Fill {
        r: Rect,
        radius: f32,
        brush: Brush,
        blend: Blend,
    },
    /// `outer` filled except inside the rounded `inner` (a mask with a hole, like `box-shadow: 0 0 0 9999px`).
    Hole {
        outer: Rect,
        inner: Rect,
        radius: f32,
        color: Rgba,
    },
    /// `dash` = (on, off) lengths in logical px; (0, 0) is a solid line.
    Stroke {
        r: Rect,
        radius: f32,
        width: f32,
        brush: Brush,
        dash: (f32, f32),
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        brush: Brush,
    },
    Text {
        x: f32,
        baseline: f32,
        style: TextStyle,
        run: Run,
    },
    Image {
        r: Rect,
        img: ImageId,
        opacity: f32,
    },
    Shadow {
        r: Rect,
        radius: f32,
        s: Shadow,
    },
    Backdrop {
        r: Rect,
        radius: f32,
        f: Filter,
    },
}

/// One draw command plus what the dirty-region diff needs to know about it.
pub(crate) struct Item {
    pub cmd: Cmd,
    pub bounds: Rect,
    pub hash: u64,
    /// Resolution divisor (1 = full); see [`Ui::set_low_res`].
    pub low: u8,
    /// See [`Ui::set_clip`].
    pub clip: Option<Rect>,
}

static WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

pub(crate) fn set_window_handle(h: isize) {
    WINDOW.store(h, std::sync::atomic::Ordering::Relaxed);
}

/// Wakes the UI thread from any thread (e.g. when background work finishes) so `view` runs again.
#[derive(Clone, Copy, Debug)]
pub struct Waker(isize);

impl Waker {
    /// Asks the window to run one more frame; safe to call from any thread.
    pub fn wake(&self) {
        crate::platform::post_wake(self.0);
    }
}

pub(crate) fn id_of(v: impl Hash) -> Id {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Immediate-mode UI: the app describes the whole window every frame; lowui repaints only what changed.
pub struct Ui {
    pub(crate) items: Vec<Item>,
    pub(crate) fonts: Fonts,
    pub(crate) images: Vec<(Pixmap, u32)>,
    pub(crate) input: Input,
    pub(crate) cursor: Cursor,
    pub(crate) wake: Option<f32>,
    pub(crate) clipboard_out: Option<String>,
    pub(crate) scale: f32,
    pub(crate) window_cmds: Vec<WindowCmd>,
    pub(crate) maximized: bool,
    /// Interactive rectangles and drag areas of the last frame, for window hit-testing.
    pub(crate) hot: Vec<Rect>,
    pub(crate) drag: Vec<Rect>,
    theme: Theme,
    size: (f32, f32),
    time: f32,
    opacity: f32,
    low_res: u8,
    clip: Option<Rect>,
    transitions: HashMap<Id, Transition>,
    pub(crate) active: Option<Id>,
    pub(crate) focus: Option<Id>,
    pub(crate) focus_claimed: bool,
    caret: usize,
    pub(crate) blink_from: f32,
    pub(crate) areas: HashMap<Id, crate::textarea::AreaState>,
    pub(crate) dialog_req: Option<DialogReq>,
    /// Chosen paths per dialog key; empty when cancelled.
    pub(crate) dialog_done: HashMap<String, Vec<String>>,
    pub(crate) dropped: Vec<String>,
}

const BLINK: f32 = 0.53;

impl Ui {
    pub(crate) fn new() -> Self {
        let mut fonts = Fonts::new();
        let ui_font = ["segoeui.ttf", "arial.ttf"]
            .iter()
            .find_map(|f| fonts.load(f))
            .expect("lowui: no system font found");
        Self {
            items: Vec::new(),
            fonts,
            images: Vec::new(),
            input: Input::default(),
            cursor: Cursor::Arrow,
            wake: None,
            clipboard_out: None,
            scale: 1.0,
            window_cmds: Vec::new(),
            maximized: false,
            hot: Vec::new(),
            drag: Vec::new(),
            theme: Theme {
                font: ui_font,
                ..Theme::default()
            },
            size: (0.0, 0.0),
            time: 0.0,
            opacity: 1.0,
            low_res: 1,
            clip: None,
            transitions: HashMap::new(),
            active: None,
            focus: None,
            focus_claimed: false,
            caret: 0,
            blink_from: 0.0,
            areas: HashMap::new(),
            dialog_req: None,
            dialog_done: HashMap::new(),
            dropped: Vec::new(),
        }
    }

    pub(crate) fn begin_frame(&mut self, size: (f32, f32), scale: f32, time: f32) {
        self.items.clear();
        self.hot.clear();
        self.drag.clear();
        self.size = size;
        self.scale = scale;
        self.time = time;
        self.opacity = 1.0;
        self.low_res = 1;
        self.clip = None;
        self.cursor = Cursor::Arrow;
        self.wake = None;
        self.focus_claimed = false;
    }

    pub(crate) fn end_frame(&mut self) {
        if self.input.released {
            self.active = None;
        }
        if self.input.pressed && !self.focus_claimed {
            self.focus = None;
        }
        let i = &mut self.input;
        i.pressed = false;
        i.released = false;
        i.chars.clear();
        i.keys.clear();
        i.wheel = 0.0;
        i.double = false;
    }

    /// The window's client area in logical pixels.
    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.0, self.size.1)
    }

    /// Physical pixels per logical pixel (1.25 at 125% display scaling).
    #[must_use]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The theme the built-in widgets use.
    #[must_use]
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// Replaces the theme for this and later frames.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Seconds since the window opened; use it to drive animations.
    #[must_use]
    pub fn time(&self) -> f32 {
        self.time
    }

    /// Pointer position in logical px; (-1, -1) when the pointer is outside the window.
    #[must_use]
    pub fn pointer(&self) -> (f32, f32) {
        self.input.pointer
    }

    /// A handle background threads can use to trigger a frame.
    pub fn waker(&self) -> Waker {
        Waker(WINDOW.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Asks for another frame as soon as possible (animation). Without it lowui sleeps until input.
    pub fn request_frame(&mut self) {
        self.wake_in(0.0);
    }

    /// Asks for another frame after `secs`.
    pub fn wake_in(&mut self, secs: f32) {
        self.wake = Some(self.wake.map_or(secs, |w| w.min(secs)));
    }

    /// Draws following commands at 1/`divisor` resolution and scales them up (for very blurry layers
    /// such as soft background glows: same look, a fraction of the CPU). Only commands drawn before any
    /// full-resolution command in the frame are affected; call with 1 to return to normal.
    pub fn set_low_res(&mut self, divisor: u8) {
        self.low_res = divisor.max(1);
    }

    /// Limits fills, strokes, circles and text drawn after this call to `r` (snapped to device pixels, like CSS `overflow` clipping); `None` lifts it.
    pub fn set_clip(&mut self, r: Option<Rect>) {
        self.clip = r;
    }

    /// The current [`Ui::set_opacity`] value, to restore after a nested change.
    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Multiplies the alpha of everything drawn after this call (until the next call or frame end).
    pub fn set_opacity(&mut self, opacity: f32) {
        self.opacity = opacity.clamp(0.0, 1.0);
    }

    /// Animates towards `target` whenever it changes, like a CSS transition; returns the current value.
    pub fn transition(&mut self, key: impl Hash, target: f32, secs: f32, ease: Ease) -> f32 {
        let id = id_of(("transition", key));
        let now = self.time;
        let t = self.transitions.entry(id).or_insert(Transition {
            from: target,
            to: target,
            start: now - secs,
            secs,
            ease,
        });
        #[expect(
            clippy::float_cmp,
            reason = "exact change detection: any new target restarts the transition"
        )]
        let retarget = t.to != target;
        if retarget {
            let current = t.value(now);
            *t = Transition {
                from: current,
                to: target,
                start: now,
                secs,
                ease,
            };
        }
        let v = t.value(now);
        if t.running(now) {
            self.request_frame();
        }
        v
    }

    /// Text stroke weight curve: 1.0 = exact coverage; ~1.3–1.6 matches browsers' heavier grayscale text.
    pub fn set_text_weight_boost(&mut self, k: f32) {
        self.fonts.set_weight_boost(k);
    }

    /// Loads a font from the system font folder by file name (e.g. "seguisb.ttf") or full path.
    pub fn font(&mut self, file: &str) -> Option<FontId> {
        self.fonts.load(file)
    }

    /// (ascent, descent) in logical px, rounded in physical pixels the way browsers lay out lines.
    #[must_use]
    pub fn font_metrics(&self, font: FontId, size: f32) -> (f32, f32) {
        let (a, d) = self.fonts.metrics(font);
        let px = size * self.scale;
        ((a * px).round() / self.scale, (d * px).round() / self.scale)
    }

    /// CSS `line-height: normal` in logical px: ascent + descent + line gap, each rounded in physical pixels like Chromium.
    #[must_use]
    pub fn normal_line_height(&self, font: FontId, size: f32) -> f32 {
        let (a, d) = self.font_metrics(font, size);
        a + d + (self.fonts.line_gap(font) * size * self.scale).round() / self.scale
    }

    /// Width of `text` in logical px when drawn with `style`.
    pub fn measure(&mut self, text: &str, style: &TextStyle) -> f32 {
        self.fonts
            .shape(style.font, text, style.size, style.tracking)
            .width_em
            * style.size
    }

    /// Uploads straight RGBA8 pixels; keep the returned id and reuse it every frame.
    pub fn add_image(&mut self, w: u32, h: u32, rgba: &[u8]) -> ImageId {
        self.images.push((Self::to_pixmap(w, h, rgba), 0));
        ImageId(self.images.len() - 1)
    }

    /// Replaces an image's pixels (e.g. re-rendered for a new display scale).
    pub fn replace_image(&mut self, id: ImageId, w: u32, h: u32, rgba: &[u8]) {
        let r#gen = self.images[id.0].1 + 1;
        self.images[id.0] = (Self::to_pixmap(w, h, rgba), r#gen);
    }

    /// Pixel size (width, height) of a loaded image.
    ///
    /// # Panics
    ///
    /// Panics if `id` was not returned by this `Ui`.
    #[must_use]
    pub fn image_size(&self, id: ImageId) -> (u32, u32) {
        let p = &self.images[id.0].0;
        (p.width(), p.height())
    }

    fn to_pixmap(w: u32, h: u32, rgba: &[u8]) -> Pixmap {
        let mut p = Pixmap::new(w, h).expect("lowui: image size must be non-zero");
        for (d, s) in p.data_mut().chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
            let a = s[3] as u16;
            d[0] = ((s[2] as u16 * a + 127) / 255) as u8;
            d[1] = ((s[1] as u16 * a + 127) / 255) as u8;
            d[2] = ((s[0] as u16 * a + 127) / 255) as u8;
            d[3] = s[3];
        }
        p
    }

    fn push(&mut self, cmd: Cmd) {
        let mut h = DefaultHasher::new();
        let bounds = match &cmd {
            Cmd::Fill {
                r,
                radius,
                brush,
                blend,
            } => {
                0u8.hash(&mut h);
                hash_f(&mut h, &[r.x, r.y, r.w, r.h, *radius]);
                hash_brush(&mut h, brush);
                blend.hash(&mut h);
                r.expand(1.0)
            }
            Cmd::Hole {
                outer,
                inner,
                radius,
                color,
            } => {
                7u8.hash(&mut h);
                hash_f(
                    &mut h,
                    &[
                        outer.x, outer.y, outer.w, outer.h, inner.x, inner.y, inner.w, inner.h,
                        *radius,
                    ],
                );
                color.hash(&mut h);
                outer.expand(1.0)
            }
            Cmd::Stroke {
                r,
                radius,
                width,
                brush,
                dash,
            } => {
                1u8.hash(&mut h);
                hash_f(
                    &mut h,
                    &[r.x, r.y, r.w, r.h, *radius, *width, dash.0, dash.1],
                );
                hash_brush(&mut h, brush);
                r.expand(width + 1.0)
            }
            Cmd::Circle { cx, cy, r, brush } => {
                2u8.hash(&mut h);
                hash_f(&mut h, &[*cx, *cy, *r]);
                hash_brush(&mut h, brush);
                Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r).expand(1.0)
            }
            Cmd::Text {
                x,
                baseline,
                style,
                run,
            } => {
                3u8.hash(&mut h);
                hash_f(&mut h, &[*x, *baseline, style.size, style.tracking]);
                style.font.hash(&mut h);
                style.color.hash(&mut h);
                for (g, p) in &run.glyphs {
                    g.hash(&mut h);
                    hash_f(&mut h, &[*p]);
                }
                Rect::new(
                    *x,
                    baseline - style.size * 1.2,
                    run.width_em * style.size,
                    style.size * 1.6,
                )
                .expand(2.0)
            }
            Cmd::Image { r, img, opacity } => {
                4u8.hash(&mut h);
                hash_f(&mut h, &[r.x, r.y, r.w, r.h, *opacity]);
                img.hash(&mut h);
                self.images[img.0].1.hash(&mut h);
                r.expand(1.0)
            }
            Cmd::Shadow { r, radius, s } => {
                5u8.hash(&mut h);
                hash_f(
                    &mut h,
                    &[r.x, r.y, r.w, r.h, *radius, s.dx, s.dy, s.blur, s.spread],
                );
                s.color.hash(&mut h);
                s.inset.hash(&mut h);
                if s.inset {
                    r.expand(1.0)
                } else {
                    Rect::new(r.x + s.dx, r.y + s.dy, r.w, r.h)
                        .expand(s.spread + s.blur * 1.5 + 2.0)
                        .union(r)
                }
            }
            Cmd::Backdrop { r, radius, f } => {
                6u8.hash(&mut h);
                hash_f(
                    &mut h,
                    &[
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        *radius,
                        f.saturate,
                        f.brightness,
                        f.contrast,
                    ],
                );
                r.expand(1.0)
            }
        };
        self.low_res.hash(&mut h);
        let mut bounds = bounds;
        if let Some(c) = self.clip {
            match bounds.intersect(&c.expand(1.0)) {
                Some(b) => bounds = b,
                None => return,
            }
            hash_f(&mut h, &[c.x, c.y, c.w, c.h]);
        }
        self.items.push(Item {
            cmd,
            bounds,
            hash: h.finish(),
            low: self.low_res,
            clip: self.clip,
        });
    }

    /// Fills a rounded rectangle with corner `radius`.
    pub fn fill(&mut self, r: Rect, radius: f32, brush: impl Into<Brush>) {
        self.fill_blend(r, radius, brush, Blend::Normal);
    }

    /// Like [`Ui::fill`], combined with what is underneath using `blend`.
    pub fn fill_blend(&mut self, r: Rect, radius: f32, brush: impl Into<Brush>, blend: Blend) {
        let brush = fade_brush(brush.into(), self.opacity);
        self.push(Cmd::Fill {
            r,
            radius,
            brush,
            blend,
        });
    }

    /// Draws the outline of a rounded rectangle, `width` logical px thick.
    pub fn stroke(&mut self, r: Rect, radius: f32, width: f32, brush: impl Into<Brush>) {
        let brush = fade_brush(brush.into(), self.opacity);
        self.push(Cmd::Stroke {
            r,
            radius,
            width,
            brush,
            dash: (0.0, 0.0),
        });
    }

    /// CSS `border`: a line of `width` drawn just inside the box edge.
    pub fn border(&mut self, r: Rect, radius: f32, width: f32, color: Rgba) {
        let h = width / 2.0;
        self.stroke(r.shrink(h), (radius - h).max(0.0), width, color);
    }

    /// Fills `outer` except the rounded rectangle `inner` (crop masks).
    pub fn fill_hole(&mut self, outer: Rect, inner: Rect, radius: f32, color: Rgba) {
        let color = fade(color, self.opacity);
        self.push(Cmd::Hole {
            outer,
            inner,
            radius,
            color,
        });
    }

    /// CSS `border-style: dashed`: like [`Ui::border`] with `on`/`off` dash lengths in logical px.
    pub fn border_dashed(
        &mut self,
        r: Rect,
        radius: f32,
        width: f32,
        color: Rgba,
        on: f32,
        off: f32,
    ) {
        let h = width / 2.0;
        let brush = fade_brush(color.into(), self.opacity);
        self.push(Cmd::Stroke {
            r: r.shrink(h),
            radius: (radius - h).max(0.0),
            width,
            brush,
            dash: (on, off),
        });
    }

    /// Fills a circle centred at (`cx`, `cy`) with radius `r`.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, brush: impl Into<Brush>) {
        let brush = fade_brush(brush.into(), self.opacity);
        self.push(Cmd::Circle { cx, cy, r, brush });
    }

    /// Draws a CSS-style box shadow for the rounded rectangle `r`.
    pub fn shadow(&mut self, r: Rect, radius: f32, s: Shadow) {
        let s = Shadow {
            color: fade(s.color, self.opacity),
            ..s
        };
        self.push(Cmd::Shadow { r, radius, s });
    }

    /// Recolours what is already drawn under `r` (CSS `backdrop-filter` colour functions).
    pub fn backdrop(&mut self, r: Rect, radius: f32, f: Filter) {
        self.push(Cmd::Backdrop { r, radius, f });
    }

    /// Draws `img` stretched to exactly `r`.
    pub fn image_at(&mut self, r: Rect, img: ImageId) {
        let opacity = self.opacity;
        self.push(Cmd::Image { r, img, opacity });
    }

    /// Draws `img` scaled to fit inside `r` and returns where it landed.
    pub fn image(&mut self, r: Rect, img: ImageId) -> Rect {
        let (iw, ih) = self.image_size(img);
        let s = (r.w / iw as f32).min(r.h / ih as f32).max(0.0);
        let shown = r.center(iw as f32 * s, ih as f32 * s);
        self.image_at(shown, img);
        shown
    }

    /// Draws one line of text with its baseline at `baseline`; returns its width.
    pub fn text(&mut self, x: f32, baseline: f32, text: &str, style: &TextStyle) -> f32 {
        let run = self
            .fonts
            .shape(style.font, text, style.size, style.tracking);
        let w = run.width_em * style.size;
        let style = TextStyle {
            color: fade(style.color, self.opacity),
            ..*style
        };
        self.push(Cmd::Text {
            x,
            baseline,
            style,
            run,
        });
        w
    }

    /// Baseline that centres one line of `style` text vertically in a box of height `h` at `y` (CSS line box).
    #[must_use]
    pub fn baseline_in(&self, y: f32, h: f32, style: &TextStyle) -> f32 {
        let (a, d) = self.font_metrics(style.font, style.size);
        y + (h - (a + d)) / 2.0 + a
    }

    /// One line of text centred horizontally and vertically in `r`.
    pub fn text_centered(&mut self, r: Rect, text: &str, style: &TextStyle) {
        let w = self.measure(text, style);
        let base = self.baseline_in(r.y, r.h, style);
        self.text(r.x + (r.w - w) / 2.0, base, text, style);
    }

    /// Splits `text` into lines no wider than `max_w`, breaking at spaces like CSS `white-space: normal`.
    pub fn wrap(&mut self, text: &str, style: &TextStyle, max_w: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split(' ') {
            // Like Chromium, a hyphen between letters is also a break opportunity ("re-|encoding").
            let chars: Vec<(usize, char)> = word.char_indices().collect();
            let mut parts = Vec::new();
            let mut start = 0;
            for k in 1..chars.len().saturating_sub(1) {
                if chars[k].1 == '-'
                    && chars[k - 1].1.is_alphanumeric()
                    && chars[k + 1].1.is_alphanumeric()
                {
                    parts.push(&word[start..chars[k + 1].0]);
                    start = chars[k + 1].0;
                }
            }
            parts.push(&word[start..]);
            for (j, part) in parts.into_iter().enumerate() {
                let sep = if line.is_empty() || j > 0 { "" } else { " " };
                let candidate = format!("{line}{sep}{part}");
                if !line.is_empty() && self.measure(&candidate, style) > max_w + 0.01 {
                    lines.push(std::mem::take(&mut line));
                    part.clone_into(&mut line);
                } else {
                    line = candidate;
                }
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// Marks `r` as a window drag handle (title bar); interactive widgets on top still get clicks.
    pub fn drag_area(&mut self, r: Rect) {
        self.drag.push(r);
    }

    /// Minimizes the window after this frame.
    pub fn minimize_window(&mut self) {
        self.window_cmds.push(WindowCmd::Minimize);
    }

    /// Maximizes the window, or restores it if already maximized, after this frame.
    pub fn toggle_maximize_window(&mut self) {
        self.window_cmds.push(WindowCmd::ToggleMaximize);
    }

    /// Closes the window after this frame, which ends [`crate::run`].
    pub fn close_window(&mut self) {
        self.window_cmds.push(WindowCmd::Close);
    }

    /// Shows the hand cursor while the pointer is over the current frame's hovered widget (CSS `cursor: pointer`).
    pub fn cursor_pointer(&mut self) {
        self.cursor = Cursor::Hand;
    }

    /// Puts `text` on the system clipboard once this frame ends.
    pub fn set_clipboard(&mut self, text: &str) {
        self.clipboard_out = Some(text.to_owned());
    }

    /// CSS `cursor: crosshair`.
    pub fn cursor_crosshair(&mut self) {
        self.cursor = Cursor::Crosshair;
    }

    /// CSS `cursor: move`.
    pub fn cursor_move(&mut self) {
        self.cursor = Cursor::Move;
    }

    /// CSS `nwse-resize` (`true`) or `nesw-resize` (`false`).
    pub fn cursor_resize(&mut self, nwse: bool) {
        self.cursor = if nwse {
            Cursor::ResizeNwse
        } else {
            Cursor::ResizeNesw
        };
    }

    /// CSS `cursor: not-allowed` over the current frame's hovered widget.
    pub fn cursor_not_allowed(&mut self) {
        self.cursor = Cursor::NotAllowed;
    }

    /// Shows the system "Open" dialog once this frame is on screen; collect the choice with [`Ui::take_dialog`].
    pub fn open_file_dialog(&mut self, key: &str, filter_name: &str, extensions: &[&str]) {
        self.request_dialog(key, DialogKind::Open, filter_name, extensions, "");
    }

    /// "Open" dialog that allows several files; collect them with [`Ui::take_dialog_paths`].
    pub fn open_files_dialog(&mut self, key: &str, filter_name: &str, extensions: &[&str]) {
        self.request_dialog(key, DialogKind::OpenMany, filter_name, extensions, "");
    }

    /// The system folder picker; collect the choice with [`Ui::take_dialog`].
    pub fn folder_dialog(&mut self, key: &str) {
        self.request_dialog(key, DialogKind::Folder, "", &[], "");
    }

    /// The system colour picker starting at `initial` ("#rrggbb"); [`Ui::take_dialog`] yields the chosen "#rrggbb".
    pub fn color_dialog(&mut self, key: &str, initial: &str) {
        self.request_dialog(key, DialogKind::Color, "", &[], initial);
    }

    /// Shows the system "Save As" dialog prefilled with `default_path`; collect the choice with [`Ui::take_dialog`].
    pub fn save_file_dialog(
        &mut self,
        key: &str,
        filter_name: &str,
        extensions: &[&str],
        default_path: &str,
    ) {
        self.request_dialog(key, DialogKind::Save, filter_name, extensions, default_path);
    }

    fn request_dialog(
        &mut self,
        key: &str,
        kind: DialogKind,
        filter_name: &str,
        extensions: &[&str],
        default_path: &str,
    ) {
        let filter = (
            filter_name.to_owned(),
            extensions
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
        );
        self.dialog_req = Some(DialogReq {
            key: key.to_owned(),
            kind,
            filter,
            default_path: default_path.to_owned(),
        });
    }

    /// `Some(Some(path))` once the dialog for `key` was confirmed, `Some(None)` if it was cancelled, `None` while nothing is pending.
    pub fn take_dialog(&mut self, key: &str) -> Option<Option<String>> {
        self.dialog_done
            .remove(key)
            .map(|paths| paths.into_iter().next())
    }

    /// Like [`Ui::take_dialog`] for multi-select dialogs; an empty list means cancelled.
    pub fn take_dialog_paths(&mut self, key: &str) -> Option<Vec<String>> {
        self.dialog_done.remove(key)
    }

    /// Files dropped onto the window since the last call (Explorer drag and drop).
    pub fn take_dropped_files(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    /// Wheel movement this frame in logical px (positive = content moves up); 0 once a widget took it.
    #[must_use]
    pub fn wheel(&self) -> f32 {
        self.input.wheel
    }

    /// Marks this frame's wheel movement as used so outer scroll areas ignore it.
    pub fn consume_wheel(&mut self) {
        self.input.wheel = 0.0;
    }

    /// Whether the window is currently maximized.
    #[must_use]
    pub fn is_maximized(&self) -> bool {
        self.maximized
    }

    /// Pointer interaction for an arbitrary area; `key` must be unique among interactive areas.
    pub fn interact(&mut self, key: impl Hash, r: Rect) -> Response {
        let id = id_of(("area", key));
        self.interact_id(id, r)
    }

    pub(crate) fn interact_id(&mut self, id: Id, r: Rect) -> Response {
        self.hot.push(r);
        let hovered = r.contains(self.input.pointer);
        if hovered && self.input.pressed {
            self.active = Some(id);
        }
        let clicked = self.input.released && self.active == Some(id) && hovered;
        Response {
            hovered,
            pressed: self.active == Some(id) && self.input.down,
            clicked,
        }
    }

    /// Draws one line of text vertically centred in `r`, in the theme's dim text colour.
    pub fn label(&mut self, r: Rect, text: &str) {
        let t = self.theme;
        let style = TextStyle::new(t.font, t.font_size, t.text_dim);
        let base = self.baseline_in(r.y, r.h, &style);
        self.text(r.x, base, text, &style);
    }

    /// Glass card: translucent fill plus a hairline border.
    pub fn panel(&mut self, r: Rect) {
        let t = self.theme;
        self.fill(r, t.panel_radius, t.glass);
        self.border(r, t.panel_radius, 1.0, t.glass_border);
    }

    /// A themed push button; check `clicked` on the result. Buttons are identified by their text.
    pub fn button(&mut self, r: Rect, text: &str) -> Response {
        let resp = self.interact_id(id_of(("button", text)), r);
        let t = self.theme;
        self.fill(
            r,
            t.radius,
            if resp.hovered {
                t.accent_hover
            } else {
                t.accent
            },
        );
        self.text_centered(r, text, &TextStyle::new(t.font, t.font_size, t.text));
        resp
    }

    /// Sidebar entry: transparent until hovered or selected.
    pub fn nav_item(&mut self, r: Rect, text: &str, selected: bool) -> Response {
        let resp = self.interact_id(id_of(("nav", text)), r);
        let t = self.theme;
        if selected {
            self.fill(r, t.radius, t.selected);
        } else if resp.hovered {
            self.fill(r, t.radius, t.hover);
        }
        let style = TextStyle::new(t.font, t.font_size, t.text_dim);
        let base = self.baseline_in(r.y, r.h, &style);
        self.text(r.x + 16.0, base, text, &style);
        resp
    }

    /// Horizontal 0..=1 slider; returns true when the value changed this frame.
    pub fn slider(&mut self, r: Rect, value: &mut f32) -> bool {
        let id = id_of(("slider", r.x.to_bits(), r.y.to_bits()));
        let resp = self.interact_id(id, r.expand(12.0));
        let mut changed = false;
        if self.active == Some(id) && (self.input.down || self.input.released) {
            let v = ((self.input.pointer.0 - r.x) / r.w).clamp(0.0, 1.0);
            #[expect(
                clippy::float_cmp,
                reason = "reports any change of the stored value, however small"
            )]
            let differs = v != *value;
            changed = differs;
            *value = v;
        }
        let t = self.theme;
        let track_r = r.h / 2.0;
        self.fill(r, track_r, t.track);
        self.fill(
            r.with_size((r.w * *value).max(r.h), r.h),
            track_r,
            t.accent_hover,
        );
        let knob = if resp.hovered || self.active == Some(id) {
            12.0
        } else {
            11.0
        };
        self.circle(r.x + r.w * *value, r.y + r.h / 2.0, knob, t.text);
        changed
    }

    /// Single-line text field; `key` must be unique per field. Returns true when the text changed.
    pub fn text_input(&mut self, r: Rect, key: &str, text: &mut String, placeholder: &str) -> bool {
        let t = self.theme;
        let focused = self.focus == Some(id_of(("input", key)));
        self.fill(r, t.radius - 2.0, t.field);
        self.border(
            r,
            t.radius - 2.0,
            1.0,
            if focused {
                t.accent_hover
            } else {
                t.glass_border
            },
        );
        let s = FieldStyle {
            text: TextStyle::new(t.font, t.font_size, t.text),
            placeholder: t.placeholder,
            pad_left: 12.0,
            caret_w: 2.0,
            placeholder_on_focus: false,
        };
        self.text_field(r, key, text, placeholder, &s).changed
    }

    /// Whether the [`Ui::text_field`] with `key` has keyboard focus (to style its box before drawing it).
    #[must_use]
    pub fn has_focus(&self, key: &str) -> bool {
        self.focus == Some(id_of(("input", key)))
    }

    /// Text and caret of a single-line field inside `r` (the caller paints the box, so any look is possible).
    pub fn text_field(
        &mut self,
        r: Rect,
        key: &str,
        text: &mut String,
        placeholder: &str,
        s: &FieldStyle,
    ) -> FieldResponse {
        let id = id_of(("input", key));
        let resp = self.interact_id(id, r);
        if resp.hovered {
            self.cursor = Cursor::Text;
        }
        if resp.hovered && self.input.pressed {
            self.focus = Some(id);
            self.focus_claimed = true;
            self.caret = text.chars().count();
            self.blink_from = self.time;
        }
        let focused = self.focus == Some(id);
        let mut changed = false;
        if focused {
            let mut chars: Vec<char> = text.chars().collect();
            let mut caret = self.caret.min(chars.len());
            let before = caret;
            for &c in &self.input.chars {
                chars.insert(caret, c);
                caret += 1;
                changed = true;
            }
            for k in self.input.keys.clone() {
                match k {
                    Key::Left => caret = caret.saturating_sub(1),
                    Key::Right => caret = (caret + 1).min(chars.len()),
                    Key::Home => caret = 0,
                    Key::End => caret = chars.len(),
                    Key::Backspace if caret > 0 => {
                        caret -= 1;
                        chars.remove(caret);
                        changed = true;
                    }
                    Key::Delete if caret < chars.len() => {
                        chars.remove(caret);
                        changed = true;
                    }
                    Key::Copy | Key::Cut => self.clipboard_out = Some(chars.iter().collect()),
                    Key::Paste(s) => {
                        for c in s.chars().filter(|c| !c.is_control()) {
                            chars.insert(caret, c);
                            caret += 1;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            if changed || caret != before {
                self.blink_from = self.time;
            }
            if changed {
                *text = chars.iter().collect();
            }
            self.caret = caret;
        }

        let style = s.text;
        let (tx, base) = (r.x + s.pad_left, self.baseline_in(r.y, r.h, &style));
        if text.is_empty() && (!focused || s.placeholder_on_focus) {
            self.text(tx, base, placeholder, &style.color(s.placeholder));
        } else {
            self.text(tx, base, text, &style);
        }
        if focused {
            let since = self.time - self.blink_from;
            if (since / BLINK) as u32 % 2 == 0 {
                let head: String = text.chars().take(self.caret).collect();
                let cx = tx + self.measure(&head, &style);
                let (a, d) = self.font_metrics(style.font, style.size);
                self.fill(Rect::new(cx, base - a, s.caret_w, a + d), 0.0, style.color);
            }
            self.wake_in(BLINK - since % BLINK);
        }
        FieldResponse {
            changed,
            focused,
            hovered: resp.hovered,
        }
    }
}

/// Look of a [`Ui::text_field`].
#[derive(Clone, Copy, Debug)]
pub struct FieldStyle {
    /// Font, size and colour of the text.
    pub text: TextStyle,
    /// Placeholder text colour.
    pub placeholder: Rgba,
    /// Text inset from the field's left edge (CSS padding-left + border).
    pub pad_left: f32,
    /// Caret width in logical px.
    pub caret_w: f32,
    /// Browsers keep the placeholder visible while an empty field has focus.
    pub placeholder_on_focus: bool,
}

/// State of a text field for the current frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct FieldResponse {
    /// The text was edited this frame.
    pub changed: bool,
    /// The field has keyboard focus.
    pub focused: bool,
    /// The pointer is over the field.
    pub hovered: bool,
}
