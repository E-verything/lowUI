//! Multi-line text editor matching a browser `<textarea>`: soft wrap, caret, selection, clipboard, scrolling.
use crate::font::TextStyle;
use crate::ui::{Cursor, Id, Key, Ui, id_of};
use crate::{Rect, Rgba};

/// Look of a [`Ui::text_area`]; background and border are the caller's (draw them under it).
#[derive(Clone, Copy, Debug)]
pub struct TextAreaStyle {
    /// Font, size and colour of the text.
    pub text: TextStyle,
    /// CSS `line-height` in px.
    pub line_height: f32,
    /// Inner padding on every side in logical px.
    pub padding: f32,
    /// Placeholder text colour.
    pub placeholder: Rgba,
    /// Selection highlight colour.
    pub selection: Rgba,
    /// `::-webkit-scrollbar` width; the thumb fills it.
    pub scrollbar_w: f32,
    /// Scrollbar thumb colour.
    pub thumb: Rgba,
    /// Scrollbar thumb colour while hovered.
    pub thumb_hover: Rgba,
    /// Scrollbar thumb corner radius in logical px.
    pub thumb_radius: f32,
}

/// Per-editor state kept between frames.
#[derive(Default)]
pub(crate) struct AreaState {
    scroll: f32,
    /// Byte offsets; the selection is anchor..caret in either order.
    caret: usize,
    anchor: usize,
    /// Caret drawn at the end of the previous visual line when it sits on a soft wrap (after End or a click past the line end).
    upstream: bool,
    /// x kept across Up/Down so the caret returns to its column after short lines.
    goal_x: Option<f32>,
    /// Pointer offset inside the thumb while it is dragged.
    thumb_grab: Option<f32>,
    layout_key: u64,
    /// Visual lines as byte ranges; the end excludes the '\n' and includes trailing spaces (they hang, as in CSS).
    lines: Vec<(usize, usize)>,
    overflow: bool,
}

const BLINK: f32 = 0.53;
/// Chromium pages by max(87.5% of the box, box - 40px) on a track click.
const PAGE_FRACTION: f32 = 0.875;
const PAGE_OVERLAP: f32 = 40.0;

fn prev_boundary(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(b, _)| b)
}

fn next_boundary(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word (or run of spaces, or single symbol) around byte `i`, for double-click.
fn word_at(s: &str, i: usize) -> (usize, usize) {
    let Some(c) = s[i..].chars().next().or_else(|| s[..i].chars().next_back()) else {
        return (i, i);
    };
    let class = |x: char| {
        if is_word(x) {
            0
        } else if x == ' ' {
            1
        } else {
            2
        }
    };
    let k = class(c);
    if k == 2 || c == '\n' {
        return if s[i..].starts_with(c) {
            (i, i + c.len_utf8())
        } else {
            (i - c.len_utf8(), i)
        };
    }
    let start = s[..i]
        .char_indices()
        .rev()
        .take_while(|(_, x)| class(*x) == k && *x != '\n')
        .last()
        .map_or(i, |(b, _)| b);
    let end = s[i..]
        .char_indices()
        .find(|(_, x)| class(*x) != k || *x == '\n')
        .map_or(s.len(), |(b, _)| i + b);
    (start, end)
}

impl Ui {
    /// Breaks `text` into visual lines no wider than `max_w`: at spaces and after hyphens, inside a word only when it alone overflows (`overflow-wrap: break-word`).
    fn layout_lines(&self, text: &str, style: &TextStyle, max_w: f32) -> Vec<(usize, usize)> {
        let mut lines = Vec::new();
        let mut base = 0;
        for para in text.split('\n') {
            let stops: Vec<f32> = self
                .fonts
                .char_stops(style.font, para, style.size, style.tracking)
                .into_iter()
                .map(|x| x * style.size)
                .collect();
            let idx: Vec<usize> = para
                .char_indices()
                .map(|(b, _)| b)
                .chain(std::iter::once(para.len()))
                .collect();
            let chars: Vec<char> = para.chars().collect();
            let (mut start, mut brk) = (0usize, None::<usize>);
            for (i, &c) in chars.iter().enumerate() {
                if c == ' ' {
                    brk = Some(i + 1);
                    continue;
                }
                if i > start && stops[i + 1] - stops[start] > max_w + 0.01 {
                    let at = brk.filter(|&b| b > start).unwrap_or(i);
                    lines.push((base + idx[start], base + idx[at]));
                    start = at;
                    brk = None;
                }
                if c == '-' {
                    brk = Some(i + 1);
                }
            }
            lines.push((base + idx[start], base + para.len()));
            base += para.len() + 1;
        }
        lines
    }

    fn line_of(lines: &[(usize, usize)], pos: usize, upstream: bool) -> usize {
        let i = lines.partition_point(|l| l.0 <= pos).saturating_sub(1);
        if upstream && i > 0 && lines[i].0 == pos && lines[i - 1].1 == pos {
            i - 1
        } else {
            i
        }
    }

    /// Byte offset nearest to `x` on visual line `li`; the flag is true when that is the end of a soft-wrapped line.
    fn hit_line(
        &self,
        text: &str,
        lines: &[(usize, usize)],
        li: usize,
        x: f32,
        style: &TextStyle,
    ) -> (usize, bool) {
        let (s, e) = lines[li];
        let seg = &text[s..e];
        let stops = self
            .fonts
            .char_stops(style.font, seg, style.size, style.tracking);
        let idx: Vec<usize> = seg
            .char_indices()
            .map(|(b, _)| b)
            .chain(std::iter::once(seg.len()))
            .collect();
        let j = stops
            .iter()
            .enumerate()
            .min_by(|a, b| {
                (a.1 * style.size - x)
                    .abs()
                    .total_cmp(&(b.1 * style.size - x).abs())
            })
            .map_or(0, |(j, _)| j);
        let soft = li + 1 < lines.len() && lines[li + 1].0 == e;
        (s + idx[j], soft && j + 1 == stops.len())
    }

    /// Multi-line editable text in `r` (the padding box); `key` must be unique per editor. Returns true when the text changed.
    pub fn text_area(
        &mut self,
        r: Rect,
        key: &str,
        text: &mut String,
        placeholder: &str,
        s: &TextAreaStyle,
    ) -> bool {
        let id: Id = id_of(("textarea", key));
        let mut st = self.areas.remove(&id).unwrap_or_default();
        let changed = self.text_area_inner(id, &mut st, r, text, placeholder, s);
        self.areas.insert(id, st);
        changed
    }

    fn relayout(&self, st: &mut AreaState, r: Rect, text: &str, s: &TextAreaStyle) {
        let key = id_of((
            text,
            r.w.to_bits(),
            r.h.to_bits(),
            s.text.font,
            s.text.size.to_bits(),
            s.text.tracking.to_bits(),
            s.line_height.to_bits(),
            s.padding.to_bits(),
        ));
        if key == st.layout_key {
            return;
        }
        // Like the browser: lay out without a scrollbar, and again narrower if the text then overflows.
        let full = r.w - 2.0 * s.padding;
        st.lines = self.layout_lines(text, &s.text, full);
        st.overflow = st.lines.len() as f32 * s.line_height + 2.0 * s.padding > r.h;
        if st.overflow {
            st.lines = self.layout_lines(text, &s.text, full - s.scrollbar_w);
        }
        st.layout_key = key;
    }

    fn text_area_inner(
        &mut self,
        id: Id,
        st: &mut AreaState,
        r: Rect,
        text: &mut String,
        placeholder: &str,
        s: &TextAreaStyle,
    ) -> bool {
        let lh = s.line_height;
        let pad = s.padding;
        st.caret = st.caret.min(text.len());
        st.anchor = st.anchor.min(text.len());
        self.relayout(st, r, text, s);
        let max_scroll = |st: &AreaState| (st.lines.len() as f32 * lh + 2.0 * pad - r.h).max(0.0);
        let track = Rect::new(r.right() - s.scrollbar_w, r.y, s.scrollbar_w, r.h);
        let thumb_of = |st: &AreaState| {
            let total = st.lines.len() as f32 * lh + 2.0 * pad;
            let th = (r.h * r.h / total).max(s.scrollbar_w).min(r.h);
            let ms = max_scroll(st);
            let ty = if ms > 0.0 {
                st.scroll / ms * (r.h - th)
            } else {
                0.0
            };
            Rect::new(track.x, r.y + ty, track.w, th)
        };

        let resp = self.interact_id(id, r);
        let p = self.input.pointer;
        let on_bar = st.overflow && track.contains(p);
        if resp.hovered && !on_bar {
            self.cursor = Cursor::Text;
        }
        let mut moved = false;
        let mut changed = false;
        let to_content = |st: &AreaState, py: f32| ((py - r.y - pad + st.scroll) / lh).floor();

        // Mouse.
        if resp.hovered && self.input.pressed {
            self.focus = Some(id);
            self.focus_claimed = true;
            self.blink_from = self.time();
            st.goal_x = None;
            if on_bar {
                let thumb = thumb_of(st);
                if thumb.contains(p) {
                    st.thumb_grab = Some(p.1 - thumb.y);
                } else {
                    let page = (r.h * PAGE_FRACTION).max(r.h - PAGE_OVERLAP);
                    st.scroll += if p.1 < thumb.y { -page } else { page };
                }
            } else {
                st.thumb_grab = None;
                let li = (to_content(st, p.1).max(0.0) as usize).min(st.lines.len() - 1);
                let (pos, up) = self.hit_line(text, &st.lines, li, p.0 - r.x - pad, &s.text);
                if self.input.double {
                    let (a, b) = word_at(text, pos);
                    st.anchor = a;
                    st.caret = b;
                    st.upstream = false;
                } else {
                    st.caret = pos;
                    st.upstream = up;
                    if !self.input.shift {
                        st.anchor = pos;
                    }
                }
            }
        } else if self.active == Some(id) && self.input.down {
            if let Some(grab) = st.thumb_grab {
                let th = thumb_of(st).h;
                if r.h > th {
                    st.scroll = (p.1 - grab - r.y) / (r.h - th) * max_scroll(st);
                }
            } else if !self.input.double {
                let li = to_content(st, p.1).clamp(0.0, (st.lines.len() - 1) as f32) as usize;
                let (pos, up) = self.hit_line(text, &st.lines, li, p.0 - r.x - pad, &s.text);
                if pos != st.caret {
                    st.caret = pos;
                    st.upstream = up;
                    moved = true;
                }
                // Keep auto-scrolling while the pointer is held above or below the box.
                if p.1 < r.y || p.1 >= r.bottom() {
                    self.request_frame();
                }
            }
        }
        if self.input.released {
            st.thumb_grab = None;
        }
        if resp.hovered && self.input.wheel != 0.0 {
            st.scroll += self.input.wheel;
        }

        // Keyboard.
        let focused = self.focus == Some(id);
        if focused {
            let shift = self.input.shift;
            let sel = |st: &AreaState| (st.anchor.min(st.caret), st.anchor.max(st.caret));
            let insert = |st: &mut AreaState, text: &mut String, ins: &str| {
                let (a, b) = sel(st);
                text.replace_range(a..b, ins);
                st.caret = a + ins.len();
                st.anchor = st.caret;
                st.upstream = false;
            };
            let typed: String = self.input.chars.iter().collect();
            if !typed.is_empty() {
                insert(st, text, &typed);
                changed = true;
            }
            for k in self.input.keys.clone() {
                let (a, b) = sel(st);
                let vertical = matches!(k, Key::Up | Key::Down);
                if !vertical {
                    st.goal_x = None;
                }
                match k {
                    Key::Left | Key::Right => {
                        let left = matches!(k, Key::Left);
                        st.caret = if a != b && !shift {
                            if left { a } else { b }
                        } else if left {
                            prev_boundary(text, st.caret)
                        } else {
                            next_boundary(text, st.caret)
                        };
                        st.upstream = false;
                        moved = true;
                    }
                    Key::Up | Key::Down => {
                        if changed {
                            self.relayout(st, r, text, s);
                        }
                        let li = Self::line_of(&st.lines, st.caret, st.upstream);
                        let x = *st.goal_x.get_or_insert_with(|| {
                            let ls = st.lines[li].0;
                            self.fonts
                                .shape(
                                    s.text.font,
                                    &text[ls..st.caret],
                                    s.text.size,
                                    s.text.tracking,
                                )
                                .width_em
                                * s.text.size
                        });
                        let up = matches!(k, Key::Up);
                        if up && li == 0 {
                            st.caret = 0;
                            st.upstream = false;
                        } else if !up && li + 1 >= st.lines.len() {
                            st.caret = text.len();
                            st.upstream = false;
                        } else {
                            let (pos, upst) = self.hit_line(
                                text,
                                &st.lines,
                                if up { li - 1 } else { li + 1 },
                                x,
                                &s.text,
                            );
                            st.caret = pos;
                            st.upstream = upst;
                        }
                        moved = true;
                    }
                    Key::Home | Key::End => {
                        if changed {
                            self.relayout(st, r, text, s);
                        }
                        let li = Self::line_of(&st.lines, st.caret, st.upstream);
                        let (ls, le) = st.lines[li];
                        let end = matches!(k, Key::End);
                        st.caret = if end { le } else { ls };
                        st.upstream = end && li + 1 < st.lines.len() && st.lines[li + 1].0 == le;
                        moved = true;
                    }
                    Key::Enter => {
                        insert(st, text, "\n");
                        changed = true;
                    }
                    Key::Backspace | Key::Delete => {
                        if a == b {
                            let (x, y) = if matches!(k, Key::Backspace) {
                                (prev_boundary(text, a), a)
                            } else {
                                (a, next_boundary(text, a))
                            };
                            if x == y {
                                continue;
                            }
                            st.anchor = x;
                            st.caret = y;
                        }
                        insert(st, text, "");
                        changed = true;
                    }
                    Key::SelectAll => {
                        st.anchor = 0;
                        st.caret = text.len();
                        st.upstream = false;
                    }
                    Key::Copy | Key::Cut => {
                        if a != b {
                            self.clipboard_out = Some(text[a..b].replace('\n', "\r\n"));
                            if matches!(k, Key::Cut) {
                                insert(st, text, "");
                                changed = true;
                            }
                        }
                    }
                    Key::Paste(ref clip) => {
                        let clean: String = clip
                            .replace("\r\n", "\n")
                            .replace('\r', "\n")
                            .chars()
                            .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
                            .collect();
                        insert(st, text, &clean);
                        changed = true;
                    }
                }
                let movement = matches!(
                    k,
                    Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
                );
                if movement && !shift {
                    st.anchor = st.caret;
                }
            }
            if changed || moved || !self.input.keys.is_empty() {
                self.blink_from = self.time();
            }
        }

        if changed {
            self.relayout(st, r, text, s);
        }
        // Reveal the caret after it moved or the text changed (the box's padding stays visible around it).
        if focused && (changed || moved) {
            let li = Self::line_of(&st.lines, st.caret, st.upstream) as f32;
            let (top, bottom) = (li * lh, li * lh + lh + 2.0 * pad);
            if top < st.scroll {
                st.scroll = top;
            } else if bottom > st.scroll + r.h {
                st.scroll = bottom - r.h;
            }
        }
        st.scroll = st.scroll.clamp(0.0, max_scroll(st));

        // Paint: selection, text, caret (clipped to the padding box), then the scrollbar on top.
        let tx = r.x + pad;
        let line_y = |st: &AreaState, i: usize| r.y + pad + i as f32 * lh - st.scroll;
        let first = ((st.scroll - pad) / lh).floor().max(0.0) as usize;
        let last = (((st.scroll + r.h - pad) / lh).ceil().max(0.0) as usize).min(st.lines.len());
        self.set_clip(Some(r));
        let (sa, sb) = (st.anchor.min(st.caret), st.anchor.max(st.caret));
        if focused && sa != sb {
            let space = self.measure(" ", &s.text);
            for i in first..last {
                let (ls, le) = st.lines[i];
                // A selected line break shows as a space-wide block at the line end.
                let newline = sa <= le && sb > le && text[le..].starts_with('\n');
                let (from, to) = (sa.max(ls), sb.min(le));
                if from >= to && !newline {
                    continue;
                }
                let x0 = self.measure(&text[ls..from.min(to)], &s.text);
                let mut x1 = self.measure(&text[ls..to.max(from)], &s.text);
                if newline {
                    x1 += space;
                }
                self.fill(
                    Rect::new(tx + x0, line_y(st, i), x1 - x0, lh),
                    0.0,
                    s.selection,
                );
            }
        }
        if text.is_empty() {
            let ph = TextStyle {
                color: s.placeholder,
                ..s.text
            };
            let plines = self.layout_lines(placeholder, &ph, r.w - 2.0 * pad);
            for (i, (a, b)) in plines.into_iter().enumerate() {
                let base = self.baseline_in(line_y(st, i), lh, &ph);
                self.text(tx, base, &placeholder[a..b], &ph);
            }
        } else {
            for i in first..last {
                let (a, b) = st.lines[i];
                let base = self.baseline_in(line_y(st, i), lh, &s.text);
                self.text(tx, base, &text[a..b], &s.text);
            }
        }
        if focused && sa == sb {
            let since = self.time() - self.blink_from;
            if (since / BLINK) as u32 % 2 == 0 {
                let li = Self::line_of(&st.lines, st.caret, st.upstream);
                let ls = st.lines[li].0;
                let cx = tx + self.measure(&text[ls..st.caret], &s.text);
                let (asc, desc) = self.font_metrics(s.text.font, s.text.size);
                let base = self.baseline_in(line_y(st, li), lh, &s.text);
                self.fill(
                    Rect::new(cx, base - asc, 1.0, asc + desc),
                    0.0,
                    s.text.color,
                );
            }
            self.wake_in(BLINK - since % BLINK);
        }
        self.set_clip(None);
        if st.overflow {
            let thumb = thumb_of(st);
            let hot = thumb.contains(p) || st.thumb_grab.is_some();
            self.fill(
                thumb,
                s.thumb_radius,
                if hot { s.thumb_hover } else { s.thumb },
            );
        }
        changed
    }
}
