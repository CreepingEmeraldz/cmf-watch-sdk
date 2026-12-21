//! Smooth movement between GPS fixes. The phone sends a position about once a second; drawn as it
//! arrives the map would jump every few metres. Instead the watch keeps a drawn position that keeps
//! moving at the last speed and heading, and is eased toward where the newest fix says you are.

use crate::geo::{sin_cos, sin_cos16};
use crate::proto::Store;

/// Fixes older than this are no longer extrapolated (the phone lost its signal, or it is stopped).
const STALE_MS: u32 = 3500;
/// The drawn position closes on the extrapolated fix with this time constant.
const EASE_MS: i32 = 800;
/// Further away than this (m) the drawn position jumps instead of gliding.
const SNAP_M: i32 = 60;
/// The map turns toward the new heading at most this fast, degrees per second.
const TURN_RATE: i32 = 120;
const TURN_EASE_MS: i32 = 300;

/// 1/256 m moved in `dt` ms at `kmh`, heading `deg`.
pub fn advance(kmh: i32, deg: i32, dt: i32) -> (i32, i32) {
    let d = kmh as i64 * dt as i64 * 16 / 225;
    let (s, c) = sin_cos(deg);
    ((d * s as i64 >> 14) as i32, (d * c as i64 >> 14) as i32)
}

/// Heading and speed worked out from the watch's own GPS fixes (the watch GPS gives positions only). Nothing here is
/// ever sent anywhere or kept: only the course is.
pub struct Course {
    anchor: Option<(i32, i32, u32)>,
    pub hdg: u16,
    pub kmh: u8,
    at: u32,
    have: bool,
}

/// A course older than this is no longer trusted (ms).
const COURSE_FRESH_MS: u32 = 12_000;
/// Moved at least this far (cm) since the anchor fix for a new course; GPS wanders a few metres standing still.
const COURSE_MIN_CM: i64 = 600;
/// Standing within that for this long means stopped (ms).
const COURSE_STILL_MS: u32 = 10_000;

/// Bearing of (east `dx`, north `dy`), clockwise from north, whole degrees (CORDIC, about 0.1 degree).
pub fn bearing(dx: i64, dy: i64) -> u16 {
    const ATAN: [i64; 12] = [2880, 1700, 898, 456, 229, 115, 57, 29, 14, 7, 4, 2]; // atan(2^-i) in 1/64 degree
    let (mut x, mut y, mut a) = (dy, dx, 0i64);
    if x < 0 {
        // turn half way round first so the iteration converges
        x = -x;
        y = -y;
        a = 180 * 64;
    }
    let mut z = 0i64;
    for (i, t) in ATAN.iter().enumerate() {
        let (nx, ny) = if y > 0 { (x + (y >> i), y - (x >> i)) } else { (x - (y >> i), y + (x >> i)) };
        z += if y > 0 { *t } else { -*t };
        (x, y) = (nx, ny);
    }
    (((a + z + 32) / 64).rem_euclid(360)) as u16
}

impl Course {
    pub const fn new() -> Course {
        Course { anchor: None, hdg: 0, kmh: 0, at: 0, have: false }
    }

    /// A GPS fix (1e-7 degrees) read at `now`.
    pub fn feed(&mut self, lat_e7: i32, lon_e7: i32, now: u32) {
        let Some((alat, alon, at)) = self.anchor else {
            self.anchor = Some((lat_e7, lon_e7, now));
            return;
        };
        let dt = now.wrapping_sub(at);
        // 1e-7 degree is 1.1132 cm
        let (_, cos) = sin_cos16((lat_e7 as i64 * 16 / 10_000_000) as i32);
        let dy = (lat_e7 as i64 - alat as i64) * 11132 / 10000;
        let dx = (lon_e7 as i64 - alon as i64) * 11132 / 10000 * cos as i64 >> 14;
        let d = (dx * dx + dy * dy).isqrt();
        if d >= COURSE_MIN_CM && dt > 0 {
            self.hdg = bearing(dx, dy);
            self.kmh = (d * 36 / dt as i64).clamp(0, 255) as u8;
            self.at = now;
            self.have = true;
            self.anchor = Some((lat_e7, lon_e7, now));
        } else if dt >= COURSE_STILL_MS {
            self.kmh = 0;
            self.at = now;
            self.anchor = Some((lat_e7, lon_e7, now));
        }
    }

    /// (heading, km/h) while the course is recent and the watch is moving.
    pub fn moving(&self, now: u32) -> Option<(u16, u8)> {
        (self.have && self.kmh >= 2 && now.wrapping_sub(self.at) < COURSE_FRESH_MS).then_some((self.hdg, self.kmh))
    }
}

pub struct Glide {
    pub course: Course,
    /// Where the map is drawn, in 1/256 m from the phone's origin.
    pub x: i32,
    pub y: i32,
    /// The heading it is drawn with, in 1/16 degree.
    pub h: i32,
    valid: bool,
    last: u32,
    fix_at: u32,
    seen_pos: u8,
    seen_map: u8,
    seen_turn: u8,
    /// Where the turn distance was measured from, 1/256 m.
    base: (i32, i32),
}

impl Glide {
    pub const fn new() -> Glide {
        Glide { course: Course::new(), x: 0, y: 0, h: 0, valid: false, last: 0, fix_at: 0, seen_pos: 0, seen_map: 0, seen_turn: 0, base: (0, 0) }
    }

    /// Forget where we were: the next look starts from the newest fix.
    pub fn reset(&mut self) {
        self.valid = false;
    }

    /// Notes what the phone has sent since the last look.
    pub fn fix(&mut self, st: &Store, now: u32) {
        if !self.valid || st.map_seq != self.seen_map {
            (self.x, self.y, self.h) = (st.x * 256, st.y * 256, st.hdg as i32 * 16);
            self.valid = true;
            self.last = now;
            self.fix_at = now;
            self.seen_pos = st.pos_seq;
            self.seen_map = st.map_seq;
            self.seen_turn = st.turn_seq;
            self.base = (st.x * 256, st.y * 256);
            return;
        }
        if st.pos_seq != self.seen_pos {
            self.seen_pos = st.pos_seq;
            self.fix_at = now;
        }
        if st.turn_seq != self.seen_turn {
            self.seen_turn = st.turn_seq;
            self.base = (st.x * 256, st.y * 256);
        }
    }

    /// Moves the drawn position on to `now`. True while it is still changing, so more frames are needed.
    pub fn step(&mut self, st: &Store, now: u32) -> bool {
        self.fix(st, now);
        let dt = (now.wrapping_sub(self.last) as i32).clamp(0, 500);
        self.last = now;
        let age = now.wrapping_sub(self.fix_at).min(STALE_MS * 4);
        let fresh = age < STALE_MS;
        // the watch's own GPS knows which way it points as soon as you walk; the phone only says so at driving speed
        let (spd, hdg) = match self.course.moving(now) {
            Some((h, k)) => ((st.speed as i32).max(k as i32), h as i32),
            None => (st.speed as i32, st.hdg as i32),
        };
        let (ex, ey) = if fresh { advance(spd, hdg, age as i32) } else { (0, 0) };
        let (tx, ty) = (st.x * 256 + ex, st.y * 256 + ey);
        if fresh {
            let (mx, my) = advance(spd, hdg, dt);
            self.x += mx;
            self.y += my;
        }
        let (rx, ry) = (tx - self.x, ty - self.y);
        let far = SNAP_M * 256;
        if rx.abs() > far || ry.abs() > far {
            (self.x, self.y) = (tx, ty);
        } else {
            let k = dt.min(EASE_MS);
            self.x += rx * k / EASE_MS;
            self.y += ry * k / EASE_MS;
        }
        let (rx, ry) = (tx - self.x, ty - self.y);

        let want = hdg * 16;
        let diff = (want - self.h + 360 * 8).rem_euclid(360 * 16) - 360 * 8;
        let max = TURN_RATE * 16 * dt / 1000;
        let mut stepd = diff * dt.min(TURN_EASE_MS) / TURN_EASE_MS;
        stepd = stepd.clamp(-max, max);
        if diff.abs() <= 8 {
            self.h = want;
        } else {
            self.h = (self.h + stepd).rem_euclid(360 * 16);
        }
        let turning = (want - self.h).rem_euclid(360 * 16) != 0;
        (fresh && spd > 0) || turning || rx.abs() > 64 || ry.abs() > 64
    }

    /// Metres left to a turn that was `dist` m away when its message was sent, counted down as we move.
    pub fn countdown(&self, dist: u16) -> u16 {
        let (dx, dy) = ((self.x - self.base.0) as i64, (self.y - self.base.1) as i64);
        let moved = (dx * dx + dy * dy).isqrt() / 256;
        (dist as i64 - moved).max(0) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{self, Store};

    fn pos(st: &mut Store, x: i16, y: i16, h: u16, s: u8) {
        let mut m = [b'p', 0, 0, 0, 0, 0, 0, s];
        m[1..3].copy_from_slice(&x.to_le_bytes());
        m[3..5].copy_from_slice(&y.to_le_bytes());
        m[5..7].copy_from_slice(&h.to_le_bytes());
        st.apply(&proto::parse(&m).unwrap());
    }

    #[test]
    fn bearing_matches_the_compass() {
        for (dx, dy, want) in [(0, 100, 0), (100, 0, 90), (0, -100, 180), (-100, 0, 270), (100, 100, 45), (-100, 100, 315), (100, -100, 135), (-173, -100, 240)] {
            let b = bearing(dx, dy) as i32;
            assert!(((b - want + 540) % 360 - 180).abs() <= 1, "{dx},{dy}: {b} vs {want}");
        }
    }

    fn walk(c: &mut Course, secs: u32, north_e7: i32, east_e7: i32) {
        let (mut lat, mut lon) = (-338_700_000, 1_512_100_000);
        for s in 0..=secs {
            c.feed(lat + north_e7 * s as i32, lon + east_e7 * s as i32, s * 1000);
        }
        let _ = (&mut lat, &mut lon);
    }

    #[test]
    fn walking_gives_a_heading_from_the_watch_gps() {
        // 1.4 m/s north is about 126 units of 1e-7 degree a second
        let mut c = Course::new();
        walk(&mut c, 12, 126, 0);
        let (h, k) = c.moving(12_000).expect("moving");
        assert!(h <= 1 || h >= 359, "{h}");
        assert!((4..=6).contains(&k), "{k} km/h");
        // east: the same ground speed is more degrees of longitude at this latitude
        let mut c = Course::new();
        walk(&mut c, 12, 0, 152);
        let (h, _) = c.moving(12_000).expect("moving");
        assert!((89..=91).contains(&h), "{h}");
    }

    #[test]
    fn standing_still_does_not_invent_a_heading() {
        let mut c = Course::new();
        // wander a couple of metres either way
        for s in 0..40u32 {
            let w = if s % 2 == 0 { 100 } else { -100 };
            c.feed(-338_700_000 + w, 1_512_100_000 - w, s * 1000);
        }
        assert!(c.moving(40_000).is_none());
    }

    #[test]
    fn the_watch_heading_wins_over_a_stale_phone_one() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 0, 5); // phone: north, but walking pace gives it no bearing
        g.step(&st, 0);
        let (mut lat, lon) = (-338_700_000, 1_512_100_000);
        for s in 0..12u32 {
            lat += 0;
            g.course.feed(lat, lon + 152 * s as i32, s * 1000);
        }
        let mut t = 12_000;
        for _ in 0..100 {
            t += 40;
            g.step(&st, t);
        }
        assert!((g.h / 16 - 90).abs() <= 1, "turned to {}", g.h / 16);
    }

    #[test]
    fn advance_is_speed_times_time() {
        // 36 km/h is 10 m/s: a second north is 10 m
        assert_eq!(advance(36, 0, 1000).1 / 256, 10);
        let (x, y) = advance(36, 90, 1000);
        assert!(x / 256 == 10 && y.abs() < 3);
    }

    #[test]
    fn glides_between_fixes_without_jumping() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 0, 36);
        g.step(&st, 0);
        let mut last = g.y;
        for t in (40..=1000).step_by(40) {
            g.step(&st, t);
            let d = g.y - last;
            assert!(d > 0 && d < 3 * 256, "step {d} at {t}");
            last = g.y;
        }
        // the next fix, one second later, is where we expected: no jump
        pos(&mut st, 0, 10, 0, 36);
        g.fix(&st, 1000);
        let before = g.y;
        g.step(&st, 1040);
        assert!((g.y - before).abs() < 2 * 256);
    }

    #[test]
    fn a_fix_that_disagrees_is_closed_in_gently() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 0, 0);
        g.step(&st, 0);
        pos(&mut st, 0, 5, 0, 0);
        let mut t = 0;
        let mut prev = g.y;
        while t < 4000 {
            t += 40;
            g.step(&st, t);
            assert!(g.y - prev <= 256 * 5 * 40 / EASE_MS + 2);
            prev = g.y;
        }
        assert!((g.y - 5 * 256).abs() < 256 / 4);
    }

    #[test]
    fn a_far_fix_snaps() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 0, 0);
        g.step(&st, 0);
        pos(&mut st, 0, 200, 0, 0);
        g.step(&st, 40);
        assert_eq!(g.y, 200 * 256);
    }

    #[test]
    fn heading_turns_the_short_way_and_at_a_limited_rate() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 350, 0);
        g.step(&st, 0);
        pos(&mut st, 0, 0, 10, 0);
        let mut t = 0;
        let mut prev = g.h;
        loop {
            t += 40;
            let moving = g.step(&st, t);
            let d = (g.h - prev + 360 * 8).rem_euclid(360 * 16) - 360 * 8;
            assert!(d >= 0 && d <= TURN_RATE * 16 * 40 / 1000 + 1, "turned {d}");
            prev = g.h;
            if !moving {
                break;
            }
            assert!(t < 3000);
        }
        assert_eq!(g.h, 10 * 16);
    }

    #[test]
    fn a_new_map_set_starts_over_from_the_fix() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 100, 100, 0, 0);
        g.step(&st, 0);
        st.apply(&crate::proto::Host::End);
        pos(&mut st, -5, 3, 0, 0);
        g.step(&st, 40);
        assert_eq!((g.x, g.y), (-5 * 256, 3 * 256));
    }

    #[test]
    fn the_turn_distance_counts_down_from_the_fix_it_was_measured_at() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 0, 0, 0, 36);
        g.step(&st, 0);
        st.apply(&crate::proto::Host::Turn { then: false, kind: 1, angle: 0, dist: 100, name: b"" });
        g.fix(&st, 0);
        for t in (40..=2000).step_by(40) {
            g.step(&st, t);
        }
        // ~2 s at 10 m/s, give or take the easing
        let left = g.countdown(100);
        assert!((78..=82).contains(&left), "{left}");
    }

    #[test]
    fn stops_asking_for_frames_when_stopped_and_settled() {
        let mut st = Store::new();
        let mut g = Glide::new();
        pos(&mut st, 3, 3, 90, 0);
        g.step(&st, 0);
        assert!(!g.step(&st, 40));
    }
}
