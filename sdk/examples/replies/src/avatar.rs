//! Sender pictures sent by the phone. A few small square pictures are kept (oldest sender out first); the UI draws
//! them clipped to a circle in place of the coloured letter.
//!
//! Messages from the phone (see `proto.rs`): `V who side` starts a picture, `P who off data` carries pixels
//! (RGB565, little endian, `off` is a byte offset), `E who` finishes it.

pub const SIDE: usize = 44;
pub const SLOTS: usize = 4;
pub const BYTES: usize = SIDE * SIDE * 2;

pub struct Avatars {
    who: [u8; SLOTS],
    ready: [bool; SLOTS],
    stamp: [u32; SLOTS],
    tick: u32,
    px: [[u16; SIDE * SIDE]; SLOTS],
}

static mut STORE: Avatars = Avatars::new();

/// The one picture store of the app (the app has a single thread).
pub fn store() -> &'static mut Avatars {
    unsafe { &mut *(&raw mut STORE) }
}

impl Avatars {
    pub const fn new() -> Avatars {
        Avatars { who: [0; SLOTS], ready: [false; SLOTS], stamp: [0; SLOTS], tick: 0, px: [[0; SIDE * SIDE]; SLOTS] }
    }

    fn slot(&self, who: u8) -> Option<usize> {
        if who == 0 {
            return None;
        }
        self.who.iter().position(|&w| w == who)
    }

    /// Starts picture `who`, taking over its slot, a free one, or the oldest one.
    pub fn begin(&mut self, who: u8, side: u8) -> bool {
        if who == 0 || side as usize != SIDE {
            return false;
        }
        let i = self.slot(who).or_else(|| self.who.iter().position(|&w| w == 0)).unwrap_or_else(|| {
            (0..SLOTS).min_by_key(|&i| self.stamp[i]).unwrap_or(0)
        });
        self.tick += 1;
        self.who[i] = who;
        self.ready[i] = false;
        self.stamp[i] = self.tick;
        true
    }

    pub fn data(&mut self, who: u8, off: usize, bytes: &[u8]) {
        let Some(i) = self.slot(who) else { return };
        if off % 2 != 0 || bytes.len() % 2 != 0 || off + bytes.len() > BYTES {
            return;
        }
        for (k, c) in bytes.chunks_exact(2).enumerate() {
            self.px[i][off / 2 + k] = u16::from_le_bytes([c[0], c[1]]);
        }
    }

    /// Marks the picture complete. True when it can now be drawn.
    pub fn end(&mut self, who: u8) -> bool {
        match self.slot(who) {
            Some(i) => {
                self.ready[i] = true;
                true
            }
            None => false,
        }
    }

    pub fn get(&self, who: u8) -> Option<&[u16]> {
        let i = self.slot(who)?;
        self.ready[i].then(|| &self.px[i][..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(a: &mut Avatars, who: u8, v: u16) {
        assert!(a.begin(who, SIDE as u8));
        let bytes: Vec<u8> = (0..SIDE * SIDE).flat_map(|_| v.to_le_bytes()).collect();
        for (k, c) in bytes.chunks(120).enumerate() {
            a.data(who, k * 120, c);
        }
        assert!(a.end(who));
    }

    #[test]
    fn picture_arrives_in_chunks() {
        let mut a = Avatars::new();
        assert!(a.get(5).is_none());
        fill(&mut a, 5, 0xF81F);
        let p = a.get(5).unwrap();
        assert_eq!((p.len(), p[0], p[SIDE * SIDE - 1]), (SIDE * SIDE, 0xF81F, 0xF81F));
    }

    #[test]
    fn unfinished_and_wrong_pictures_are_not_shown() {
        let mut a = Avatars::new();
        assert!(!a.begin(1, 40));
        assert!(!a.begin(0, SIDE as u8));
        assert!(a.begin(2, SIDE as u8));
        a.data(2, 0, &[1, 2]);
        assert!(a.get(2).is_none());
        a.data(2, 1, &[1, 2]); // odd offset
        a.data(2, BYTES, &[1, 2]); // past the end
        assert!(!a.end(9));
    }

    #[test]
    fn the_oldest_sender_makes_room() {
        let mut a = Avatars::new();
        for w in 1..=4 {
            fill(&mut a, w, w as u16);
        }
        fill(&mut a, 9, 99);
        assert!(a.get(1).is_none());
        assert!(a.get(2).is_some() && a.get(9).is_some());
        // a picture sent again keeps its slot and is not shown until finished
        assert!(a.begin(3, SIDE as u8));
        assert!(a.get(3).is_none() && a.get(4).is_some());
    }
}
