//! Every screen of the app, drawn like the approved mockups. Layout numbers (positions, sizes) come from the mockup
//! canvas; the same functions give the hit rectangles, so what is drawn is what is tappable.

use crate::font::{self, F14, F18, F22, F26, Font};
use crate::kbd::{Chip, Draft, KEY_H, Key, Kind, Layer, layer_label};
use crate::proto::{Item, Store};
#[allow(unused_imports)]
pub use crate::proto::QUICK;
use cmf_wp2_app::Api;
use cmf_wp2_ui::color::Rgb;
use cmf_wp2_ui::draw::{disc, line, rrect};

pub const BG: Rgb = Rgb(0, 0, 0);
pub const CARD: Rgb = Rgb(17, 17, 20);
pub const FOCUS: Rgb = Rgb(28, 28, 33);
pub const LINE: Rgb = Rgb(42, 42, 49);
pub const TEXT: Rgb = Rgb(245, 245, 247);
pub const BODY: Rgb = Rgb(228, 228, 231);
pub const DIM: Rgb = Rgb(160, 160, 171);
pub const ACC: Rgb = Rgb(94, 234, 212);
pub const ON_ACC: Rgb = Rgb(4, 16, 14);
pub const KEY: Rgb = Rgb(32, 32, 38);
pub const FNKEY: Rgb = Rgb(21, 21, 26);
pub const PRESS: Rgb = Rgb(58, 58, 67);
pub const FIELD: Rgb = Rgb(20, 20, 24);
pub const AMBER: Rgb = Rgb(251, 191, 36);
const AVATARS: [Rgb; 5] = [Rgb(249, 168, 212), Rgb(147, 197, 253), Rgb(252, 211, 77), Rgb(134, 239, 172), Rgb(196, 181, 253)];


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
    b: [u8; 48],
    n: usize,
}

impl Line {
    pub fn new() -> Line {
        Line { b: [0; 48], n: 0 }
    }
    pub fn s(mut self, s: &str) -> Line {
        let k = s.len().min(48 - self.n);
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
        while k > 0 && self.n < 48 {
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

/// "now", "5m", "3h", "2d".
pub fn age_short(min: u32) -> Line {
    match min {
        0 => Line::new().s("now"),
        1..=59 => Line::new().num(min).s("m"),
        60..=1439 => Line::new().num(min / 60).s("h"),
        _ => Line::new().num((min / 1440).min(99)).s("d"),
    }
}

/// Set while the inbox glides: pictures are skipped then (a draw per row is too slow for animation frames) and the
/// letter circle is drawn; the picture appears when the glide ends.
static mut GLIDING: bool = false;
/// One row of a picture on its way to the panel; `Api::pixels` needs it in the app block, not on the stack.
static mut ROW: [u16; 64] = [0; 64];

fn isqrt(n: i32) -> i32 {
    let (mut lo, mut hi) = (0, 64);
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if mid * mid <= n { lo = mid } else { hi = mid - 1 }
    }
    lo
}

/// Draws the sender picture `px` (SIDE x SIDE) as a disc of radius `r` (at most 32) centred on (`cx`, `cy`).
fn photo(api: &Api, px: &[u16], cx: i32, cy: i32, r: i32) {
    let side = crate::avatar::SIDE as i32;
    let d = 2 * r;
    let row = unsafe { &mut *(&raw mut ROW) };
    for j in 0..d {
        let t = 2 * j + 1 - d;
        let w = isqrt(d * d - t * t).clamp(1, 64);
        let x0 = cx - w / 2;
        let sy = j * side / d;
        for i in 0..w {
            let sx = ((x0 + i - (cx - r)) * side / d).clamp(0, side - 1);
            row[i as usize] = px[(sy * side + sx) as usize];
        }
        api.pixels(&row[..w as usize], x0 as i16, (cy - r + j) as i16, w as u16, 1);
    }
}

/// Whether a notification has a circle beside its name: a person's (letter or photo), or the app's icon when it is not
/// from a person and the icon has been announced. Anything else has none and the text uses the room.
fn has_avatar(it: &Item) -> bool {
    it.repliable() || it.who != 0
}

fn avatar(api: &Api, cx: i32, cy: i32, r: i32, it: &Item, bg: Rgb) {
    if !has_avatar(it) {
        return;
    }
    if it.who != 0 && !unsafe { GLIDING } && r <= 32 {
        if let Some(px) = crate::avatar::store().get(it.who) {
            photo(api, px, cx, cy, r);
            return;
        }
    }
    let mut s = api;
    if !it.repliable() {
        // an app's icon is on its way (or the list is gliding): a plain disc holds the place, never a letter
        disc(&mut s, cx, cy, r, LINE, bg);
        return;
    }
    let title = it.title();
    let hue = title.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) as usize % AVATARS.len();
    disc(&mut s, cx, cy, r, AVATARS[hue], bg);
    let initial = title.bytes().find(|b| b.is_ascii_alphanumeric()).map_or(b'?', |b| b.to_ascii_uppercase());
    let buf = [initial];
    let f = if r >= 22 { &F22 } else { &F18 };
    let t = core::str::from_utf8(&buf).unwrap_or("?");
    font::draw_centre(api, f, cx, cy + cap(f) / 2, t, Rgb(17, 17, 20), AVATARS[hue]);
}

fn tracked(api: &Api, f: &Font, x: i32, base: i32, s: &str, track: i32, fg: Rgb, bg: Rgb) -> i32 {
    let mut pen = x;
    for i in 0..s.len() {
        pen += font::draw(api, f, pen, base, &s[i..i + 1], fg, bg) + track;
    }
    pen - x
}

fn tracked_width(f: &Font, s: &str, track: i32) -> i32 {
    f.width(s) + track * s.len() as i32
}

fn header(api: &Api, left: &str, right: &str, base: i32) {
    let gap = if right.is_empty() { 0 } else { 14 };
    let w = tracked_width(&F14, left, 2) + gap + tracked_width(&F14, right, 2);
    let x = 233 - w / 2;
    let a = tracked(api, &F14, x, base, left, 2, DIM, BG);
    tracked(api, &F14, x + a + gap, base, right, 2, ACC, BG);
}

// ---------------------------------------------------------------- inbox

/// Card rectangles (x, y, w, h): one above the focused card, the focused one, two below. The loader's clock sits in
/// the top ~62 px of the panel, so nothing starts above y 68.
pub const SLOTS: [(i32, i32, i32, i32); 4] = [(88, 64, 290, 60), (22, 128, 422, 142), (37, 276, 392, 60), (63, 342, 340, 56)];

/// Where a card comes from or goes to when the list scrolls: just above the first slot, just below the last.
const OFF_TOP: (i32, i32, i32, i32) = (133, 58, 200, 56);
const OFF_BOTTOM: (i32, i32, i32, i32) = (88, 404, 290, 56);
pub const SCROLL_MS: u32 = 130;

/// The list item shown in `slot` when `sel` is focused.
pub fn slot_item(sel: usize, slot: usize, len: usize) -> Option<usize> {
    let i = sel as i32 + slot as i32 - 1;
    (0..len as i32).contains(&i).then_some(i as usize)
}

/// The item under a touch, and whether it is the focused one.
pub fn inbox_hit(len: usize, sel: usize, x: i32, y: i32) -> Option<(usize, bool)> {
    for (slot, &(cx, cy, w, h)) in SLOTS.iter().enumerate() {
        if x >= cx && x < cx + w && y >= cy && y < cy + h {
            return slot_item(sel, slot, len).map(|i| (i, slot == 1));
        }
    }
    None
}

fn card(api: &Api, it: &Item, (x, y, w, h): (i32, i32, i32, i32), focus: bool, now: u32) {
    let mut s = api;
    let (edge, face) = if focus { (ACC, FOCUS) } else { (LINE, CARD) };
    let b = if focus { 2 } else { 1 };
    rrect(&mut s, x, y, w, h, 28, edge, BG);
    rrect(&mut s, x + b, y + b, w - 2 * b, h - 2 * b, 28 - b, face, edge);
    let r = if focus { 26 } else { 20 };
    // the focused card has the picture beside the name and the text across its full width below
    let cy = if focus { y + 40 } else { y + h / 2 };
    avatar(api, x + 18 + r, cy, r, it, face);
    let tx = x + 18 + if has_avatar(it) { 2 * r + 12 } else { 6 };
    let right = x + w - 20;
    let time = age_short(it.age_min(now));
    let tw = F18.width(time.as_str());
    let name_f = if focus { &F26 } else { &F22 };
    let name_base = if focus { y + 37 } else { y + 27 };
    let dot = if it.unread { 18 } else { 0 };
    let name_w = right - tx - tw - 10 - dot;
    let nw = name_f.width(it.title()).min(name_w).max(0);
    font::draw_fit(api, name_f, tx, name_base, it.title(), name_w, TEXT, face);
    if it.unread {
        disc(&mut s, tx + nw + 12, name_base - cap(name_f) / 2, 4, ACC, face);
    }
    font::draw_right(api, &F18, right, name_base - 1, time.as_str(), DIM, face);
    if focus {
        font::draw_fit(api, &F18, tx, y + 62, it.app(), right - tx, DIM, face);
        font::draw_wrapped(api, &F22, x + 24, y + 96, 27, it.text(), right + 8 - x - 24, 2, false, BODY, face);
    } else {
        font::draw_fit(api, &F18, tx, y + 51, it.text(), right - tx, DIM, face);
    }
}

/// `status` is why there is nothing yet. The count sits under the cards, clear of the clock.
pub fn inbox(api: &Api, st: &Store, sel: usize, now: u32, status: &str, _hint: &str) {
    unsafe { GLIDING = false };
    clear(api);
    if st.len == 0 {
        font::draw_centre(api, &F26, 233, 222, "No messages", TEXT, BG);
        font::draw_wrapped(api, &F18, 63, 262, 26, status, 340, 3, true, DIM, BG);
        return;
    }
    for (slot, &rect) in SLOTS.iter().enumerate() {
        if let Some(i) = slot_item(sel, slot, st.len) {
            card(api, &st.items[i], rect, slot == 1, now);
        }
    }
    count_line(api, st);
}

fn count_line(api: &Api, st: &Store) {
    let n = st.unread();
    let count = if n == 0 { Line::new().s("ALL READ") } else { Line::new().num(n as u32).s(" NEW") };
    header(api, "REPLIES", count.as_str(), 418);
}

fn lerp(a: i32, b: i32, t: i32) -> i32 {
    a + (b - a) * t / 256
}

fn mix(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32), t: i32) -> (i32, i32, i32, i32) {
    (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t), lerp(a.3, b.3, t))
}

/// Slot `k` as a rectangle, -1 = just above the list, 4 = just below it.
fn slot_rect(k: i32) -> (i32, i32, i32, i32) {
    match k {
        -1 => OFF_TOP,
        4 => OFF_BOTTOM,
        _ => SLOTS[k as usize],
    }
}

/// One frame of the list scrolling from `from` to `to` (one step either way), `t` 0..=256 of the way (ease-out).
/// Every card glides from its slot to the next and takes on the focused look on the way into the middle slot.
pub fn inbox_frame(api: &Api, st: &Store, from: usize, to: usize, t: i32, now: u32) {
    unsafe { GLIDING = true };
    let t = 256 - (256 - t) * (256 - t) / 256;
    let down = to > from;
    clear(api);
    // slots -1..=4 of the list as it stood at `from`
    for k in -1..=4i32 {
        let dest = if down { k - 1 } else { k + 1 };
        if !(-1..=4).contains(&dest) || (down && k < 0) || (!down && k > 3) {
            continue;
        }
        let idx = from as i32 + k - 1;
        if idx < 0 || idx >= st.len as i32 {
            continue;
        }
        let rect = mix(slot_rect(k), slot_rect(dest), t);
        let focus = if t >= 128 { dest == 1 } else { k == 1 };
        // a card leaving at the top is gone before it reaches the clock (and one leaving at the bottom, before the edge)
        if (dest == -1 || dest == 4) && t > 150 {
            continue;
        }
        card(api, &st.items[idx as usize], rect, focus, now);
    }
}

// ---------------------------------------------------------------- message

pub struct MsgLayout {
    pub bubble_h: i32,
    pub lines: usize,
    pub chips_y: i32,
    pub chips: [(i32, i32); 3],
    pub n_chips: usize,
    /// Reply pill, and the dismiss disc beside it as (x, y, d); both on the row at `y`.
    pub reply: (i32, i32, i32, i32),
    pub dismiss: (i32, i32, i32),
    /// Your last reply, as a bubble under the message (x, y, w, h); None when there is none.
    pub mine: Option<(i32, i32, i32, i32)>,
    /// The reply before it, above it.
    pub before: Option<(i32, i32, i32, i32)>,
    /// The message is cut short here; a tap on it opens the full text.
    pub cut: bool,
    pub repliable: bool,
}

pub const BUBBLE_Y: i32 = 144;

pub fn msg_layout(it: &Item) -> MsgLayout {
    let mut r = [(0u16, 0u16); 3];
    let has_mine = !it.mine().is_empty();
    let has_before = has_mine && !it.mine_before().is_empty();
    let cap_lines = if has_mine { 2 } else { 3 };
    let (lines, cut) = F22.wrap(it.text(), 324, &mut r[..cap_lines]);
    let lines = lines.max(1);
    let bubble_h = 26 + lines as i32 * 27;
    let mut below = BUBBLE_Y + bubble_h;
    let mh = if has_before { 34 } else { 40 };
    let mut place = |t: &str, below: &mut i32| {
        let w = (F18.width(t) + 36).clamp(120, 300);
        let m = (413 - w, *below + 6, w, mh);
        *below += 6 + mh;
        m
    };
    let before = if has_before { Some(place(it.mine_before(), &mut below)) } else { None };
    let mine = if has_mine { Some(place(it.mine(), &mut below)) } else { None };
    let chips_y = below + 10;
    let rep = it.repliable();
    let mut chips = [(0, 0); 3];
    let mut y = chips_y;
    if rep {
        // show as many chips as fit without cutting a word; a lone long one is cut
        let mut n = it.quick_n();
        let mut w = [0i32; 3];
        for i in 0..n {
            w[i] = F18.width(it.quick(i)) + 28;
        }
        while n > 1 && w[..n].iter().sum::<i32>() + 8 * (n as i32 - 1) > 340 {
            n -= 1;
        }
        w[0] = w[0].min(340);
        let total: i32 = w[..n].iter().sum::<i32>() + 8 * (n as i32 - 1);
        let mut x = 233 - total / 2;
        for i in 0..n {
            chips[i] = (x, w[i]);
            x += w[i] + 8;
        }
        y += 42 + 14;
    } else {
        y += 20;
    }
    let (reply, dismiss) = if rep && has_mine {
        // lower on the panel, where the round edge is closer: a narrower row, tucked up under the chips
        ((97, y - 8, 220, 52), (325, y - 8, 52))
    } else if rep {
        ((53, y, 290, 60), (353, y, 60))
    } else {
        ((83, y, 300, 56), (0, 0, 0))
    };
    MsgLayout { mine, before, cut, bubble_h, lines, chips_y, chips, n_chips: if rep { chips.iter().filter(|c| c.1 > 0).count() } else { 0 }, reply, dismiss, repliable: rep }
}

fn inside(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

pub enum MsgHit {
    Read,
    Quick(usize),
    Reply,
    Dismiss,
}

pub fn msg_hit(l: &MsgLayout, x: i32, y: i32) -> Option<MsgHit> {
    if l.cut && inside(x, y, (53, BUBBLE_Y, 360, l.bubble_h)) {
        return Some(MsgHit::Read);
    }
    if l.repliable {
        for i in 0..l.n_chips {
            if inside(x, y, (l.chips[i].0, l.chips_y, l.chips[i].1, 42)) {
                return Some(MsgHit::Quick(i));
            }
        }
        if inside(x, y, l.reply) {
            return Some(MsgHit::Reply);
        }
        let (dx, dy, d) = l.dismiss;
        if inside(x, y, (dx, dy, d, d)) {
            return Some(MsgHit::Dismiss);
        }
    } else if inside(x, y, l.reply) {
        return Some(MsgHit::Dismiss);
    }
    None
}

fn pill(api: &Api, (x, y, w, h): (i32, i32, i32, i32), face: Rgb, edge: Option<Rgb>) {
    let mut s = api;
    match edge {
        Some(e) => {
            rrect(&mut s, x, y, w, h, h / 2, e, BG);
            rrect(&mut s, x + 2, y + 2, w - 4, h - 4, h / 2 - 2, face, e);
        }
        None => rrect(&mut s, x, y, w, h, h / 2, face, BG),
    }
}

fn icon_x(api: &Api, cx: i32, cy: i32, r: i32, w: i32, c: Rgb, bg: Rgb) {
    let mut s = api;
    line(&mut s, cx - r, cy - r, cx + r, cy + r, w, c, bg);
    line(&mut s, cx + r, cy - r, cx - r, cy + r, w, c, bg);
}

pub fn message(api: &Api, it: &Item, now: u32) {
    clear(api);
    let mut s = api;
    avatar(api, 233, 58, 26, it, BG);
    let tw = F26.width(it.title()).min(300);
    font::draw_fit(api, &F26, 233 - tw / 2, 114, it.title(), 300, TEXT, BG);
    let m = age_short(it.age_min(now));
    let meta = if it.age_min(now) == 0 { Line::new().s(it.app()).s(" - now") } else { Line::new().s(it.app()).s(" - ").s(m.as_str()).s(" ago") };
    font::draw_centre(api, &F18, 233, 136, meta.as_str(), DIM, BG);
    let l = msg_layout(it);
    rrect(&mut s, 53, BUBBLE_Y, 360, l.bubble_h, 24, FOCUS, BG);
    font::draw_wrapped(api, &F22, 71, BUBBLE_Y + 13 + 21, 27, it.text(), 324, if l.mine.is_some() { 2 } else { 3 }, false, TEXT, FOCUS);
    if let Some((mx, my, mw, mh)) = l.before {
        pill(api, (mx, my, mw, mh), BG, Some(ACC));
        font::draw_fit(api, &F18, mx + 18, my + mh / 2 + cap(&F18) / 2, it.mine_before(), mw - 36, TEXT, BG);
    }
    if let Some((mx, my, mw, mh)) = l.mine {
        rrect(&mut s, mx, my, mw, mh, 20, ACC, BG);
        font::draw_fit(api, &F18, mx + 18, my + mh / 2 + cap(&F18) / 2, it.mine(), mw - 36, ON_ACC, ACC);
    }
    if l.repliable {
        for i in 0..l.n_chips {
            let (x, w) = l.chips[i];
            pill(api, (x, l.chips_y, w, 42), BG, Some(ACC));
            let t = it.quick(i);
            let tw = F18.width(t).min(w - 24);
            font::draw_fit(api, &F18, x + w / 2 - tw / 2, l.chips_y + 21 + cap(&F18) / 2, t, w - 24, TEXT, BG);
        }
        let (x, y, w, h) = l.reply;
        pill(api, l.reply, ACC, None);
        font::draw_centre(api, &F22, x + w / 2, y + h / 2 + cap(&F22) / 2, "Reply", ON_ACC, ACC);
        let (dx, dy, d) = l.dismiss;
        disc(&mut s, dx + d / 2, dy + d / 2, d / 2, Rgb(58, 58, 66), BG);
        disc(&mut s, dx + d / 2, dy + d / 2, d / 2 - 2, CARD, Rgb(58, 58, 66));
        icon_x(api, dx + d / 2, dy + d / 2, 8, 3, TEXT, CARD);
    } else {
        font::draw_centre(api, &F14, 233, l.reply.1 - 8, "Can't reply to this one from the watch", DIM, BG);
        let (x, y, w, h) = l.reply;
        pill(api, l.reply, BG, Some(Rgb(58, 58, 66)));
        font::draw_centre(api, &F18, x + w / 2, y + h / 2 + cap(&F18) / 2, "Dismiss", TEXT, BG);
    }
}

// ---------------------------------------------------------------- reading a long message

pub const READ_ROWS: usize = 7;
pub const READ_REPLY: (i32, i32, i32, i32) = (103, 368, 260, 52);
const READ_MAX: usize = 16;

/// How many lines the whole message takes.
pub fn read_total(it: &Item) -> usize {
    let mut r = [(0u16, 0u16); READ_MAX];
    F22.wrap(it.text(), 324, &mut r).0
}

pub fn read_hit(x: i32, y: i32) -> bool {
    inside(x, y, READ_REPLY)
}

/// The whole message, `READ_ROWS` lines at a time starting at line `off`.
pub fn read(api: &Api, it: &Item, off: usize) {
    clear(api);
    let mut s = api;
    let tw = F22.width(it.title()).min(240);
    font::draw_fit(api, &F22, 233 - tw / 2, 96, it.title(), 240, TEXT, BG);
    let mut r = [(0u16, 0u16); READ_MAX];
    let (n, _) = F22.wrap(it.text(), 324, &mut r);
    rrect(&mut s, 53, 112, 360, 26 + READ_ROWS as i32 * 27, 24, FOCUS, BG);
    let text = it.text();
    for k in 0..READ_ROWS {
        let Some(&(a, b)) = r[..n].get(off + k) else { break };
        font::draw(api, &F22, 71, 112 + 13 + 21 + k as i32 * 27, text[a as usize..b as usize].trim_end(), TEXT, FOCUS);
    }
    if n > READ_ROWS {
        // a thin scroll bar down the right edge of the card
        let track = READ_ROWS as i32 * 27 + 2;
        let th = (track * READ_ROWS as i32 / n as i32).max(16);
        let ty = 123 + (track - th) * off as i32 / (n - READ_ROWS) as i32;
        rrect(&mut s, 402, ty, 4, th, 2, ACC, FOCUS);
        font::draw_centre(api, &F18, 233, 352, "Crown or drag to scroll", DIM, BG);
    }
    let (x, y, w, h) = READ_REPLY;
    if it.repliable() {
        pill(api, READ_REPLY, ACC, None);
        font::draw_centre(api, &F22, x + w / 2, y + h / 2 + cap(&F22) / 2, "Reply", ON_ACC, ACC);
    }
}

// ---------------------------------------------------------------- keyboard

pub const FIELD_RECT: (i32, i32, i32, i32) = (98, 50, 270, 46);
const CHIP_Y: i32 = 104;

pub fn field(api: &Api, d: &Draft) {
    let mut s = api;
    let (x, y, w, h) = FIELD_RECT;
    rrect(&mut s, x, y, w, h, h / 2, LINE, BG);
    rrect(&mut s, x + 1, y + 1, w - 2, h - 2, h / 2 - 1, FIELD, LINE);
    let (tx, avail) = (x + 18, w - 36);
    let base = y + h / 2 + cap(&F18) / 2;
    let end = if d.is_empty() {
        font::draw(api, &F18, tx + 8, base, "Type a reply", DIM, FIELD);
        0
    } else {
        let t = d.text();
        let n = F18.fit_tail(t, avail - 4);
        font::draw(api, &F18, tx, base, &t[t.len() - n..], TEXT, FIELD)
    };
    fill(api, tx + end + 1, y + 11, 2, h - 22, ACC);
}

/// x and width of each suggestion chip, centred as a row.
pub fn chip_rects(chips: &[Chip]) -> [(i32, i32); 3] {
    let mut r = [(0, 0); 3];
    let total: i32 = chips.iter().map(|c| F18.width(c.text()) + 36).sum::<i32>() + 8 * (chips.len() as i32 - 1).max(0);
    let mut x = 233 - total / 2;
    for (i, c) in chips.iter().enumerate() {
        let w = F18.width(c.text()) + 36;
        r[i] = (x, w);
        x += w + 8;
    }
    r
}

pub fn chip_hit(chips: &[Chip], x: i32, y: i32) -> Option<usize> {
    if !(CHIP_Y - 4..CHIP_Y + 40).contains(&y) {
        return None;
    }
    let r = chip_rects(chips);
    (0..chips.len()).find(|&i| x >= r[i].0 - 3 && x < r[i].0 + r[i].1 + 3)
}

pub fn chips(api: &Api, chips: &[Chip]) {
    let mut s = api;
    fill(api, 30, CHIP_Y - 2, 406, 40, BG);
    let r = chip_rects(chips);
    for (i, c) in chips.iter().enumerate() {
        let (x, w) = r[i];
        rrect(&mut s, x, CHIP_Y, w, 36, 18, if i == 0 { ACC } else { LINE }, BG);
        rrect(&mut s, x + 1, CHIP_Y + 1, w - 2, 34, 17, FIELD, if i == 0 { ACC } else { LINE });
        font::draw_centre(api, &F18, x + w / 2, CHIP_Y + 18 + cap(&F18) / 2, c.text(), BODY, FIELD);
    }
}

fn seg(api: &Api, a: (i32, i32), b: (i32, i32), w: i32, c: Rgb, bg: Rgb) {
    let mut s = api;
    line(&mut s, a.0, a.1, b.0, b.1, w, c, bg);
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
    let (cx, cy) = (k.x + k.w / 2, k.y + KEY_H / 2);
    match k.kind {
        Kind::Char(c) => {
            let b = [c];
            let t = core::str::from_utf8(&b).unwrap_or("?");
            font::draw_centre(api, &F22, cx, cy + cap(&F22) / 2, t, fg, face);
        }
        Kind::Space => font::draw_centre(api, &F14, cx, cy + 5, "space", DIM, face),
        Kind::Layer(to) => font::draw_centre(api, &F14, cx, cy + 5, layer_label(to), DIM, face),
        Kind::Shift => {
            let c = if layer == Layer::Upper { ACC } else { DIM };
            seg(api, (cx, cy - 9), (cx - 9, cy + 1), 3, c, face);
            seg(api, (cx, cy - 9), (cx + 9, cy + 1), 3, c, face);
            seg(api, (cx, cy - 7), (cx, cy + 10), 3, c, face);
        }
        Kind::Back => {
            seg(api, (cx - 10, cy), (cx + 10, cy), 3, fg, face);
            seg(api, (cx - 10, cy), (cx - 2, cy - 8), 3, fg, face);
            seg(api, (cx - 10, cy), (cx - 2, cy + 8), 3, fg, face);
        }
        Kind::Send => {
            seg(api, (cx - 10, cy), (cx + 10, cy), 4, fg, face);
            seg(api, (cx + 10, cy), (cx + 1, cy - 9), 4, fg, face);
            seg(api, (cx + 10, cy), (cx + 1, cy + 9), 4, fg, face);
        }
    }
}

pub fn keyboard(api: &Api, keys: &[Key], layer: Layer, d: &Draft, sug: &[Chip]) {
    clear(api);
    field(api, d);
    chips(api, sug);
    for k in keys {
        key(api, k, layer, false);
    }
}

// ---------------------------------------------------------------- results

pub fn sending(api: &Api) {
    clear(api);
    font::draw_centre(api, &F26, 233, 244, "Sending", TEXT, BG);
    font::draw_centre(api, &F14, 233, 276, "through your phone", DIM, BG);
}

pub fn sent(api: &Api, to: &str, app: &str, text: &str, unconfirmed: bool) {
    clear(api);
    let mut s = api;
    disc(&mut s, 233, 148, 70, ACC, BG);
    disc(&mut s, 233, 148, 63, BG, ACC);
    seg(api, (206, 150), (225, 169), 8, ACC, BG);
    seg(api, (225, 169), (262, 126), 8, ACC, BG);
    for (x, y) in [(206, 150), (225, 169), (262, 126)] {
        disc(&mut s, x, y, 4, ACC, ACC);
    }
    font::draw_centre(api, &F26, 233, 262, "Sent", TEXT, BG);
    if unconfirmed {
        font::draw_centre(api, &F18, 233, 292, "Not confirmed by the app", AMBER, BG);
    } else {
        let l = Line::new().s("to ").s(to);
        let l = if app.is_empty() { l } else { l.s(" on ").s(app) };
        let w = F18.width(l.as_str()).min(300);
        font::draw_fit(api, &F18, 233 - w / 2, 292, l.as_str(), 300, DIM, BG);
    }
    rrect(&mut s, 83, 318, 300, 62, 22, FIELD, BG);
    font::draw_wrapped(api, &F18, 101, 318 + 20 + 13, 22, text, 264, 2, true, BODY, FIELD);
}

/// The round back button at the top left, beside the clock. On the watch face's page the crown and the right swipe
/// belong to the watch, so the app needs its own way back. The hit area is larger than the disc.
pub const BACK: (i32, i32, i32, i32) = (36, 78, 56, 56);

pub fn back_btn(api: &Api) {
    let mut s = api;
    disc(&mut s, 64, 106, 19, KEY, BG);
    line(&mut s, 69, 97, 59, 106, 3, TEXT, KEY);
    line(&mut s, 59, 106, 69, 115, 3, TEXT, KEY);
}

pub const RETRY: (i32, i32, i32, i32) = (83, 336, 190, 54);
pub const EDIT: (i32, i32, i32, i32) = (285, 336, 98, 54);

pub fn failed(api: &Api, why: &str) {
    clear(api);
    let mut s = api;
    disc(&mut s, 233, 148, 70, AMBER, BG);
    disc(&mut s, 233, 148, 63, BG, AMBER);
    seg(api, (233, 112), (206, 176), 5, AMBER, BG);
    seg(api, (233, 112), (260, 176), 5, AMBER, BG);
    seg(api, (206, 176), (260, 176), 5, AMBER, BG);
    for (x, y) in [(233, 112), (206, 176), (260, 176)] {
        disc(&mut s, x, y, 3, AMBER, AMBER);
    }
    seg(api, (233, 132), (233, 152), 5, AMBER, BG);
    fill(api, 230, 160, 6, 6, AMBER);
    font::draw_centre(api, &F22, 233, 250, "Couldn't send", TEXT, BG);
    font::draw_wrapped(api, &F18, 73, 282, 22, why, 320, 2, true, DIM, BG);
    pill(api, RETRY, ACC, None);
    font::draw_centre(api, &F18, RETRY.0 + RETRY.2 / 2, RETRY.1 + 27 + cap(&F18) / 2, "Retry", ON_ACC, ACC);
    pill(api, EDIT, BG, Some(Rgb(58, 58, 66)));
    font::draw_centre(api, &F18, EDIT.0 + EDIT.2 / 2, EDIT.1 + 27 + cap(&F18) / 2, "Edit", TEXT, BG);
}

pub fn in_rect(x: i32, y: i32, r: (i32, i32, i32, i32)) -> bool {
    inside(x, y, r)
}
