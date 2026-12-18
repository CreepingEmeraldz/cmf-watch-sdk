//! Anti-aliased text from baked Inter glyphs (`font_data.rs`, made by `tools/gen_font.py`).
//!
//! Each glyph is a 4-bit coverage map. Drawing blends it against the background colour the caller says lies under
//! the text (the loader only has opaque pixels) into a static buffer and hands it to `Api::pixels` in one call.

use cmf_wp2_app::Api;
use cmf_wp2_ui::ONE;
use cmf_wp2_ui::color::Rgb;

#[derive(Clone, Copy)]
pub struct G {
    pub w: u8,
    pub h: u8,
    /// Offset of the bitmap's left edge from the pen position, and of its top edge from the baseline.
    pub xo: i8,
    pub yo: i8,
    pub adv: u8,
    /// Index of the glyph's first pixel (nibble) in `data`.
    pub off: u32,
}

pub struct Font {
    pub asc: i32,
    pub line: i32,
    pub glyphs: &'static [G],
    pub data: &'static [u8],
}

pub use crate::font_data::{F14, F18, F22, F26};

/// "..." in the font's own dots.
const ELLIPSIS: &str = "...";

impl Font {
    pub fn glyph(&self, b: u8) -> &G {
        let i = if (32..=126).contains(&b) { b - 32 } else { b'?' - 32 };
        &self.glyphs[i as usize]
    }

    pub fn width(&self, s: &str) -> i32 {
        s.bytes().map(|b| self.glyph(b).adv as i32).sum()
    }

    fn cov(&self, g: &G, i: usize) -> u8 {
        let n = g.off as usize + i;
        let b = self.data[n / 2];
        if n % 2 == 0 { b >> 4 } else { b & 15 }
    }

    /// Bytes of the longest prefix of `s` that is at most `max_w` wide.
    pub fn fit(&self, s: &str, max_w: i32) -> usize {
        let mut w = 0;
        for (i, b) in s.bytes().enumerate() {
            w += self.glyph(b).adv as i32;
            if w > max_w {
                return i;
            }
        }
        s.len()
    }

    /// Bytes of the longest suffix of `s` that is at most `max_w` wide.
    pub fn fit_tail(&self, s: &str, max_w: i32) -> usize {
        let mut w = 0;
        for (n, b) in s.bytes().rev().enumerate() {
            w += self.glyph(b).adv as i32;
            if w > max_w {
                return n;
            }
        }
        s.len()
    }

    /// Greedy word wrap into at most `out.len()` lines of `(start, end)` byte ranges. The last allowed line keeps
    /// room for an ellipsis. Returns the line count and whether text was left over.
    pub fn wrap(&self, s: &str, max_w: i32, out: &mut [(u16, u16)]) -> (usize, bool) {
        let b = s.as_bytes();
        let ell = self.width(ELLIPSIS);
        let (mut n, mut i) = (0, 0);
        while n < out.len() {
            while i < b.len() && b[i] == b' ' {
                i += 1;
            }
            if i >= b.len() {
                break;
            }
            let limit = if n + 1 == out.len() { max_w - ell } else { max_w };
            let (mut w, mut j, mut last_space) = (0, i, None);
            while j < b.len() {
                let a = self.glyph(b[j]).adv as i32;
                if w + a > limit {
                    break;
                }
                w += a;
                if b[j] == b' ' {
                    last_space = Some(j);
                }
                j += 1;
            }
            let end = if j >= b.len() { j } else { last_space.unwrap_or(j.max(i + 1)) };
            out[n] = (i as u16, end as u16);
            n += 1;
            i = end;
        }
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        (n, i < b.len())
    }
}

static mut BUF: [u16; 1024] = [0; 1024];

/// Draws `s` with its pen at (`x`, `baseline`); returns the width drawn.
pub fn draw(api: &Api, f: &Font, x: i32, baseline: i32, s: &str, fg: Rgb, bg: Rgb) -> i32 {
    let mut lut = [0u16; 16];
    for (a, l) in lut.iter_mut().enumerate() {
        *l = bg.mix(fg, a as i32 * ONE / 15).rgb565();
    }
    let mut pen = x;
    for b in s.bytes() {
        let g = f.glyph(b);
        let n = g.w as usize * g.h as usize;
        if n > 0 && n <= 1024 {
            let buf = unsafe { &mut *core::ptr::addr_of_mut!(BUF) };
            for (i, p) in buf[..n].iter_mut().enumerate() {
                *p = lut[f.cov(g, i) as usize];
            }
            api.pixels(&buf[..n], (pen + g.xo as i32) as i16, (baseline + g.yo as i32) as i16, g.w as u16, g.h as u16);
        }
        pen += g.adv as i32;
    }
    pen - x
}

pub fn draw_centre(api: &Api, f: &Font, cx: i32, baseline: i32, s: &str, fg: Rgb, bg: Rgb) {
    draw(api, f, cx - f.width(s) / 2, baseline, s, fg, bg);
}

pub fn draw_right(api: &Api, f: &Font, right: i32, baseline: i32, s: &str, fg: Rgb, bg: Rgb) {
    draw(api, f, right - f.width(s), baseline, s, fg, bg);
}

/// Draws `s` cut to `max_w` with an ellipsis when it does not fit.
pub fn draw_fit(api: &Api, f: &Font, x: i32, baseline: i32, s: &str, max_w: i32, fg: Rgb, bg: Rgb) {
    if f.width(s) <= max_w {
        draw(api, f, x, baseline, s, fg, bg);
    } else {
        let n = f.fit(s, max_w - f.width(ELLIPSIS));
        let w = draw(api, f, x, baseline, &s[..n], fg, bg);
        draw(api, f, x + w, baseline, ELLIPSIS, fg, bg);
    }
}

/// Wraps `s` and draws up to `lines` lines, `line_h` apart, centred or left-aligned. Returns the lines drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw_wrapped(api: &Api, f: &Font, x: i32, baseline: i32, line_h: i32, s: &str, max_w: i32, lines: usize, centre: bool, fg: Rgb, bg: Rgb) -> usize {
    let mut r = [(0u16, 0u16); 4];
    let (n, more) = f.wrap(s, max_w, &mut r[..lines.min(4)]);
    for (k, &(a, b)) in r[..n].iter().enumerate() {
        let line = s[a as usize..b as usize].trim_end();
        let y = baseline + k as i32 * line_h;
        let last = more && k + 1 == n;
        let w = f.width(line) + if last { f.width(ELLIPSIS) } else { 0 };
        let lx = if centre { x + (max_w - w) / 2 } else { x };
        let drawn = draw(api, f, lx, y, line, fg, bg);
        if last {
            draw(api, f, lx + drawn, y, ELLIPSIS, fg, bg);
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_and_fit() {
        assert!(F18.width("hello") > F18.width("hi"));
        let w = F18.width("hello world");
        assert_eq!(F18.fit("hello world", w), 11);
        assert!(F18.fit("hello world", w - 1) < 11);
        assert_eq!(F18.fit("hello world", 0), 0);
        let t = F18.fit_tail("hello world", F18.width("world"));
        assert_eq!(t, 5);
    }

    #[test]
    fn non_ascii_draws_question_marks() {
        // one "?" per UTF-8 byte; the phone app turns accents and quotes into ASCII before sending
        assert_eq!(F18.width("\u{e9}"), 2 * F18.width("?"));
    }

    #[test]
    fn wrap_breaks_on_spaces_and_flags_overflow() {
        let s = "Can you grab milk on the way home? Also bread if they have it.";
        let mut out = [(0u16, 0u16); 4];
        let (n, more) = F18.wrap(s, 324, &mut out);
        assert!(n >= 2 && !more);
        for &(a, b) in &out[..n] {
            assert!(F18.width(&s[a as usize..b as usize].trim_end()) <= 324);
        }
        let (n1, more1) = F18.wrap(s, 324, &mut out[..1]);
        assert_eq!(n1, 1);
        assert!(more1);
    }

    #[test]
    fn wrap_hard_breaks_a_long_word() {
        let s = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let mut out = [(0u16, 0u16); 4];
        let (n, _) = F18.wrap(s, 100, &mut out);
        assert!(n >= 2);
        assert!(out[0].1 > out[0].0);
    }

    #[test]
    fn glyph_buffers_fit() {
        for f in [&F14, &F18, &F22, &F26] {
            for g in f.glyphs {
                assert!(g.w as usize * g.h as usize <= 1024);
            }
        }
    }
}
