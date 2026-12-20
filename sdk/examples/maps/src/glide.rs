//! Smooth movement between GPS fixes. The phone sends a position about once a second; drawn as it
//! arrives the map would jump every few metres. Instead the watch keeps a drawn position that keeps
//! moving at the last speed and heading, and is eased toward where the newest fix says you are.

use crate::geo::sin_cos;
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

pub struct Glide {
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
        Glide { x: 0, y: 0, h: 0, valid: false, last: 0, fix_at: 0, seen_pos: 0, seen_map: 0, seen_turn: 0, base: (0, 0) }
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
        let (spd, hdg) = (st.speed as i32, st.hdg as i32);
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
