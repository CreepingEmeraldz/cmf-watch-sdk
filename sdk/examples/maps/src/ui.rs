//! Every screen, drawn like the approved mockups. The map itself comes from `geo` in bands; what sits on top of it
//! (the turn chip, the buttons, the ETA) is drawn after, so one `show` puts up the finished picture.

use crate::font::{self, F18, F22, F26, F48, Font};
use crate::geo::{self, Band, BAND_H, Scene, W};
use crate::kbd::{Draft, Key, Kind, Layer, layer_label};
use crate::proto::{self, Store, Turn};
use cmf_wp2_app::Api;
use cmf_wp2_ui::color::Rgb;
use cmf_wp2_ui::draw::{disc, rrect};

pub const BG: Rgb = Rgb(0, 0, 0);
pub const CARD: Rgb = Rgb(28, 28, 33);
pub const LINE: Rgb = Rgb(42, 42, 49);
pub const TEXT: Rgb = Rgb(245, 245, 247);
pub const DIM: Rgb = Rgb(160, 160, 171);
pub const ACC: Rgb = Rgb(94, 234, 212);
pub const ON_ACC: Rgb = Rgb(4, 32, 28);
pub const AMBER: Rgb = Rgb(251, 191, 36);
pub const BODY: Rgb = Rgb(228, 228, 231);
pub const KEY: Rgb = Rgb(32, 32, 38);
pub const FNKEY: Rgb = Rgb(21, 21, 26);
pub const PARK_TEXT: Rgb = Rgb(134, 214, 160);
pub const WATER_TEXT: Rgb = Rgb(130, 186, 240);
pub const PRESS: Rgb = Rgb(58, 58, 67);
pub const FIELD: Rgb = Rgb(20, 20, 24);

pub const BACK: (i32, i32, i32, i32) = (36, 78, 56, 56);
pub const CHIP: (i32, i32, i32, i32) = (80, 72, 306, 62);
pub const NAV_BTN: (i32, i32, i32, i32) = (28, 282, 58, 58);
pub const DONE_BTN: (i32, i32, i32, i32) = (103, 356, 260, 56);

pub fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn fill(api: &Api, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
    if w > 0 && h > 0 {
        api.rect(x as i16, y as i16, w as u16, h as u16, c.rgb565());
    }
}

pub fn clear(api: &Api) {
    fill(api, 0, 0, 466, 466, BG);
}

fn cap(f: &Font) -> i32 {
    f.asc * 72 / 100
}

/// A tiny string builder: no `fmt`, no heap.
pub struct Line {
    b: [u8; 56],
    n: usize,
}

impl Line {
    pub fn new() -> Line {
        Line { b: [0; 56], n: 0 }
    }
    pub fn s(mut self, s: &str) -> Line {
        let k = s.len().min(56 - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        self
    }
    pub fn num(mut self, mut v: u32) -> Line {
        let mut d = [0u8; 10];
        let mut k = 0;
        loop {
            d[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while k > 0 && self.n < 56 {
            k -= 1;
            self.b[self.n] = d[k];
            self.n += 1;
        }
        self
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// 250 m, 1.2 km, 14 km.
pub fn dist_m(m: u32) -> Line {
    if m < 1000 {
        let r = if m >= 100 { m / 10 * 10 } else { m / 5 * 5 };
        Line::new().num(r).s(" m")
    } else if m < 10_000 {
        Line::new().num(m / 1000).s(".").num(m % 1000 / 100).s(" km")
    } else {
        Line::new().num((m + 500) / 1000).s(" km")
    }
}

/// Distance in units of 100 m.
pub fn dist_hm(d: u16) -> Line {
    let d = d as u32;
    if d < 100 {
        Line::new().num(d / 10).s(".").num(d % 10).s(" km")
    } else {
        Line::new().num((d + 5) / 10).s(" km")
    }
}

pub fn mins(m: u16) -> Line {
    if m < 90 { Line::new().num(m as u32).s(" min") } else { Line::new().num(m as u32 / 60).s(" h ").num(m as u32 % 60).s(" min") }
}

pub fn clock(hh: u8, mm: u8) -> Line {
    let l = Line::new().num(hh as u32).s(":");
    if mm < 10 { l.s("0").num(mm as u32) } else { l.num(mm as u32) }
}

// Icons are drawn with the map's smoothing rasterizer, not from stacked discs and lines: every edge is anti-aliased and
// joints are clean. They sit on a flat colour (`bg`), so each icon is drawn into that colour and put on the screen.

/// Draws `f` on a flat `bg` over (x, y, w, h) and puts it on the screen, a band at a time.
fn glyph(api: &Api, (x, y, w, h): (i32, i32, i32, i32), bg: Rgb, f: &dyn Fn(&mut Band)) {
    let (x0, x1, y0, y1) = (x.max(0), (x + w).min(W), y.max(0), (y + h).min(466));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let cw = x1 - x0;
    let buf = unsafe { &mut *(&raw mut BAND) };
    let mut ys = y0;
    while ys < y1 {
        let rows = BAND_H.min(y1 - ys);
        {
            let mut band = Band { px: &mut buf[..], y0: ys, rows };
            band.fill(bg);
            f(&mut band);
        }
        for r in 0..rows {
            let s = (r * W + x0) as usize;
            buf.copy_within(s..s + cw as usize, (r * cw) as usize);
        }
        api.pixels(&buf[..(cw * rows) as usize], x0 as i16, ys as i16, cw as u16, rows as u16);
        ys += rows;
    }
}

/// Pixel to the rasterizer's 1/16 px, at the pixel's centre.
fn p16(p: (i32, i32)) -> (i32, i32) {
    (p.0 * 16 + 8, p.1 * 16 + 8)
}

/// A line `w` px wide with round ends.
fn ln(b: &mut Band, a: (i32, i32), c: (i32, i32), w: i32, col: Rgb) {
    b.seg(p16(a), p16(c), w * 8, col);
}

fn dot(b: &mut Band, at: (i32, i32), r: i32, col: Rgb) {
    b.disc(p16(at), r * 16, col, 16);
}

/// A ring of outer radius `r` and thickness `t` on flat `bg`.
fn ring(b: &mut Band, at: (i32, i32), r: i32, t: i32, col: Rgb, bg: Rgb) {
    dot(b, at, r, col);
    dot(b, at, r - t, bg);
}

fn box_around(cx: i32, cy: i32, r: i32) -> (i32, i32, i32, i32) {
    (cx - r, cy - r, 2 * r + 1, 2 * r + 1)
}

// ---------------------------------------------------------------- the map

static mut BAND: [u16; (W * BAND_H) as usize] = [0; (W * BAND_H) as usize];

/// The whole map picture, band by band.
pub fn map(api: &Api, sc: &Scene) {
    let buf = unsafe { &mut *(&raw mut BAND) };
    let mut y0 = 0;
    while y0 < 466 {
        let rows = BAND_H.min(466 - y0);
        let mut band = Band { px: &mut buf[..], y0, rows };
        geo::render(&mut band, sc);
        api.pixels(&buf[..(W * rows) as usize], 0, y0 as i16, W as u16, rows as u16);
        y0 += rows;
    }
}

/// The names, each on a small dark chip, and whose map it is. `attrib_y` is the baseline of that line; `avoid` is what
/// else sits on the map.
pub fn map_names(api: &Api, sc: &Scene, attrib_y: i32, avoid: &[geo::Rect]) {
    if sc.geo.ways_len == 0 {
        return;
    }
    let credit = "(c) OpenStreetMap";
    let cw = F18.width(credit);
    font::draw(api, &F18, 233 - cw / 2, attrib_y, credit, DIM, BG);
    if sc.lite {
        return;
    }
    let mut taken = [(0, 0, 0, 0); 8];
    let n_taken = avoid.len().min(7);
    taken[..n_taken].copy_from_slice(&avoid[..n_taken]);
    taken[n_taken] = (233 - cw / 2, attrib_y - 16, cw, 22);
    let labels = sc.geo.labels();
    let (shown, n) = geo::place_labels(&sc.view, labels, &taken[..=n_taken], |s| F18.width(s));
    let mut s = api;
    for &(i, (x, y, w, h)) in &shown[..n] {
        let fg = match labels[i].kind {
            proto::LABEL_PARK => PARK_TEXT,
            proto::LABEL_WATER => WATER_TEXT,
            _ => BODY,
        };
        rrect(&mut s, x, y, w, h, 8, FIELD, BG);
        font::draw(api, &F18, x + 8, y + h / 2 + cap(&F18) / 2, labels[i].name(), fg, FIELD);
    }
}

// ---------------------------------------------------------------- arrows and buttons

/// The manoeuvre as an arrow: up the shaft, then out along `angle` (degrees, left negative). A flag for arriving.
fn arrow_shapes(b: &mut Band, cx: i32, cy: i32, size: i32, t: &Turn, c: Rgb) {
    let w = (size / 7).max(3);
    if t.kind == proto::KIND_ARRIVE {
        ln(b, (cx - size / 3, cy + size / 2), (cx - size / 3, cy - size / 2), w, c);
        ln(b, (cx - size / 3, cy - size / 2), (cx + size / 2, cy - size / 4), w, c);
        ln(b, (cx + size / 2, cy - size / 4), (cx - size / 3, cy), w, c);
        return;
    }
    let (s, co) = geo::sin_cos(t.angle as i32);
    let p = (cx, cy + size / 8);
    let e = (p.0 + size * s / 16384 * 3 / 4, p.1 - size * co / 16384 * 3 / 4);
    ln(b, (cx, cy + size), p, w, c);
    ln(b, p, e, w, c);
    for side in [-35, 35] {
        let (hs, hc) = geo::sin_cos(t.angle as i32 + 180 + side);
        let tip = (e.0 + size * hs / 16384 * 2 / 5, e.1 - size * hc / 16384 * 2 / 5);
        ln(b, e, tip, w, c);
    }
}

pub fn arrow(api: &Api, cx: i32, cy: i32, size: i32, t: &Turn, c: Rgb, bg: Rgb) {
    let r = size * 13 / 10 + size / 7 + 3;
    glyph(api, (cx - r, cy + size / 8 - r, 2 * r + 1, r + size - size / 8 + size / 7 + 6), bg, &|b| arrow_shapes(b, cx, cy, size, t, c));
}

fn back_btn(api: &Api) {
    let mut s = api;
    let (x, y, w, _) = BACK;
    let (cx, cy) = (x + w / 2, y + w / 2);
    disc(&mut s, cx, cy, w / 2, LINE, BG);
    disc(&mut s, cx, cy, w / 2 - 1, CARD, LINE);
    glyph(api, box_around(cx, cy, 14), CARD, &|b| {
        ln(b, (cx + 5, cy - 11), (cx - 5, cy), 4, TEXT);
        ln(b, (cx - 5, cy), (cx + 5, cy + 11), 4, TEXT);
    });
}

fn round_btn(api: &Api, r: (i32, i32, i32, i32)) -> (i32, i32) {
    let mut s = api;
    let (cx, cy) = (r.0 + r.2 / 2, r.1 + r.3 / 2);
    disc(&mut s, cx, cy, r.2 / 2, LINE, BG);
    disc(&mut s, cx, cy, r.2 / 2 - 1, CARD, LINE);
    (cx, cy)
}

/// The follow button: a navigation arrow while following, a locate sight on the overview.
fn follow_btn(api: &Api, locate: bool) {
    let (cx, cy) = round_btn(api, NAV_BTN);
    glyph(api, box_around(cx, cy, 19), CARD, &|b| {
        if locate {
            ring(b, (cx, cy), 11, 3, ACC, CARD);
            dot(b, (cx, cy), 4, ACC);
            for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                ln(b, (cx + dx * 11, cy + dy * 11), (cx + dx * 17, cy + dy * 17), 3, ACC);
            }
        } else {
            // a navigation arrow, filled and edged so its sides are smooth
            let (a, bb, c, d) = ((cx, cy - 15), (cx + 11, cy + 13), (cx, cy + 7), (cx - 11, cy + 13));
            b.tri([p16(a), p16(bb), p16(c)], ACC, 16);
            b.tri([p16(a), p16(c), p16(d)], ACC, 16);
            for (f, t) in [(a, bb), (bb, c), (c, d), (d, a)] {
                ln(b, f, t, 3, ACC);
            }
        }
    });
}

fn pill(api: &Api, (x, y, w, h): (i32, i32, i32, i32), face: Rgb, edge: Option<Rgb>) {
    let mut s = api;
    match edge {
        Some(e) => {
            rrect(&mut s, x, y, w, h, h / 2, e, BG);
            rrect(&mut s, x + 1, y + 1, w - 2, h - 2, h / 2 - 1, face, e);
        }
        None => rrect(&mut s, x, y, w, h, h / 2, face, BG),
    }
}

/// "Left", "Slight right", "U-turn" ...
pub fn word(t: &Turn) -> &'static str {
    match t.kind {
        proto::KIND_ARRIVE => "Arrive",
        proto::KIND_ROUNDABOUT => "Roundabout",
        _ => {
            let a = t.angle.abs();
            match (a, t.angle < 0) {
                (0..30, _) => "Continue",
                (30..60, true) => "Slight left",
                (30..60, false) => "Slight right",
                (60..120, true) => "Left",
                (60..120, false) => "Right",
                (120..165, true) => "Sharp left",
                (120..165, false) => "Sharp right",
                _ => "U-turn",
            }
        }
    }
}

/// "Slight left" in the middle of a sentence.
fn lower(w: &'static str) -> &'static str {
    match w {
        "Left" => "left",
        "Right" => "right",
        "Slight left" => "slight left",
        "Slight right" => "slight right",
        "Sharp left" => "sharp left",
        "Sharp right" => "sharp right",
        "Continue" => "continue",
        "Roundabout" => "roundabout",
        other => other,
    }
}

// ---------------------------------------------------------------- following

/// `up`: the map has been drawn already; this puts the chip and buttons on it.
pub fn follow_overlay(api: &Api, st: &Store, panned: bool) {
    let (x, y, w, h) = CHIP;
    pill(api, CHIP, CARD, Some(LINE));
    if st.state == proto::ST_REROUTING {
        font::draw_centre(api, &F22, x + w / 2, y + h / 2 + cap(&F22) / 2, "Rerouting...", AMBER, CARD);
    } else if st.turn.valid {
        let (ax, ay) = (x + 31, y + h / 2);
        glyph(api, box_around(ax, ay, 21), CARD, &|b| {
            dot(b, (ax, ay), 21, BG);
            arrow_shapes(b, ax, ay - 5, 15, &st.turn, ACC);
        });
        let head = if st.turn.name().is_empty() { Line::new().s(word(&st.turn)) } else if st.turn.kind == proto::KIND_ARRIVE { Line::new().s("Arrive at ").s(st.turn.name()) } else { Line::new().s(word(&st.turn)).s(" onto ").s(st.turn.name()) };
        font::draw_fit(api, &F22, x + 66, y + 27, head.as_str(), w - 66 - 18, TEXT, CARD);
        font::draw(api, &F18, x + 66, y + 50, dist_m(st.turn.dist as u32).as_str(), ACC, CARD);
    } else {
        font::draw_centre(api, &F22, x + w / 2, y + h / 2 + cap(&F22) / 2, "Finding the way", DIM, CARD);
    }
    // pushed off you by a finger, the button is the way back
    follow_btn(api, panned);
    eta(api, st);
}

fn eta(api: &Api, st: &Store) {
    if !st.have_stats {
        return;
    }
    let mut s = api;
    let r = (118, 388, 230, 50);
    pill(api, r, CARD, Some(LINE));
    let (a, b) = (mins(st.mins), dist_hm(st.dist));
    let (wa, wb) = (F22.width(a.as_str()), F22.width(b.as_str()));
    let x = r.0 + (r.2 - (wa + 22 + wb)) / 2;
    let base = r.1 + r.3 / 2 + cap(&F22) / 2;
    font::draw(api, &F22, x, base, a.as_str(), TEXT, CARD);
    disc(&mut s, x + wa + 11, r.1 + r.3 / 2, 2, DIM, CARD);
    font::draw(api, &F22, x + wa + 22, base, b.as_str(), DIM, CARD);
}

// ---------------------------------------------------------------- next turn

pub fn turn_view(api: &Api, st: &Store) {
    clear(api);
    back_btn(api);
    let t = &st.turn;
    arrow(api, 233, 112, 64, t, ACC, BG);
    font::draw_centre(api, &F48, 233, 228, dist_m(t.dist as u32).as_str(), TEXT, BG);
    let top = if t.kind == proto::KIND_ARRIVE { Line::new().s("Arrive") } else { Line::new().s(word(t)).s(if t.name().is_empty() { "" } else { " onto" }) };
    font::draw_centre(api, &F22, 233, 266, top.as_str(), DIM, BG);
    let nw = F26.width(t.name()).min(360);
    font::draw_fit(api, &F26, 233 - nw / 2, 302, t.name(), 360, TEXT, BG);
    if st.then.valid && st.then.kind != proto::KIND_ARRIVE {
        let r = (83, 328, 300, 46);
        pill(api, r, CARD, Some(LINE));
        let l = Line::new().s("Then ").s(lower(word(&st.then))).s(if st.then.name().is_empty() { "" } else { " on " }).s(st.then.name());
        font::draw_fit(api, &F22, r.0 + 24, r.1 + r.3 / 2 + cap(&F22) / 2, l.as_str(), r.2 - 48, DIM, CARD);
    }
    eta(api, st);
}

// ---------------------------------------------------------------- overview

pub fn overview_overlay(api: &Api, st: &Store) {
    let mut s = api;
    // N: the map keeps north up
    disc(&mut s, 400, 160, 19, LINE, BG);
    disc(&mut s, 400, 160, 18, CARD, LINE);
    font::draw_centre(api, &F18, 400, 160 + cap(&F18) / 2, "N", ACC, CARD);
    follow_btn(api, true);
    pill(api, (133, 72, 200, 44), CARD, Some(LINE));
    font::draw_centre(api, &F18, 233, 72 + 22 + cap(&F18) / 2, "Crown to zoom", DIM, CARD);
    if st.have_stats {
        let r = (103, 378, 260, 58);
        pill(api, r, CARD, Some(LINE));
        let (a, b) = (mins(st.mins), clock(st.hh, st.mm));
        let (wa, wb) = (F26.width(a.as_str()), F22.width(b.as_str()));
        let x = r.0 + (r.2 - (wa + 12 + wb)) / 2;
        font::draw(api, &F26, x, r.1 + r.3 / 2 + cap(&F26) / 2, a.as_str(), TEXT, CARD);
        font::draw(api, &F22, x + wa + 12, r.1 + r.3 / 2 + cap(&F22) / 2, b.as_str(), DIM, CARD);
    }
}

// ---------------------------------------------------------------- places

pub const SLOTS: [(i32, i32, i32, i32); 4] = [(88, 104, 290, 60), (30, 172, 406, 100), (60, 282, 346, 60), (88, 350, 290, 56)];

pub fn slot_item(sel: usize, slot: usize, len: usize) -> Option<usize> {
    let i = sel as i32 + slot as i32 - 1;
    (0..len as i32).contains(&i).then_some(i as usize)
}

pub fn places_hit(len: usize, sel: usize, x: i32, y: i32) -> Option<(usize, bool)> {
    for (slot, &r) in SLOTS.iter().enumerate() {
        if in_rect(x, y, r) {
            return slot_item(sel, slot, len).map(|i| (i, slot == 1));
        }
    }
    None
}

fn place_card(api: &Api, p: &proto::Place, (x, y, w, h): (i32, i32, i32, i32), focus: bool) {
    let mut s = api;
    let (edge, b) = if focus { (ACC, 2) } else { (LINE, 1) };
    rrect(&mut s, x, y, w, h, 30.min(h / 2), edge, BG);
    rrect(&mut s, x + b, y + b, w - 2 * b, h - 2 * b, 30.min(h / 2) - b, CARD, edge);
    // a search result only has a distance: how long the drive takes is known once you pick it
    let sub = if p.mins == 0 && p.dist == 0 { Line::new() } else if p.mins == 0 { dist_hm(p.dist) } else { Line::new().s(mins(p.mins).as_str()).s("  -  ").s(dist_hm(p.dist).as_str()) };
    if focus {
        font::draw_fit(api, &F26, x + 28, y + 46, p.name(), w - 90, TEXT, CARD);
        font::draw_fit(api, &F22, x + 28, y + 80, sub.as_str(), w - 90, DIM, CARD);
        glyph(api, (x + w - 52, y + h / 2 - 16, 26, 33), CARD, &|b| {
            ln(b, (x + w - 44, y + h / 2 - 12), (x + w - 32, y + h / 2), 4, ACC);
            ln(b, (x + w - 32, y + h / 2), (x + w - 44, y + h / 2 + 12), 4, ACC);
        });
    } else {
        font::draw_fit(api, &F22, x + 26, y + 25, p.name(), w - 52, TEXT, CARD);
        font::draw_fit(api, &F18, x + 26, y + h - 11, sub.as_str(), w - 52, DIM, CARD);
    }
}

/// The Search pill above the list (and, with nothing saved, in the middle of the screen).
pub const SEARCH_BTN: (i32, i32, i32, i32) = (128, 58, 210, 44);
const SEARCH_BIG: (i32, i32, i32, i32) = (118, 290, 230, 56);

pub fn search_rect(n_places: usize) -> (i32, i32, i32, i32) {
    if n_places == 0 { SEARCH_BIG } else { SEARCH_BTN }
}

fn magnifier(api: &Api, cx: i32, cy: i32, c: Rgb, bg: Rgb) {
    glyph(api, box_around(cx + 4, cy + 4, 15), bg, &|b| {
        ring(b, (cx - 2, cy - 2), 9, 3, c, bg);
        ln(b, (cx + 5, cy + 5), (cx + 11, cy + 11), 4, c);
    });
}

fn search_pill(api: &Api, r: (i32, i32, i32, i32), label: &str) {
    let mut s = api;
    rrect(&mut s, r.0, r.1, r.2, r.3, r.3 / 2, LINE, BG);
    rrect(&mut s, r.0 + 1, r.1 + 1, r.2 - 2, r.3 - 2, r.3 / 2 - 1, FIELD, LINE);
    let w = F22.width(label);
    let x = r.0 + (r.2 - (30 + w)) / 2;
    magnifier(api, x + 10, r.1 + r.3 / 2, ACC, FIELD);
    font::draw(api, &F22, x + 30, r.1 + r.3 / 2 + cap(&F22) / 2, label, TEXT, FIELD);
}

pub fn places(api: &Api, st: &Store, sel: usize, status: &str, results: bool) {
    clear(api);
    if st.n_places == 0 {
        let (head, msg) = if results { ("Nothing found", "Try other words, or add a suburb.") } else { ("No places yet", status) };
        font::draw_centre(api, &F26, 233, 190, head, TEXT, BG);
        font::draw_wrapped(api, &F18, 63, 230, 26, msg, 340, 3, true, DIM, BG);
        search_pill(api, SEARCH_BIG, "Search");
        return;
    }
    search_pill(api, SEARCH_BTN, if results { "Search again" } else { "Search" });
    for (slot, &r) in SLOTS.iter().enumerate() {
        if let Some(i) = slot_item(sel, slot, st.n_places) {
            place_card(api, &st.places[i], r, slot == 1);
        }
    }
    font::draw_centre(api, &F18, 233, 434, if results { "Results - back for saved" } else { "Crown to scroll" }, DIM, BG);
}

// ---------------------------------------------------------------- search keyboard

pub const FIELD_RECT: (i32, i32, i32, i32) = (98, 50, 270, 46);

pub fn field(api: &Api, d: &Draft) {
    let mut s = api;
    let (x, y, w, h) = FIELD_RECT;
    rrect(&mut s, x, y, w, h, h / 2, LINE, BG);
    rrect(&mut s, x + 1, y + 1, w - 2, h - 2, h / 2 - 1, FIELD, LINE);
    let (tx, avail) = (x + 18, w - 36);
    let base = y + h / 2 + cap(&F18) / 2;
    let end = if d.is_empty() {
        font::draw(api, &F18, tx + 8, base, "Search for a place", DIM, FIELD);
        0
    } else {
        let t = d.text();
        let n = F18.fit_tail(t, avail - 4);
        font::draw(api, &F18, tx, base, &t[t.len() - n..], TEXT, FIELD)
    };
    fill(api, tx + end + 1, y + 11, 2, h - 22, ACC);
}

pub fn key(api: &Api, k: &Key, layer: Layer, pressed: bool) {
    let mut s = api;
    let (face, fg) = match k.kind {
        Kind::Send => (ACC, ON_ACC),
        Kind::Char(_) | Kind::Space => (KEY, TEXT),
        _ => (FNKEY, DIM),
    };
    let face = match (pressed, k.kind) {
        (true, Kind::Send) => face.mix(Rgb(255, 255, 255), 260),
        (true, _) => PRESS,
        _ => face,
    };
    rrect(&mut s, k.x, k.y, k.w, k.h, 12, face, BG);
    let (cx, cy) = (k.x + k.w / 2, k.y + crate::kbd::KEY_H / 2);
    match k.kind {
        Kind::Char(c) => {
            let b = [c];
            let t = core::str::from_utf8(&b).unwrap_or("?");
            font::draw_centre(api, &F22, cx, cy + cap(&F22) / 2, t, fg, face);
        }
        Kind::Space => font::draw_centre(api, &F18, cx, cy + cap(&F18) / 2, "space", DIM, face),
        Kind::Layer(to) => font::draw_centre(api, &F18, cx, cy + cap(&F18) / 2, layer_label(to), DIM, face),
        Kind::Shift => {
            let c = if layer == Layer::Upper { ACC } else { DIM };
            glyph(api, box_around(cx, cy, 13), face, &|b| {
                ln(b, (cx, cy - 9), (cx - 9, cy + 1), 3, c);
                ln(b, (cx, cy - 9), (cx + 9, cy + 1), 3, c);
                ln(b, (cx, cy - 7), (cx, cy + 10), 3, c);
            });
        }
        Kind::Back => {
            glyph(api, box_around(cx, cy, 13), face, &|b| {
                ln(b, (cx - 10, cy), (cx + 10, cy), 3, fg);
                ln(b, (cx - 10, cy), (cx - 2, cy - 8), 3, fg);
                ln(b, (cx - 10, cy), (cx - 2, cy + 8), 3, fg);
            });
        }
        // the go key is a magnifier: it runs the search
        Kind::Send => magnifier(api, cx - 1, cy - 1, fg, face),
    }
}

pub fn keyboard(api: &Api, keys: &[Key], layer: Layer, d: &Draft) {
    clear(api);
    field(api, d);
    for k in keys {
        key(api, k, layer, false);
    }
}

pub fn searching(api: &Api, q: &str) {
    clear(api);
    font::draw_centre(api, &F26, 233, 222, "Searching", TEXT, BG);
    font::draw_fit(api, &F22, 233 - F22.width(q).min(300) / 2, 258, q, 300, DIM, BG);
}

pub fn round_back(api: &Api) {
    let mut s = api;
    disc(&mut s, 64, 106, 19, KEY, BG);
    glyph(api, (52, 94, 22, 25), KEY, &|b| {
        ln(b, (69, 97), (59, 106), 3, TEXT);
        ln(b, (59, 106), (69, 115), 3, TEXT);
    });
}

// ---------------------------------------------------------------- the rest

pub fn routing(api: &Api, to: &str) {
    clear(api);
    font::draw_centre(api, &F26, 233, 222, "Finding the way", TEXT, BG);
    let l = Line::new().s("to ").s(to);
    font::draw_centre(api, &F22, 233, 258, l.as_str(), DIM, BG);
}

pub fn arrived(api: &Api, to: &str) {
    clear(api);
    glyph(api, box_around(233, 150, 68), BG, &|b| {
        ring(b, (233, 150), 66, 7, ACC, BG);
        ln(b, (208, 152), (226, 170), 8, ACC);
        ln(b, (226, 170), (260, 128), 8, ACC);
    });
    font::draw_centre(api, &F26, 233, 262, "You have arrived", TEXT, BG);
    font::draw_centre(api, &F22, 233, 296, to, DIM, BG);
    pill(api, DONE_BTN, ACC, None);
    font::draw_centre(api, &F22, 233, DONE_BTN.1 + DONE_BTN.3 / 2 + cap(&F22) / 2, "Done", ON_ACC, ACC);
}

pub fn failed(api: &Api, arg: u8) {
    clear(api);
    let msg = match arg {
        1 => "Can't find your location. Check the phone's GPS.",
        2 => "Can't reach the route service. Is the phone online?",
        3 => "That place wasn't found. Check its address on the phone.",
        4 => "Maps is turned off in the Watch Companion app on your phone.",
        _ => "Something went wrong with the route.",
    };
    font::draw_centre(api, &F26, 233, 190, "No route", AMBER, BG);
    font::draw_wrapped(api, &F18, 63, 232, 26, msg, 340, 4, true, DIM, BG);
    pill(api, DONE_BTN, CARD, Some(LINE));
    font::draw_centre(api, &F22, 233, DONE_BTN.1 + DONE_BTN.3 / 2 + cap(&F22) / 2, "OK", TEXT, CARD);
}
