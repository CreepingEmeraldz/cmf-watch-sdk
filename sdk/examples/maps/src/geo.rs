//! Draws the map into a strip of the screen at a time: anti-aliased roads and route, and your position. The
//! framebuffer is 434 KB, far more than an app may hold, so the screen is built in bands and blitted one by one.
//! Fixed point only (the watch has no FPU); world units are metres, screen units 1/16 px.

use crate::proto::{self, AREA_PARK, AREA_WATER, Geo, Label, WAY_CREEK, WAY_MAJOR, WAY_MINOR, WAY_PATH, WAY_ROUTE};
use cmf_wp2_ui::color::Rgb;
use cmf_wp2_ui::motion::{Q14, cos, isqrt, sin};

pub const W: i32 = 466;
/// Rows built at a time: the buffer is `W * BAND_H * 2` bytes of the app's 128 KiB.
pub const BAND_H: i32 = 8;

pub const GROUND: Rgb = Rgb(6, 8, 10);
pub const PARK: Rgb = Rgb(17, 42, 28);
pub const WATER: Rgb = Rgb(14, 40, 68);
pub const CREEK: Rgb = Rgb(30, 74, 118);
pub const PATH: Rgb = Rgb(52, 50, 42);
pub const MINOR: Rgb = Rgb(50, 55, 64);
pub const MAJOR: Rgb = Rgb(88, 95, 108);
pub const ROUTE: Rgb = Rgb(94, 234, 212);
/// The part of the route you have already driven.
/// The place you are going to.
pub const DEST: Rgb = Rgb(255, 99, 92);
pub const PASSED: Rgb = Rgb(44, 98, 94);

/// Degrees to sin and cos in Q14.
pub fn sin_cos(deg: i32) -> (i32, i32) {
    sin_cos16(deg * 16)
}

/// The same for an angle in 1/16 degrees, so a turning map moves in small steps.
pub fn sin_cos16(deg16: i32) -> (i32, i32) {
    let a = (deg16.rem_euclid(360 * 16) as i64 * 65536 / (360 * 16)) as u16;
    (sin(a), cos(a))
}

/// World to screen: the point (`ax`, `ay`) metres lands on pixel (`cx`, `cy`), the map turned so `deg` (a heading,
/// clockwise from north) points up, `scale` in 1/256 px per metre.
#[derive(Clone, Copy)]
pub struct View {
    pub cx: i32,
    pub cy: i32,
    pub ax: i32,
    pub ay: i32,
    /// A part of a metre on top of (`ax`, `ay`), in 1/16 m.
    pub fx: i32,
    pub fy: i32,
    pub s: i32,
    pub c: i32,
    pub scale: i32,
}

impl View {
    pub fn new(cx: i32, cy: i32, ax: i32, ay: i32, deg: i32, scale: i32) -> View {
        let (s, c) = sin_cos(deg);
        View { cx, cy, ax, ay, fx: 0, fy: 0, s, c, scale }
    }

    /// Anchored at (`x16`, `y16`) in 1/16 m, turned by `deg16` in 1/16 degrees.
    pub fn smooth(cx: i32, cy: i32, x16: i32, y16: i32, deg16: i32, scale: i32) -> View {
        let (s, c) = sin_cos16(deg16);
        View { cx, cy, ax: x16 >> 4, ay: y16 >> 4, fx: x16 & 15, fy: y16 & 15, s, c, scale }
    }

    /// The point of the world (whole metres) under screen pixel (`sx`, `sy`).
    pub fn world(&self, sx: i32, sy: i32) -> (i32, i32) {
        let right = ((sx - self.cx) as i64 * 256) / self.scale as i64; // metres
        let up = ((self.cy - sy) as i64 * 256) / self.scale as i64;
        let dx = (right * self.c as i64 + up * self.s as i64) >> 14;
        let dy = (up * self.c as i64 - right * self.s as i64) >> 14;
        (self.ax + ((self.fx as i64 + dx * 16) >> 4) as i32, self.ay + ((self.fy as i64 + dy * 16) >> 4) as i32)
    }

    /// Screen position in 1/16 px of a point given in 1/16 m.
    pub fn at16(&self, x16: i32, y16: i32) -> (i32, i32) {
        let (dx, dy) = ((x16 - self.ax * 16 - self.fx) as i64, (y16 - self.ay * 16 - self.fy) as i64);
        let right = ((dx * self.c as i64 - dy * self.s as i64) >> 14) as i32;
        let up = ((dx * self.s as i64 + dy * self.c as i64) >> 14) as i32;
        (self.cx * 16 + (right * self.scale >> 8), self.cy * 16 - (up * self.scale >> 8))
    }

    /// Screen position in 1/16 px.
    pub fn at(&self, x: i32, y: i32) -> (i32, i32) {
        let (dx, dy) = (x - self.ax, y - self.ay);
        let right = ((dx * self.c - dy * self.s) >> 10) - ((self.fx * self.c - self.fy * self.s) >> 14); // metres * 16
        let up = ((dx * self.s + dy * self.c) >> 10) - ((self.fx * self.s + self.fy * self.c) >> 14);
        (self.cx * 16 + (right * self.scale >> 8), self.cy * 16 - (up * self.scale >> 8))
    }

    /// Screen position in whole pixels.
    #[allow(dead_code)]
    pub fn px(&self, x: i32, y: i32) -> (i32, i32) {
        let (a, b) = self.at(x, y);
        ((a + 8) >> 4, (b + 8) >> 4)
    }
}

/// `a` over `b`, 0..=16 of `a`.
#[inline]
fn mix(b: u16, a: u16, t: i32) -> u16 {
    if t <= 0 {
        return b;
    }
    if t >= 16 {
        return a;
    }
    let (br, bg, bb) = ((b >> 11) as i32, ((b >> 5) & 63) as i32, (b & 31) as i32);
    let (ar, ag, ab) = ((a >> 11) as i32, ((a >> 5) & 63) as i32, (a & 31) as i32);
    let r = br + ((ar - br) * t >> 4);
    let g = bg + ((ag - bg) * t >> 4);
    let bl = bb + ((ab - bb) * t >> 4);
    ((r << 11) | (g << 5) | bl) as u16
}

/// Most points an outline has.
pub const AREA_POINTS: usize = 64;

/// A band of the picture: `rows` rows from screen row `y0`.
pub struct Band<'a> {
    pub px: &'a mut [u16],
    pub y0: i32,
    pub rows: i32,
}

impl Band<'_> {
    pub fn fill(&mut self, c: Rgb) {
        self.px[..(W * self.rows) as usize].fill(c.rgb565());
    }

    /// Thick line with round ends, `hw` the half width in 1/16 px.
    pub fn seg(&mut self, a: (i32, i32), b: (i32, i32), hw: i32, c: Rgb) {
        let (lo_y, hi_y) = (a.1.min(b.1) - hw - 16, a.1.max(b.1) + hw + 16);
        let (lo_x, hi_x) = (a.0.min(b.0) - hw - 16, a.0.max(b.0) + hw + 16);
        if hi_y < self.y0 * 16 || lo_y >= (self.y0 + self.rows) * 16 || hi_x < 0 || lo_x >= W * 16 {
            return;
        }
        let c = c.rgb565();
        let (y_from, y_to) = ((lo_y >> 4).max(self.y0), (hi_y >> 4).min(self.y0 + self.rows - 1));
        let (x_from, x_to) = ((lo_x >> 4).max(0), (hi_x >> 4).min(W - 1));
        let (abx, aby) = (b.0 - a.0, b.1 - a.1);
        let len2 = abx * abx + aby * aby;
        let len = isqrt(len2);
        let reach = hw + 8;
        for y in y_from..=y_to {
            let row = ((y - self.y0) * W) as usize;
            for x in x_from..=x_to {
                let (px, py) = (x * 16 + 8 - a.0, y * 16 + 8 - a.1);
                let dot = px * abx + py * aby;
                let d = if len2 == 0 || dot <= 0 {
                    isqrt(px * px + py * py)
                } else if dot >= len2 {
                    let (qx, qy) = (px - abx, py - aby);
                    isqrt(qx * qx + qy * qy)
                } else {
                    let cross = (px * aby - py * abx).abs();
                    if cross >= reach * len {
                        continue;
                    }
                    cross / len
                };
                let t = reach - d;
                if t > 0 {
                    let i = row + x as usize;
                    self.px[i] = mix(self.px[i], c, t.min(16));
                }
            }
        }
    }

    /// Fills the closed outline through `p` (1/16 px), even-odd, a row at a time.
    pub fn poly(&mut self, p: &[(i32, i32)], c: Rgb) {
        if p.len() < 3 {
            return;
        }
        let lo = p.iter().map(|q| q.1).min().unwrap_or(0) >> 4;
        let hi = p.iter().map(|q| q.1).max().unwrap_or(0) >> 4;
        let c = c.rgb565();
        for y in lo.max(self.y0)..=hi.min(self.y0 + self.rows - 1) {
            let mid = y * 16 + 8;
            let mut xs = [0i32; AREA_POINTS];
            let mut n = 0;
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                if (a.1 <= mid) != (b.1 <= mid) && n < xs.len() {
                    xs[n] = a.0 + ((b.0 - a.0) as i64 * (mid - a.1) as i64 / (b.1 - a.1) as i64) as i32;
                    n += 1;
                }
            }
            // insertion sort: a row crosses a handful of edges, and the library sort costs kilobytes of the app
            for i in 1..n {
                let mut j = i;
                while j > 0 && xs[j - 1] > xs[j] {
                    xs.swap(j - 1, j);
                    j -= 1;
                }
            }
            let row = ((y - self.y0) * W) as usize;
            for s in xs[..n].chunks_exact(2) {
                let (from, to) = (((s[0] + 7) >> 4).clamp(0, W), ((s[1] + 7) >> 4).clamp(0, W));
                if to > from {
                    self.px[row + from as usize..row + to as usize].fill(c);
                }
            }
        }
    }

    /// Soft disc, radius `r` in 1/16 px, `t` of 16 opaque.
    pub fn disc(&mut self, at: (i32, i32), r: i32, c: Rgb, t: i32) {
        let c = c.rgb565();
        let (y_from, y_to) = (((at.1 - r - 16) >> 4).max(self.y0), ((at.1 + r + 16) >> 4).min(self.y0 + self.rows - 1));
        let (x_from, x_to) = (((at.0 - r - 16) >> 4).max(0), ((at.0 + r + 16) >> 4).min(W - 1));
        for y in y_from..=y_to {
            let row = ((y - self.y0) * W) as usize;
            for x in x_from..=x_to {
                let (dx, dy) = (x * 16 + 8 - at.0, y * 16 + 8 - at.1);
                let d = isqrt(dx * dx + dy * dy);
                let cov = (r + 8 - d).clamp(0, 16);
                if cov > 0 {
                    let i = row + x as usize;
                    self.px[i] = mix(self.px[i], c, cov * t >> 4);
                }
            }
        }
    }

    /// Triangle with a flat tint (no edge smoothing), `t` of 16 opaque.
    pub fn tri(&mut self, p: [(i32, i32); 3], c: Rgb, t: i32) {
        let c = c.rgb565();
        let lo = p.iter().map(|q| q.1).min().unwrap_or(0) >> 4;
        let hi = p.iter().map(|q| q.1).max().unwrap_or(0) >> 4;
        let (x_lo, x_hi) = (p.iter().map(|q| q.0).min().unwrap_or(0) >> 4, p.iter().map(|q| q.0).max().unwrap_or(0) >> 4);
        let edge = |a: (i32, i32), b: (i32, i32), q: (i32, i32)| (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0);
        for y in lo.max(self.y0)..=hi.min(self.y0 + self.rows - 1) {
            let row = ((y - self.y0) * W) as usize;
            for x in x_lo.max(0)..=x_hi.min(W - 1) {
                let q = (x * 16 + 8, y * 16 + 8);
                let (e0, e1, e2) = (edge(p[0], p[1], q), edge(p[1], p[2], q), edge(p[2], p[0], q));
                if (e0 >= 0 && e1 >= 0 && e2 >= 0) || (e0 <= 0 && e1 <= 0 && e2 <= 0) {
                    let i = row + x as usize;
                    self.px[i] = mix(self.px[i], c, t);
                }
            }
        }
    }
}

/// Half widths in 1/16 px at scale 1 px per metre; they grow a little when zoomed in and never vanish.
fn widths(scale: i32) -> (i32, i32, i32, i32) {
    let k = (scale * 3 / 8 + 192).clamp(128, 448); // 0.5 .. 1.75 of the base width, by scale
    let w = |base: i32| (base * k / 256).max(10);
    (w(24), w(52), w(86), w(60))
}

pub struct Scene<'a> {
    pub view: View,
    pub geo: &'a Geo,
    /// The route as the detailed ways (following) or the whole overview line.
    pub overview: bool,
    pub route: bool,
    /// Leave out the smallest streets: the watch is too slow to draw them while the map moves.
    pub lite: bool,
    /// How many segments of the route lie behind you (they are drawn dim).
    /// Segments of the route behind you, and how far along the next one you are (0..=256).
    pub passed: (usize, i32),
    /// The end of the route, metres.
    pub dest: Option<(i32, i32)>,
    /// You: where, and which way you face on the screen (degrees clockwise from up).
    pub me: Option<((i32, i32), i32)>,
}

pub fn render(band: &mut Band, sc: &Scene) {
    band.fill(GROUND);
    let v = &sc.view;
    let (minor, major, casing, route) = widths(v.scale);
    let ways = sc.geo.ways();
    for (want, col) in [(AREA_PARK, PARK), (AREA_WATER, WATER)] {
        proto::for_each_record(ways, |k, pts| {
            if k != want {
                return;
            }
            let mut p = [(0, 0); AREA_POINTS];
            let mut n = 0;
            for (q, m) in p.iter_mut().zip(pts) {
                *q = v.at(m.0, m.1);
                n += 1;
            }
            band.poly(&p[..n], col);
        });
    }
    let thin = (minor * 2 / 3).max(10);
    for (want, hw, col) in [(WAY_CREEK, minor, CREEK), (WAY_PATH, thin, PATH), (WAY_MINOR, minor, MINOR), (WAY_MAJOR, major, MAJOR)] {
        if sc.lite && matches!(want, WAY_MINOR | WAY_PATH) {
            continue;
        }
        proto::for_each_segment(ways, |k, a, b| {
            if k == want {
                band.seg(v.at(a.0, a.1), v.at(b.0, b.1), hw, col);
            }
        });
    }
    if sc.route {
        if sc.overview {
            let pts = sc.geo.overview();
            for pass in 0..2 {
                for (i, w) in pts.windows(2).enumerate() {
                    let (a, b) = (v.at(w[0].0 as i32 * 8, w[0].1 as i32 * 8), v.at(w[1].0 as i32 * 8, w[1].1 as i32 * 8));
                    if pass == 0 {
                        band.seg(a, b, casing, GROUND);
                    } else {
                        route_seg(band, a, b, route, i, sc.passed);
                    }
                }
            }
        } else {
            for pass in 0..2 {
                let mut i = 0;
                proto::for_each_segment(ways, |k, a, b| {
                    if k == WAY_ROUTE {
                        let (a, b) = (v.at(a.0, a.1), v.at(b.0, b.1));
                        if pass == 0 {
                            band.seg(a, b, casing, GROUND);
                        } else {
                            route_seg(band, a, b, route, i, sc.passed);
                        }
                        i += 1;
                    }
                });
            }
        }
    }
    if let Some((x, y)) = sc.dest {
        // a map pin: the point is the place, the round head sits above it, always upright on the screen
        let tip = v.at(x, y);
        const R: i32 = 13 * 16;
        const H: i32 = 29 * 16;
        const N: i32 = 16;
        let head = (tip.0, tip.1 - H);
        for (grow, col) in [(24, Rgb(16, 16, 20)), (0, DEST)] {
            for k in 0..=N {
                let c = (head.0, head.1 + H * k / N);
                band.disc(c, (R * (N - k) / N).max(20) + grow, col, 16);
            }
        }
        band.disc(head, 5 * 16, Rgb(255, 255, 255), 16);
    }
    if let Some((at, face)) = sc.me {
        let (s, c) = sin_cos(face);
        // a cone fanning out ahead of you
        let pt = |len: i32, side: i32| (at.0 + (len * s + side * c) * 16 / Q14, at.1 - (len * c - side * s) * 16 / Q14);
        band.tri([at, pt(74, -30), pt(74, 30)], ROUTE, 5);
        band.disc(at, 15 * 16, Rgb(0, 0, 0), 8);
        band.disc(at, 11 * 16, ROUTE, 16);
        band.disc(at, 7 * 16, Rgb(255, 255, 255), 16);
    }
}

/// One segment of the route line: dim behind you, bright ahead, split where you are on it.
fn route_seg(band: &mut Band<'_>, a: (i32, i32), b: (i32, i32), width: i32, i: usize, passed: (usize, i32)) {
    if i < passed.0 {
        band.seg(a, b, width, PASSED);
    } else if i > passed.0 {
        band.seg(a, b, width, ROUTE);
    } else {
        let p = (a.0 + (b.0 - a.0) * passed.1 / 256, a.1 + (b.1 - a.1) * passed.1 / 256);
        band.seg(a, p, width, PASSED);
        band.seg(p, b, width, ROUTE);
    }
}

/// Squared distance from (px, py) to the segment a-b, metres, and how far along it the nearest point is (0..=256).
fn seg_d2(px: i64, py: i64, a: (i64, i64), b: (i64, i64)) -> (i64, i32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0 { 0 } else { (((px - a.0) * dx + (py - a.1) * dy) * 256 / len2).clamp(0, 256) };
    let (cx, cy) = (a.0 + dx * t / 256, a.1 + dy * t / 256);
    ((px - cx) * (px - cx) + (py - cy) * (py - cy), t as i32)
}

/// How many segments of the route (in the detailed ways) are behind the position (x, y) in metres: the ones before
/// the segment you are nearest to.
pub fn route_passed(ways: &[u8], x: i32, y: i32) -> (usize, i32) {
    let (mut i, mut best, mut at, mut frac) = (0usize, i64::MAX, 0usize, 0);
    proto::for_each_segment(ways, |k, a, b| {
        if k == WAY_ROUTE {
            let (d, t) = seg_d2(x as i64, y as i64, (a.0 as i64, a.1 as i64), (b.0 as i64, b.1 as i64));
            if d < best {
                (best, at, frac) = (d, i, t);
            }
            i += 1;
        }
    });
    (at, frac)
}

/// The same for the overview line (points in 8 m units).
pub fn overview_passed(pts: &[(i16, i16)], x: i32, y: i32) -> (usize, i32) {
    let (mut best, mut at, mut frac) = (i64::MAX, 0usize, 0);
    for (i, w) in pts.windows(2).enumerate() {
        let (d, t) = seg_d2(x as i64, y as i64, (w[0].0 as i64 * 8, w[0].1 as i64 * 8), (w[1].0 as i64 * 8, w[1].1 as i64 * 8));
        if d < best {
            (best, at, frac) = (d, i, t);
        }
    }
    (at, frac)
}

/// Most names on the screen at once.
pub const SHOWN_MAX: usize = 5;

/// A screen rectangle: x, y, width, height.
pub type Rect = (i32, i32, i32, i32);

fn overlap(a: Rect, b: Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Which names to draw and where their chips go: in the order they came, only those wholly on the round screen and
/// clear of what is already there (`avoid`) and of each other. `width` measures a name in px.
pub fn place_labels(view: &View, labels: &[Label], avoid: &[Rect], width: impl Fn(&str) -> i32) -> ([(usize, Rect); SHOWN_MAX], usize) {
    let mut out = [(0usize, (0, 0, 0, 0)); SHOWN_MAX];
    let mut n = 0;
    for (i, l) in labels.iter().enumerate() {
        if n == SHOWN_MAX {
            break;
        }
        let (x, y) = view.px(l.x as i32, l.y as i32);
        let (w, h) = (width(l.name()) + 16, 24);
        let r = (x - w / 2, y - h / 2, w, h);
        let on_screen = [(r.0, r.1), (r.0 + w, r.1), (r.0, r.1 + h), (r.0 + w, r.1 + h)]
            .iter()
            .all(|&(cx, cy)| (cx - 233) * (cx - 233) + (cy - 233) * (cy - 233) <= 222 * 222);
        if on_screen && !avoid.iter().any(|&a| overlap(a, r)) && !out[..n].iter().any(|&(_, a)| overlap(a, r)) {
            out[n] = (i, r);
            n += 1;
        }
    }
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_undoes_at() {
        for deg in [0, 37, 90, 200] {
            let v = View::new(233, 300, 120, -40, deg, 256);
            let (sx, sy) = v.px(150, 10);
            let (x, y) = v.world(sx, sy);
            assert!((x - 150).abs() <= 1 && (y - 10).abs() <= 1, "{deg}: {x},{y}");
        }
    }

    #[test]
    fn heading_turns_the_map_so_it_points_up() {
        // facing north: a point north of you is above, east is to the right
        let v = View::new(233, 300, 0, 0, 0, 256);
        assert_eq!(v.px(0, 100), (233, 200));
        assert_eq!(v.px(100, 0), (333, 300));
        // facing east: east is now up, north is to the left
        let v = View::new(233, 300, 0, 0, 90, 256);
        let (x, y) = v.px(100, 0);
        assert!((x - 233).abs() <= 1 && (y - 200).abs() <= 1, "{x},{y}");
        let (x, y) = v.px(0, 100);
        assert!((x - 133).abs() <= 1 && (y - 300).abs() <= 1, "{x},{y}");
        // facing south: upside down
        let v = View::new(233, 300, 0, 0, 180, 256);
        let (x, y) = v.px(0, 100);
        assert!((x - 233).abs() <= 1 && (y - 400).abs() <= 1, "{x},{y}");
    }

    #[test]
    fn scale_zooms_about_the_anchor() {
        let v = View::new(233, 233, 50, 50, 0, 128);
        assert_eq!(v.px(50, 50), (233, 233));
        assert_eq!(v.px(250, 50), (333, 233));
    }

    #[test]
    fn a_line_paints_its_pixels_and_only_those() {
        let mut buf = vec![0u16; (W * 16) as usize];
        let mut b = Band { px: &mut buf, y0: 32, rows: 16 };
        b.fill(GROUND);
        // horizontal line through the middle of row 40, 6 px wide
        b.seg((100 * 16, 40 * 16 + 8), (200 * 16, 40 * 16 + 8), 48, ROUTE);
        let at = |x: i32, y: i32| buf[((y - 32) * W + x) as usize];
        assert_eq!(at(150, 40), ROUTE.rgb565());
        assert_eq!(at(150, 38), ROUTE.rgb565());
        assert_eq!(at(150, 36), GROUND.rgb565());
        assert_eq!(at(150, 44), GROUND.rgb565());
        assert_eq!(at(50, 40), GROUND.rgb565());
        // a rounded end reaches a little past the end point
        assert_ne!(at(202, 40), GROUND.rgb565());
        assert_eq!(at(210, 40), GROUND.rgb565());
    }

    #[test]
    fn bands_join_up_seamlessly() {
        let whole = |y0: i32, rows: i32| {
            let mut buf = vec![0u16; (W * rows) as usize];
            let mut b = Band { px: &mut buf, y0, rows };
            b.fill(GROUND);
            b.seg((20 * 16, 10 * 16), (300 * 16, 90 * 16), 60, MAJOR);
            b.disc((200 * 16, 50 * 16), 150, ROUTE, 16);
            buf
        };
        let full = whole(0, 96);
        for y0 in (0..96).step_by(16) {
            let part = whole(y0, 16);
            assert_eq!(&full[(y0 * W) as usize..((y0 + 16) * W) as usize], &part[..], "band at {y0}");
        }
    }

    #[test]
    fn an_outline_is_filled_inside_only() {
        let mut buf = vec![0u16; (W * 16) as usize];
        let mut b = Band { px: &mut buf, y0: 0, rows: 16 };
        b.fill(GROUND);
        // a square that runs off the left of the screen
        b.poly(&[(-100, 2 * 16), (50 * 16, 2 * 16), (50 * 16, 12 * 16), (-100, 12 * 16)], PARK);
        let at = |x: i32, y: i32| buf[(y * W + x) as usize];
        assert_eq!((at(0, 2), at(49, 11)), (PARK.rgb565(), PARK.rgb565()));
        assert_eq!((at(50, 5), at(10, 1), at(10, 12)), (GROUND.rgb565(), GROUND.rgb565(), GROUND.rgb565()));
    }

    #[test]
    fn names_that_clash_or_leave_the_screen_are_left_out() {
        let v = View::new(233, 233, 0, 0, 0, 256);
        let at = |x: i16, y: i16| {
            let mut s = proto::Store::new();
            let mut m = vec![b'w', 0];
            m.extend(x.to_le_bytes());
            m.extend(y.to_le_bytes());
            m.extend(b"Elm Street");
            s.apply(&proto::parse(&m).unwrap());
            s.apply(&proto::parse(b"e").unwrap());
            s.live.labels()[0]
        };
        let labels = [at(0, 100), at(10, 105), at(0, -100), at(220, 0), at(0, 0)];
        let puck = (213, 213, 40, 40);
        let (got, n) = place_labels(&v, &labels, &[puck], |_| 90);
        assert_eq!(got[..n].iter().map(|g| g.0).collect::<Vec<_>>(), vec![0, 2]);
    }

    #[test]
    fn disc_and_tri_cover_their_centre() {
        let mut buf = vec![0u16; (W * 16) as usize];
        let mut b = Band { px: &mut buf, y0: 0, rows: 16 };
        b.fill(GROUND);
        b.disc((100 * 16 + 8, 8 * 16 + 8), 5 * 16, ROUTE, 16);
        assert_eq!(buf[(8 * W + 100) as usize], ROUTE.rgb565());
        assert_eq!(buf[(8 * W + 108) as usize], GROUND.rgb565());
        let mut b = Band { px: &mut buf, y0: 0, rows: 16 };
        b.tri([(300 * 16, 0), (320 * 16, 15 * 16), (280 * 16, 15 * 16)], ROUTE, 16);
        assert_eq!(buf[(10 * W + 300) as usize], ROUTE.rgb565());
        assert_eq!(buf[(2 * W + 250) as usize], GROUND.rgb565());
    }
}
