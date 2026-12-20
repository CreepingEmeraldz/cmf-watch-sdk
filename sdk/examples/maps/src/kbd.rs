//! The search keyboard as data: key geometry and the query being typed, laid out like the Replies keyboard. No drawing here.

use crate::proto::QUERY_MAX;

pub const ROW_Y: [i32; 4] = [150, 210, 270, 330];
pub const KEY_H: i32 = 54;
pub const MAX_KEYS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Lower,
    Upper,
    Sym,
    Sym2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Char(u8),
    Shift,
    Back,
    /// Switches to the layer.
    Layer(Layer),
    Space,
    Send,
}

#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub kind: Kind,
}

const NONE: Key = Key { x: 0, y: 0, w: 0, h: 0, kind: Kind::Space };

fn rows(layer: Layer) -> [&'static str; 3] {
    match layer {
        Layer::Lower => ["qwertyuiop", "asdfghjkl", "zxcvbnm"],
        Layer::Upper => ["QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM"],
        Layer::Sym => ["1234567890", "-/:;()$&@", ".,?!'\"#"],
        Layer::Sym2 => ["[]{}#%^*+=", "_\\|~<>`;:", "$&@!?',"],
    }
}

/// Fills `out` with the layer's keys, row by row, and returns how many.
pub fn layout(layer: Layer, out: &mut [Key; MAX_KEYS]) -> usize {
    let r = rows(layer);
    let mut n = 0;
    let mut put = |x: i32, row: usize, w: i32, kind: Kind| {
        out[n] = Key { x, y: ROW_Y[row], w, h: KEY_H, kind };
        n += 1;
    };
    // rows 1 and 2: letters only, centred
    for (row, w, gap) in [(0usize, 39, 3), (1, 40, 4)] {
        let k = r[row].len() as i32;
        let x0 = (466 - (k * w + (k - 1) * gap)) / 2;
        for (i, c) in r[row].bytes().enumerate() {
            put(x0 + i as i32 * (w + gap), row, w, Kind::Char(c));
        }
    }
    // row 3: a 52 px function key each side
    let mid = r[2].len() as i32;
    let total = 52 + 4 + mid * 40 + (mid - 1) * 4 + 4 + 52;
    let x0 = (466 - total) / 2;
    let left = match layer {
        Layer::Lower | Layer::Upper => Kind::Shift,
        Layer::Sym => Kind::Layer(Layer::Sym2),
        Layer::Sym2 => Kind::Layer(Layer::Sym),
    };
    put(x0, 2, 52, left);
    for (i, c) in r[2].bytes().enumerate() {
        put(x0 + 56 + i as i32 * 44, 2, 40, Kind::Char(c));
    }
    put(x0 + total - 52, 2, 52, Kind::Back);
    // row 4: layer, space, send
    let x0 = (466 - (62 + 190 + 78 + 8)) / 2;
    let to = match layer {
        Layer::Lower | Layer::Upper => Layer::Sym,
        _ => Layer::Lower,
    };
    put(x0, 3, 62, Kind::Layer(to));
    put(x0 + 66, 3, 190, Kind::Space);
    put(x0 + 260, 3, 78, Kind::Send);
    n
}

/// The key under a touch, with a couple of pixels of slack so the gaps between keys are not dead.
pub fn hit(keys: &[Key], x: i32, y: i32) -> Option<usize> {
    keys.iter().position(|k| x >= k.x - 2 && x < k.x + k.w + 2 && y >= k.y - 3 && y < k.y + k.h + 3)
}

pub fn layer_label(to: Layer) -> &'static str {
    match to {
        Layer::Lower | Layer::Upper => "ABC",
        Layer::Sym => "123",
        Layer::Sym2 => "#+=",
    }
}

pub struct Draft {
    buf: [u8; QUERY_MAX],
    len: usize,
}

impl Draft {
    pub const fn new() -> Draft {
        Draft { buf: [0; QUERY_MAX], len: 0 }
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
    pub fn push(&mut self, c: u8) -> bool {
        if self.len == QUERY_MAX || !(32..=126).contains(&c) {
            return false;
        }
        self.buf[self.len] = c;
        self.len += 1;
        true
    }
    pub fn pop(&mut self) -> bool {
        if self.len == 0 {
            return false;
        }
        self.len -= 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(l: Layer) -> ([Key; MAX_KEYS], usize) {
        let mut k = [NONE; MAX_KEYS];
        let n = layout(l, &mut k);
        (k, n)
    }

    #[test]
    fn layouts_have_the_right_key_counts() {
        assert_eq!(keys(Layer::Lower).1, 10 + 9 + 7 + 2 + 3);
        assert_eq!(keys(Layer::Sym).1, 10 + 9 + 7 + 2 + 3);
        assert_eq!(keys(Layer::Sym2).1, 10 + 9 + 7 + 2 + 3);
    }

    #[test]
    fn keys_sit_inside_the_round_screen_and_do_not_overlap() {
        for layer in [Layer::Lower, Layer::Upper, Layer::Sym, Layer::Sym2] {
            let (k, n) = keys(layer);
            for a in 0..n {
                let c = k[a];
                // all four corners within the panel radius (233) with a small margin
                for (px, py) in [(c.x, c.y), (c.x + c.w, c.y), (c.x, c.y + c.h), (c.x + c.w, c.y + c.h)] {
                    let (dx, dy) = (px - 233, py - 233);
                    assert!(dx * dx + dy * dy <= 233 * 233, "{layer:?} key {a} corner ({px},{py}) off the panel");
                }
                for b in a + 1..n {
                    let o = k[b];
                    let apart = c.x + c.w <= o.x || o.x + o.w <= c.x || c.y + c.h <= o.y || o.y + o.h <= c.y;
                    assert!(apart, "{layer:?} keys {a} and {b} overlap");
                }
            }
        }
    }

    #[test]
    fn hit_finds_keys_and_gaps_are_forgiving() {
        let (k, n) = keys(Layer::Lower);
        let q = k[0];
        assert_eq!(k[hit(&k[..n], q.x + 5, q.y + 5).unwrap()].kind, Kind::Char(b'q'));
        // a touch in the 3 px gap right of q still lands on q or w
        assert!(hit(&k[..n], q.x + q.w + 1, q.y + 20).is_some());
        assert!(hit(&k[..n], 5, 5).is_none());
        let space = k[n - 2];
        assert_eq!(k[hit(&k[..n], space.x + 90, space.y + 20).unwrap()].kind, Kind::Space);
    }

    #[test]
    fn every_layer_has_send_and_back() {
        for layer in [Layer::Lower, Layer::Sym, Layer::Sym2] {
            let (k, n) = keys(layer);
            assert!(k[..n].iter().any(|k| k.kind == Kind::Send));
            assert!(k[..n].iter().any(|k| k.kind == Kind::Back));
        }
    }

    #[test]
    fn draft_edits() {
        let mut d = Draft::new();
        for b in b"cafe" {
            d.push(*b);
        }
        assert_eq!(d.text(), "cafe");
        d.pop();
        assert_eq!(d.text(), "caf");
        assert!(!d.push(0x7F));
        d.clear();
        assert!(d.is_empty());
    }

    #[test]
    fn draft_stops_at_the_limit() {
        let mut d = Draft::new();
        for i in 0..QUERY_MAX {
            assert!(d.push(if i % 2 == 0 { b'a' } else { b' ' }));
        }
        assert!(!d.push(b'a'));
    }
}
