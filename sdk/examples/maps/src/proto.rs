//! What the phone companion tells the Maps app, and what the app keeps of it. Pure logic, tested on the host.
//!
//! Everything about where you are is relative to an origin only the phone knows: positions and road shapes are
//! whole metres east (x) and north (y) of it, so no latitude or longitude ever crosses the watch link.
//!
//! Phone to watch (first byte, little-endian numbers):
//!   `m`                                  start a new map set (roads around a new origin)
//!   `r <ways...>`                        road, route, path and water ways and park/water outlines, whole records only
//!                                        (see [`for_each_record`]); an outline is always one record
//!   `w kind u8, x i16, y i16, text`      a name on the map (`LABEL_*`), most important first
//!   `v idx n (x i16, y i16)*`            overview route points, units of 8 m
//!   `e`                                  the map set is complete: it replaces the old one
//!   `p x i16, y i16, hdg u16, spd u8`    position, heading in degrees clockwise from north, speed in km/h
//!   `t kind u8, angle i8, dist u16 name` next manoeuvre (angle in 2 degree steps, left negative); `n` is the one after
//!   `s mins u16, dist u16, hh, mm`       time left, distance left in 100 m, arrival clock
//!   `a state u8, arg u8`                 what the phone is doing, see the `ST_*` constants
//!   `l idx, count, mins u16, dist u16 name`  one saved place (idx 0 starts a new list)
//! Watch to phone: `G version` (hello), `D idx` (go to place idx in the list shown), `X` (stop),
//! `Q text` (search for a place; empty text asks for the saved places again). Results come back as `l` messages
//! (mins 0 when only the distance is known) followed by `a ST_RESULTS`.

/// 2: the phone may send paths, water, parks and names.
pub const VERSION: u8 = 2;

pub const MAX_PLACES: usize = 6;
pub const PLACE_MAX: usize = 18;
pub const STREET_MAX: usize = 24;
pub const WAYS_MAX: usize = 6144;
pub const LABEL_MAX: usize = 16;
pub const LABEL_LEN: usize = 20;
pub const OV_MAX: usize = 48;
/// Longest search the keyboard takes.
pub const QUERY_MAX: usize = 40;

pub const ST_IDLE: u8 = 0;
pub const ST_ROUTING: u8 = 1;
pub const ST_DRIVING: u8 = 2;
pub const ST_ARRIVED: u8 = 3;
pub const ST_FAILED: u8 = 4;
pub const ST_REROUTING: u8 = 5;
/// A search is being looked up.
pub const ST_SEARCHING: u8 = 6;
/// The list now holds search results (arg 0), or the search found nothing (arg 1) or could not run (arg 2).
pub const ST_RESULTS: u8 = 7;

#[allow(dead_code)]
pub const KIND_TURN: u8 = 0;
pub const KIND_ARRIVE: u8 = 1;
pub const KIND_ROUNDABOUT: u8 = 2;

pub const WAY_MINOR: u8 = 0;
pub const WAY_MAJOR: u8 = 1;
pub const WAY_ROUTE: u8 = 2;
pub const WAY_PATH: u8 = 3;
pub const WAY_CREEK: u8 = 4;
pub const AREA_WATER: u8 = 5;
pub const AREA_PARK: u8 = 6;

pub const LABEL_STREET: u8 = 0;
pub const LABEL_PARK: u8 = 1;
pub const LABEL_WATER: u8 = 2;

pub fn hello(buf: &mut [u8; 2]) -> &[u8] {
    *buf = [b'G', VERSION];
    &buf[..]
}

pub fn go(buf: &mut [u8; 2], idx: u8) -> &[u8] {
    *buf = [b'D', idx];
    &buf[..]
}

/// A search for `text` (ASCII, cut to [`QUERY_MAX`]); empty asks for the saved places again.
pub fn query(buf: &mut [u8; 1 + QUERY_MAX], text: &[u8]) -> usize {
    let n = text.len().min(QUERY_MAX);
    buf[0] = b'Q';
    buf[1..1 + n].copy_from_slice(&text[..n]);
    1 + n
}

/// Tells the phone where the middle of the view is (metres from its origin), so it can send roads for there.
pub fn view(buf: &mut [u8; 5], x: i32, y: i32) -> &[u8] {
    let (x, y) = (x.clamp(-32000, 32000) as i16, y.clamp(-32000, 32000) as i16);
    buf[0] = b'V';
    buf[1..3].copy_from_slice(&x.to_le_bytes());
    buf[3..5].copy_from_slice(&y.to_le_bytes());
    &buf[..]
}

pub fn stop(buf: &mut [u8; 2]) -> &[u8] {
    *buf = [b'X', 0];
    &buf[..1]
}

fn i16le(b: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([b[at], b[at + 1]])
}

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub enum Host<'a> {
    Begin,
    Ways(&'a [u8]),
    Over { idx: u8, pts: &'a [u8] },
    Name { kind: u8, x: i16, y: i16, text: &'a [u8] },
    End,
    Pos { x: i16, y: i16, hdg: u16, spd: u8 },
    Turn { then: bool, kind: u8, angle: i8, dist: u16, name: &'a [u8] },
    Stats { mins: u16, dist: u16, hh: u8, mm: u8 },
    State { state: u8, arg: u8 },
    Place { idx: u8, count: u8, mins: u16, dist: u16, name: &'a [u8] },
}

pub fn parse(b: &[u8]) -> Option<Host<'_>> {
    let (&op, r) = b.split_first()?;
    Some(match op {
        b'm' => Host::Begin,
        b'r' if !r.is_empty() => Host::Ways(r),
        b'v' if r.len() >= 2 && r.len() >= 2 + 4 * r[1] as usize => Host::Over { idx: r[0], pts: &r[2..2 + 4 * r[1] as usize] },
        b'e' => Host::End,
        b'w' if r.len() >= 6 => Host::Name { kind: r[0], x: i16le(r, 1), y: i16le(r, 3), text: &r[5..] },
        b'p' if r.len() >= 7 => Host::Pos { x: i16le(r, 0), y: i16le(r, 2), hdg: u16le(r, 4) % 360, spd: r[6] },
        b't' | b'n' if r.len() >= 4 => Host::Turn { then: op == b'n', kind: r[0], angle: r[1] as i8, dist: u16le(r, 2), name: &r[4..] },
        b's' if r.len() >= 6 => Host::Stats { mins: u16le(r, 0), dist: u16le(r, 2), hh: r[4], mm: r[5] },
        b'a' if r.len() >= 2 => Host::State { state: r[0], arg: r[1] },
        b'l' if r.len() >= 6 => Host::Place { idx: r[0], count: r[1], mins: u16le(r, 2), dist: u16le(r, 4), name: &r[6..] },
        _ => return None,
    })
}

/// The points of one record, in metres.
#[derive(Clone, Copy)]
pub struct Points<'a> {
    at: (i32, i32),
    steps: &'a [u8],
    first: bool,
}

impl Iterator for Points<'_> {
    type Item = (i32, i32);

    fn next(&mut self) -> Option<(i32, i32)> {
        if self.first {
            self.first = false;
            return Some(self.at);
        }
        let [dx, dy, rest @ ..] = self.steps else { return None };
        self.at = (self.at.0 + *dx as i8 as i32, self.at.1 + *dy as i8 as i32);
        self.steps = rest;
        Some(self.at)
    }
}

/// Visits every record of the ways in `buf`: its kind and points. A record is
/// `kind u8, n u8, x i16, y i16, then n-1 of (dx i8, dy i8)`. Stops at the first malformed record.
pub fn for_each_record(buf: &[u8], mut f: impl FnMut(u8, Points<'_>)) {
    let mut i = 0;
    while i + 6 <= buf.len() {
        let (kind, n) = (buf[i], buf[i + 1] as usize);
        if n < 2 || i + 6 + 2 * (n - 1) > buf.len() {
            return;
        }
        let at = (i16le(buf, i + 2) as i32, i16le(buf, i + 4) as i32);
        let end = i + 6 + 2 * (n - 1);
        f(kind, Points { at, steps: &buf[i + 6..end], first: true });
        i = end;
    }
}

/// Visits every segment as (kind, from, to) in metres.
pub fn for_each_segment(buf: &[u8], mut f: impl FnMut(u8, (i32, i32), (i32, i32))) {
    for_each_record(buf, |kind, mut pts| {
        let Some(mut a) = pts.next() else { return };
        for b in pts {
            f(kind, a, b);
            a = b;
        }
    });
}

/// Bytes at the start of `chunk` that are whole, well-formed records.
fn whole_records(chunk: &[u8]) -> usize {
    let mut i = 0;
    while i + 6 <= chunk.len() {
        let n = chunk[i + 1] as usize;
        let end = i + 6 + 2 * n.saturating_sub(1);
        if n < 2 || end > chunk.len() {
            break;
        }
        i = end;
    }
    i
}

/// A name on the map.
#[derive(Clone, Copy)]
pub struct Label {
    pub kind: u8,
    /// Metres from the origin.
    pub x: i16,
    pub y: i16,
    len: u8,
    name: [u8; LABEL_LEN],
}

impl Label {
    pub const EMPTY: Label = Label { kind: 0, x: 0, y: 0, len: 0, name: [0; LABEL_LEN] };

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }
}

pub struct Geo {
    pub labels: [Label; LABEL_MAX],
    pub n_labels: usize,
    pub ways: [u8; WAYS_MAX],
    pub ways_len: usize,
    /// Whole route in 8 m units, relative to the same origin.
    pub ov: [(i16, i16); OV_MAX],
    pub ov_len: usize,
}

impl Geo {
    pub const EMPTY: Geo = Geo { labels: [Label::EMPTY; LABEL_MAX], n_labels: 0, ways: [0; WAYS_MAX], ways_len: 0, ov: [(0, 0); OV_MAX], ov_len: 0 };

    pub fn ways(&self) -> &[u8] {
        &self.ways[..self.ways_len]
    }

    pub fn labels(&self) -> &[Label] {
        &self.labels[..self.n_labels]
    }

    pub fn overview(&self) -> &[(i16, i16)] {
        &self.ov[..self.ov_len]
    }

    fn clear(&mut self) {
        self.ways_len = 0;
        self.ov_len = 0;
        self.n_labels = 0;
    }
}

#[derive(Clone, Copy)]
pub struct Turn {
    pub valid: bool,
    pub kind: u8,
    /// Degrees, left negative, right positive; 180 is a U-turn.
    pub angle: i16,
    pub dist: u16,
    len: u8,
    name: [u8; STREET_MAX],
}

impl Turn {
    pub const EMPTY: Turn = Turn { valid: false, kind: 0, angle: 0, dist: 0, len: 0, name: [0; STREET_MAX] };

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }
}

#[derive(Clone, Copy)]
pub struct Place {
    pub mins: u16,
    /// 100 m units.
    pub dist: u16,
    len: u8,
    name: [u8; PLACE_MAX],
}

impl Place {
    pub const EMPTY: Place = Place { mins: 0, dist: 0, len: 0, name: [0; PLACE_MAX] };

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }
}

fn text<const N: usize>(dst: &mut [u8; N], src: &[u8]) -> u8 {
    let n = src.len().min(N);
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = if (32..=126).contains(&s) { s } else { b'?' };
    }
    n as u8
}

pub struct Store {
    pub live: Geo,
    stage: Geo,
    pub state: u8,
    pub arg: u8,
    pub have_pos: bool,
    pub x: i32,
    pub y: i32,
    pub hdg: u16,
    pub speed: u8,
    /// Bumped by every position, every new map set and every turn message, so the screen can tell what is new.
    pub pos_seq: u8,
    pub map_seq: u8,
    pub turn_seq: u8,
    pub turn: Turn,
    pub then: Turn,
    pub have_stats: bool,
    pub mins: u16,
    pub dist: u16,
    pub hh: u8,
    pub mm: u8,
    pub places: [Place; MAX_PLACES],
    pub n_places: usize,
    /// The phone has answered the hello.
    pub synced: bool,
}

impl Store {
    pub const fn new() -> Store {
        Store {
            live: Geo::EMPTY,
            stage: Geo::EMPTY,
            state: ST_IDLE,
            arg: 0,
            have_pos: false,
            x: 0,
            y: 0,
            hdg: 0,
            speed: 0,
            pos_seq: 0,
            map_seq: 0,
            turn_seq: 0,
            turn: Turn::EMPTY,
            then: Turn::EMPTY,
            have_stats: false,
            mins: 0,
            dist: 0,
            hh: 0,
            mm: 0,
            places: [Place::EMPTY; MAX_PLACES],
            n_places: 0,
            synced: false,
        }
    }

    /// Takes in one phone message. True when something on screen may have changed.
    pub fn apply(&mut self, h: &Host) -> bool {
        match *h {
            Host::Begin => {
                self.stage.clear();
                false
            }
            Host::Ways(chunk) => {
                let n = whole_records(chunk);
                if n > 0 && self.stage.ways_len + n <= WAYS_MAX {
                    self.stage.ways[self.stage.ways_len..self.stage.ways_len + n].copy_from_slice(&chunk[..n]);
                    self.stage.ways_len += n;
                }
                false
            }
            Host::Over { idx, pts } => {
                for (k, p) in pts.chunks_exact(4).enumerate() {
                    let at = idx as usize + k;
                    if at < OV_MAX {
                        self.stage.ov[at] = (i16le(p, 0), i16le(p, 2));
                        self.stage.ov_len = self.stage.ov_len.max(at + 1);
                    }
                }
                false
            }
            Host::Name { kind, x, y, text: t } => {
                if self.stage.n_labels < LABEL_MAX {
                    let mut l = Label { kind, x, y, len: 0, name: [0; LABEL_LEN] };
                    l.len = text(&mut l.name, t);
                    self.stage.labels[self.stage.n_labels] = l;
                    self.stage.n_labels += 1;
                }
                false
            }
            Host::End => {
                core::mem::swap(&mut self.live, &mut self.stage);
                self.map_seq = self.map_seq.wrapping_add(1);
                self.stage.clear();
                true
            }
            Host::Pos { x, y, hdg, spd } => {
                (self.x, self.y, self.hdg, self.speed, self.have_pos) = (x as i32, y as i32, hdg, spd, true);
                self.pos_seq = self.pos_seq.wrapping_add(1);
                true
            }
            Host::Turn { then, kind, angle, dist, name } => {
                self.turn_seq = self.turn_seq.wrapping_add(1);
                let mut t = Turn { valid: true, kind, angle: angle as i16 * 2, dist, len: 0, name: [0; STREET_MAX] };
                t.len = text(&mut t.name, name);
                if then {
                    self.then = t;
                } else {
                    self.turn = t;
                }
                true
            }
            Host::Stats { mins, dist, hh, mm } => {
                (self.mins, self.dist, self.hh, self.mm, self.have_stats) = (mins, dist, hh, mm, true);
                true
            }
            Host::State { state, arg } => {
                if state != ST_DRIVING && state != ST_REROUTING {
                    self.have_pos = false;
                    self.have_stats = false;
                    self.turn.valid = false;
                    self.then.valid = false;
                }
                self.state = state;
                self.arg = arg;
                self.synced = true;
                true
            }
            Host::Place { idx, count, mins, dist, name } => {
                if idx == 0 {
                    self.n_places = 0;
                }
                if (idx as usize) < MAX_PLACES && idx as usize == self.n_places {
                    let mut p = Place { mins, dist, len: 0, name: [0; PLACE_MAX] };
                    p.len = text(&mut p.name, name);
                    self.places[idx as usize] = p;
                    self.n_places += 1;
                }
                self.n_places = self.n_places.min(count as usize).min(MAX_PLACES);
                self.synced = true;
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(kind: u8, start: (i16, i16), steps: &[(i8, i8)]) -> Vec<u8> {
        let mut v = vec![kind, steps.len() as u8 + 1];
        v.extend(start.0.to_le_bytes());
        v.extend(start.1.to_le_bytes());
        for &(dx, dy) in steps {
            v.push(dx as u8);
            v.push(dy as u8);
        }
        v
    }

    fn msg(op: u8, rest: &[u8]) -> Vec<u8> {
        let mut v = vec![op];
        v.extend(rest);
        v
    }

    #[test]
    fn ways_walk_into_segments() {
        let mut b = way(WAY_MAJOR, (10, -20), &[(5, 0), (0, -7)]);
        b.extend(way(WAY_MINOR, (0, 0), &[(-3, 4)]));
        let mut got = Vec::new();
        for_each_segment(&b, |k, a, c| got.push((k, a, c)));
        assert_eq!(got, vec![(1, (10, -20), (15, -20)), (1, (15, -20), (15, -27)), (0, (0, 0), (-3, 4))]);
    }

    #[test]
    fn a_cut_record_is_dropped_not_misread() {
        let b = way(WAY_MINOR, (1, 1), &[(1, 1), (1, 1)]);
        assert_eq!(whole_records(&b), b.len());
        assert_eq!(whole_records(&b[..b.len() - 1]), 0);
        let mut two = b.clone();
        two.extend(&b[..5]);
        assert_eq!(whole_records(&two), b.len());
        let mut n = 0;
        for_each_segment(&b[..b.len() - 1], |_, _, _| n += 1);
        assert_eq!(n, 0);
    }

    #[test]
    fn a_map_set_replaces_the_old_one_only_when_complete() {
        let mut s = Store::new();
        let w = way(WAY_ROUTE, (0, 0), &[(10, 10)]);
        s.apply(&parse(&msg(b'm', &[])).unwrap());
        s.apply(&parse(&msg(b'r', &w)).unwrap());
        s.apply(&parse(&msg(b'v', &[0, 1, 5, 0, 250, 255])).unwrap());
        assert_eq!(s.live.ways_len, 0);
        assert!(s.apply(&parse(b"e").unwrap()));
        assert_eq!(s.live.ways(), &w[..]);
        assert_eq!(s.live.overview(), &[(5, -6)]);
        // the next set builds on the side
        s.apply(&parse(b"m").unwrap());
        s.apply(&parse(&msg(b'r', &way(WAY_MINOR, (1, 2), &[(1, 1)]))).unwrap());
        assert_eq!(s.live.ways(), &w[..]);
        s.apply(&parse(b"e").unwrap());
        assert_eq!(s.live.ways_len, 8);
    }

    #[test]
    fn too_many_ways_are_dropped_whole() {
        let mut s = Store::new();
        let w = way(WAY_MINOR, (0, 0), &[(1, 1); 100]);
        for _ in 0..70 {
            s.apply(&parse(&msg(b'r', &w)).unwrap());
        }
        s.apply(&parse(b"e").unwrap());
        assert!(s.live.ways_len <= WAYS_MAX);
        let mut n = 0;
        for_each_segment(s.live.ways(), |_, _, _| n += 1);
        assert_eq!(n % 100, 0);
    }

    #[test]
    fn position_turns_and_stats() {
        let mut s = Store::new();
        let mut p = Vec::new();
        p.extend((-120i16).to_le_bytes());
        p.extend(45i16.to_le_bytes());
        p.extend(370u16.to_le_bytes());
        p.push(52);
        assert!(s.apply(&parse(&msg(b'p', &p)).unwrap()));
        assert_eq!((s.x, s.y, s.hdg, s.speed), (-120, 45, 10, 52));
        let mut t = vec![KIND_TURN, (-45i8) as u8];
        t.extend(250u16.to_le_bytes());
        t.extend(b"King St");
        s.apply(&parse(&msg(b't', &t)).unwrap());
        assert_eq!((s.turn.angle, s.turn.dist, s.turn.name()), (-90, 250, "King St"));
        s.apply(&parse(&msg(b'n', &t)).unwrap());
        assert!(s.then.valid);
        s.apply(&parse(&msg(b's', &[12, 0, 42, 0, 9, 41])).unwrap());
        assert_eq!((s.mins, s.dist, s.hh, s.mm), (12, 42, 9, 41));
        // idle again forgets the trip
        s.apply(&parse(&msg(b'a', &[ST_IDLE, 0])).unwrap());
        assert!(!s.have_pos && !s.have_stats && !s.turn.valid);
    }

    #[test]
    fn places_build_up_in_order() {
        let mut s = Store::new();
        let pl = |i: u8, n: u8, name: &[u8]| {
            let mut v = vec![i, n];
            v.extend(14u16.to_le_bytes());
            v.extend(61u16.to_le_bytes());
            v.extend(name);
            msg(b'l', &v)
        };
        s.apply(&parse(&pl(0, 2, b"Home")).unwrap());
        s.apply(&parse(&pl(1, 2, b"Work")).unwrap());
        assert_eq!((s.n_places, s.places[1].name(), s.places[0].mins, s.places[0].dist), (2, "Work", 14, 61));
        // a shorter list shrinks it
        s.apply(&parse(&pl(0, 1, b"Gym")).unwrap());
        assert_eq!((s.n_places, s.places[0].name()), (1, "Gym"));
    }

    #[test]
    fn view_request_carries_signed_metres() {
        let mut b = [0u8; 5];
        assert_eq!(view(&mut b, 300, -300), &[b'V', 0x2C, 0x01, 0xD4, 0xFE]);
    }

    #[test]
    fn query_is_cut_and_prefixed() {
        let mut b = [0u8; 1 + QUERY_MAX];
        let n = query(&mut b, b"cafe near me");
        assert_eq!(&b[..n], b"Qcafe near me");
        let long = [b'a'; 60];
        assert_eq!(query(&mut b, &long), 1 + QUERY_MAX);
        assert_eq!(query(&mut b, b""), 1);
    }

    #[test]
    fn search_states_clear_the_trip_and_results_list_without_minutes() {
        let mut s = Store::new();
        s.apply(&parse(&msg(b'a', &[ST_SEARCHING, 0])).unwrap());
        assert_eq!(s.state, ST_SEARCHING);
        let mut v = vec![0u8, 1];
        v.extend(0u16.to_le_bytes());
        v.extend(35u16.to_le_bytes());
        v.extend(b"Bluebird Cafe");
        s.apply(&parse(&msg(b'l', &v)).unwrap());
        s.apply(&parse(&msg(b'a', &[ST_RESULTS, 0])).unwrap());
        assert_eq!((s.state, s.n_places, s.places[0].mins, s.places[0].dist), (ST_RESULTS, 1, 0, 35));
    }

    #[test]
    fn names_arrive_with_their_map_set() {
        let mut s = Store::new();
        s.apply(&parse(b"m").unwrap());
        let mut v = vec![LABEL_PARK];
        v.extend((-30i16).to_le_bytes());
        v.extend(70i16.to_le_bytes());
        v.extend(b"Elm Park");
        s.apply(&parse(&msg(b'w', &v)).unwrap());
        assert!(s.live.labels().is_empty());
        s.apply(&parse(b"e").unwrap());
        let l = s.live.labels()[0];
        assert_eq!((l.kind, l.x, l.y, l.name()), (LABEL_PARK, -30, 70, "Elm Park"));
        // the next set starts with no names
        s.apply(&parse(b"m").unwrap());
        s.apply(&parse(b"e").unwrap());
        assert!(s.live.labels().is_empty());
    }

    #[test]
    fn junk_is_ignored() {
        assert!(parse(b"").is_none());
        assert!(parse(b"z123").is_none());
        assert!(parse(b"p12").is_none());
        assert!(parse(&[b'v', 0, 9, 1, 2]).is_none());
    }
}
