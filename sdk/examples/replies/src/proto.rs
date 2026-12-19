//! Messages between the watch app and the phone companion (docs/abi-1.1.md channel, 1..=128 bytes each).
//!
//! Phone to watch:
//!   `N id flags age app 1F title 1F text`  a notification (flags bit 0: can be replied to, bit 1: `T` follows)
//!   `T id text`                           more text for notification `id`
//!   `D id`                                 gone on the phone
//!   `Q id r1 1F r2 1F r3`                  up to three suggested replies for `id`; the watch shows them instead of the fixed chips
//!   `W id who`                            notification `id` is from sender picture `who` (1..=250)
//!   `V who side` / `P who off_hi off_lo px..` / `E who`   a sender picture: start, pixels, done (`avatar.rs`)
//!   `S count`                              the phone has sent everything it holds
//!   `A id status`                          reply result: 0 sent, 1 failed, 2 notification no longer there
//! Watch to phone:
//!   `H version`                            the app opened: send what is unread
//!   `R id flags text`                      a reply (flags bit 0: another `R` follows)
//!   `X id`                                 dismiss on the phone

pub const MAX_ITEMS: usize = 10;
pub const APP_MAX: usize = 14;
pub const TITLE_MAX: usize = 24;
pub const TEXT_MAX: usize = 230;
pub const REPLY_MAX: usize = 240;
pub const SEP: u8 = 0x1F;
pub const VERSION: u8 = 1;
/// Text bytes in one `R` message: 128 minus the three header bytes.
pub const R_CHUNK: usize = 125;

pub const FLAG_REPLY: u8 = 1;
/// Longest suggested reply kept, in bytes.
pub const SUG_MAX: usize = 22;
/// Longest reply of yours kept to show under the message, in bytes.
pub const MINE_MAX: usize = 36;
/// The chips shown when the phone has sent no suggestions.
pub const QUICK: [&str; 3] = ["Yes", "On my way", "Can't now"];

#[derive(Debug, PartialEq)]
pub enum Host<'a> {
    New { id: u8, flags: u8, age: u8, app: &'a [u8], title: &'a [u8], text: &'a [u8] },
    More { id: u8, text: &'a [u8] },
    Del { id: u8 },
    Quick { id: u8, text: &'a [u8] },
    Who { id: u8, who: u8 },
    Mine { id: u8, text: &'a [u8] },
    PicBegin { who: u8, side: u8 },
    PicData { who: u8, off: u16, data: &'a [u8] },
    PicEnd { who: u8 },
    Sync { count: u8 },
    Ack { id: u8, status: u8 },
}

pub fn parse(m: &[u8]) -> Option<Host<'_>> {
    match (*m.first()?, m.len()) {
        (b'N', 4..) => {
            let mut parts = m[4..].splitn(3, |&b| b == SEP);
            let (app, title, text) = (parts.next()?, parts.next()?, parts.next().unwrap_or(&[]));
            Some(Host::New { id: m[1], flags: m[2], age: m[3], app, title, text })
        }
        (b'T', 3..) => Some(Host::More { id: m[1], text: &m[2..] }),
        (b'Q', 2..) => Some(Host::Quick { id: m[1], text: &m[2..] }),
        (b'M', 2..) => Some(Host::Mine { id: m[1], text: &m[2..] }),
        (b'W', 3..) => Some(Host::Who { id: m[1], who: m[2] }),
        (b'V', 3..) => Some(Host::PicBegin { who: m[1], side: m[2] }),
        (b'P', 5..) => Some(Host::PicData { who: m[1], off: u16::from_be_bytes([m[2], m[3]]), data: &m[4..] }),
        (b'E', 2..) => Some(Host::PicEnd { who: m[1] }),
        (b'D', 2..) => Some(Host::Del { id: m[1] }),
        (b'S', 2..) => Some(Host::Sync { count: m[1] }),
        (b'A', 3..) => Some(Host::Ack { id: m[1], status: m[2] }),
        _ => None,
    }
}

pub fn hello(out: &mut [u8; 2]) -> &[u8] {
    *out = [b'H', VERSION];
    &out[..]
}

pub fn dismiss(out: &mut [u8; 2], id: u8) -> &[u8] {
    *out = [b'X', id];
    &out[..]
}

/// One `R` message carrying `text` (at most [`R_CHUNK`] bytes).
pub fn reply<'a>(out: &'a mut [u8; 128], id: u8, more: bool, text: &[u8]) -> &'a [u8] {
    let n = text.len().min(R_CHUNK);
    out[0] = b'R';
    out[1] = id;
    out[2] = more as u8;
    out[3..3 + n].copy_from_slice(&text[..n]);
    &out[..3 + n]
}

fn clean(dst: &mut [u8], src: &[u8]) -> u8 {
    let n = src.len().min(dst.len());
    for (d, &s) in dst.iter_mut().zip(src) {
        *d = if (32..=126).contains(&s) { s } else if matches!(s, 9 | 10 | 13) { b' ' } else { b'?' };
    }
    n as u8
}

#[derive(Clone, Copy)]
pub struct Item {
    pub id: u8,
    pub flags: u8,
    pub unread: bool,
    /// Which sender picture goes with it (0: none, draw the letter).
    pub who: u8,
    /// Watch clock when it arrived, and its age in minutes then.
    pub rx: u32,
    pub age0: u8,
    app_len: u8,
    title_len: u8,
    text_len: u8,
    mine_len: u8,
    mine: [u8; MINE_MAX],
    mine2_len: u8,
    mine2: [u8; MINE_MAX],
    sug_len: [u8; 3],
    sug: [[u8; SUG_MAX]; 3],
    app: [u8; APP_MAX],
    title: [u8; TITLE_MAX],
    text: [u8; TEXT_MAX],
}

impl Item {
    pub const EMPTY: Item = Item {
        id: 0,
        flags: 0,
        unread: false,
        who: 0,
        rx: 0,
        age0: 0,
        app_len: 0,
        title_len: 0,
        text_len: 0,
        mine_len: 0,
        mine: [0; MINE_MAX],
        mine2_len: 0,
        mine2: [0; MINE_MAX],
        sug_len: [0; 3],
        sug: [[0; SUG_MAX]; 3],
        app: [0; APP_MAX],
        title: [0; TITLE_MAX],
        text: [0; TEXT_MAX],
    };

    /// How many quick-reply chips this message has: the phone's suggestions, or the three fixed ones.
    pub fn quick_n(&self) -> usize {
        match self.sug_len.iter().filter(|&&l| l > 0).count() {
            0 => 3,
            n => n,
        }
    }
    pub fn quick(&self, i: usize) -> &str {
        if self.sug_len[0] == 0 {
            return QUICK[i.min(2)];
        }
        let i = i.min(2);
        core::str::from_utf8(&self.sug[i][..self.sug_len[i] as usize]).unwrap_or("")
    }
    fn set_suggestions(&mut self, t: &[u8]) {
        self.sug_len = [0; 3];
        let mut k = 0;
        for part in t.split(|&b| b == SEP) {
            if k == 3 {
                break;
            }
            let mut tmp = [0u8; SUG_MAX];
            let n = clean(&mut tmp, part) as usize;
            let mut s = &tmp[..n];
            while let [b' ', rest @ ..] = s {
                s = rest;
            }
            while let [rest @ .., b' '] = s {
                s = rest;
            }
            if !s.is_empty() {
                self.sug[k][..s.len()].copy_from_slice(s);
                self.sug_len[k] = s.len() as u8;
                k += 1;
            }
        }
    }

    /// Your last reply to this message, if you sent one; empty otherwise.
    pub fn mine(&self) -> &str {
        core::str::from_utf8(&self.mine[..self.mine_len as usize]).unwrap_or("")
    }
    /// The reply before your last one, kept so a second reply doesn't wipe the first.
    pub fn mine_before(&self) -> &str {
        core::str::from_utf8(&self.mine2[..self.mine2_len as usize]).unwrap_or("")
    }
    /// Records a reply: the previous one moves back a place, and the same text again changes nothing.
    pub fn set_mine(&mut self, t: &[u8]) {
        let mut tmp = [0u8; MINE_MAX];
        let mut n = clean(&mut tmp, t) as usize;
        // a cut in the middle of a word is fine, a trailing space is not
        while n > 0 && tmp[n - 1] == b' ' {
            n -= 1;
        }
        if n == 0 {
            self.mine_len = 0;
            self.mine2_len = 0;
            return;
        }
        if self.mine_len as usize == n && self.mine[..n] == tmp[..n] {
            return;
        }
        self.mine2 = self.mine;
        self.mine2_len = self.mine_len;
        self.mine = tmp;
        self.mine_len = n as u8;
    }

    pub fn repliable(&self) -> bool {
        self.flags & FLAG_REPLY != 0
    }
    pub fn app(&self) -> &str {
        core::str::from_utf8(&self.app[..self.app_len as usize]).unwrap_or("")
    }
    pub fn title(&self) -> &str {
        core::str::from_utf8(&self.title[..self.title_len as usize]).unwrap_or("")
    }
    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.text_len as usize]).unwrap_or("")
    }

    /// Minutes since the notification was posted, as of watch time `now` (ms).
    pub fn age_min(&self, now: u32) -> u32 {
        self.age0 as u32 + now.wrapping_sub(self.rx) / 60_000
    }

    fn push_text(&mut self, t: &[u8]) {
        let at = self.text_len as usize;
        let room = TEXT_MAX - at;
        self.text_len += clean(&mut self.text[at..at + t.len().min(room)], t);
    }
}

pub struct Store {
    pub items: [Item; MAX_ITEMS],
    pub len: usize,
}

impl Store {
    pub const fn new() -> Store {
        Store { items: [Item::EMPTY; MAX_ITEMS], len: 0 }
    }

    pub fn find(&self, id: u8) -> Option<usize> {
        self.items[..self.len].iter().position(|i| i.id == id)
    }

    pub fn remove(&mut self, id: u8) -> bool {
        let Some(i) = self.find(id) else { return false };
        self.items.copy_within(i + 1..self.len, i);
        self.len -= 1;
        true
    }

    pub fn unread(&self) -> usize {
        self.items[..self.len].iter().filter(|i| i.unread).count()
    }

    /// Applies one host message. Returns true when the list changed.
    pub fn apply(&mut self, m: &Host, now: u32) -> bool {
        match *m {
            Host::New { id, flags, age, app, title, text } => {
                self.remove(id);
                let mut it = Item::EMPTY;
                it.id = id;
                it.flags = flags;
                it.unread = true;
                it.rx = now;
                it.age0 = age;
                it.app_len = clean(&mut it.app, app);
                it.title_len = clean(&mut it.title, title);
                it.push_text(text);
                if self.len == MAX_ITEMS {
                    self.len -= 1;
                }
                self.items.copy_within(0..self.len, 1);
                self.items[0] = it;
                self.len += 1;
                true
            }
            Host::More { id, text } => match self.find(id) {
                Some(i) => {
                    self.items[i].push_text(text);
                    true
                }
                None => false,
            },
            Host::Quick { id, text } => match self.find(id) {
                Some(i) => {
                    self.items[i].set_suggestions(text);
                    true
                }
                None => false,
            },
            Host::Mine { id, text } => match self.find(id) {
                Some(i) => {
                    self.items[i].set_mine(text);
                    self.items[i].unread = false;
                    true
                }
                None => false,
            },
            Host::Who { id, who } => match self.find(id) {
                Some(i) => {
                    self.items[i].who = who;
                    true
                }
                None => false,
            },
            Host::PicBegin { .. } | Host::PicData { .. } | Host::PicEnd { .. } => false,
            Host::Del { id } => self.remove(id),
            Host::Sync { .. } | Host::Ack { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_msg(id: u8, text: &str) -> Vec<u8> {
        let mut v = vec![b'N', id, 1, 3];
        v.extend_from_slice(b"WhatsApp");
        v.push(SEP);
        v.extend_from_slice(b"Mum");
        v.push(SEP);
        v.extend_from_slice(text.as_bytes());
        v
    }

    #[test]
    fn parses_every_kind() {
        let m = new_msg(7, "hi there");
        match parse(&m).unwrap() {
            Host::New { id, flags, age, app, title, text } => {
                assert_eq!((id, flags, age), (7, 1, 3));
                assert_eq!((app, title, text), (&b"WhatsApp"[..], &b"Mum"[..], &b"hi there"[..]));
            }
            _ => panic!(),
        }
        assert_eq!(parse(&[b'D', 9]), Some(Host::Del { id: 9 }));
        assert_eq!(parse(&[b'A', 9, 1]), Some(Host::Ack { id: 9, status: 1 }));
        assert_eq!(parse(&[b'S', 4]), Some(Host::Sync { count: 4 }));
        assert_eq!(parse(&[b'T', 2, b'x']), Some(Host::More { id: 2, text: b"x" }));
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[b'Z', 1, 2, 3]), None);
        assert_eq!(parse(&[b'N', 1, 1]), None);
    }

    #[test]
    fn new_item_goes_first_and_replaces_same_id() {
        let mut s = Store::new();
        for (id, t) in [(1, "a"), (2, "b"), (3, "c")] {
            let m = new_msg(id, t);
            assert!(s.apply(&parse(&m).unwrap(), 0));
        }
        assert_eq!(s.items[0].id, 3);
        let m = new_msg(1, "updated");
        s.apply(&parse(&m).unwrap(), 5);
        assert_eq!((s.len, s.items[0].id, s.items[0].text()), (3, 1, "updated"));
        assert_eq!(s.items[1].id, 3);
    }

    #[test]
    fn full_store_drops_the_oldest() {
        let mut s = Store::new();
        for id in 1..=12u8 {
            let m = new_msg(id, "x");
            s.apply(&parse(&m).unwrap(), 0);
        }
        assert_eq!(s.len, MAX_ITEMS);
        assert_eq!(s.items[0].id, 12);
        assert_eq!(s.items[MAX_ITEMS - 1].id, 3);
    }

    #[test]
    fn more_text_appends_and_caps() {
        let mut s = Store::new();
        let m = new_msg(1, "start ");
        s.apply(&parse(&m).unwrap(), 0);
        s.apply(&Host::More { id: 1, text: b"middle " }, 0);
        assert_eq!(s.items[0].text(), "start middle ");
        s.apply(&Host::More { id: 1, text: &[b'z'; 400] }, 0);
        assert_eq!(s.items[0].text().len(), TEXT_MAX);
        assert!(!s.apply(&Host::More { id: 99, text: b"x" }, 0));
    }

    #[test]
    fn suggestions_replace_the_fixed_chips() {
        let mut s = Store::new();
        let m = new_msg(1, "dinner?");
        s.apply(&parse(&m).unwrap(), 0);
        assert_eq!((s.items[0].quick_n(), s.items[0].quick(1)), (3, "On my way"));
        let q = b"Q\x01 Sounds good \x1fWhat time?\x1f\x1fNo thanks";
        assert!(s.apply(&parse(q).unwrap(), 0));
        let it = &s.items[0];
        assert_eq!((it.quick_n(), it.quick(0), it.quick(1), it.quick(2)), (3, "Sounds good", "What time?", "No thanks"));
        assert!(s.apply(&parse(b"Q\x01Ok").unwrap(), 0));
        assert_eq!((s.items[0].quick_n(), s.items[0].quick(0)), (1, "Ok"));
        // empty list goes back to the fixed chips, unknown id is ignored
        assert!(s.apply(&parse(b"Q\x01").unwrap(), 0));
        assert_eq!(s.items[0].quick(0), "Yes");
        assert!(!s.apply(&parse(b"Q\x63Ok").unwrap(), 0));
        let long = b"Q\x01This suggestion is much too long to keep";
        s.apply(&parse(long).unwrap(), 0);
        assert_eq!(s.items[0].quick(0).len(), SUG_MAX);
    }

    #[test]
    fn your_reply_stays_with_the_message() {
        let mut s = Store::new();
        s.apply(&parse(&new_msg(1, "dinner?")).unwrap(), 0);
        assert_eq!(s.items[0].mine(), "");
        assert!(s.apply(&parse(b"M\x01Yep grabbing it now").unwrap(), 0));
        assert_eq!((s.items[0].mine(), s.items[0].unread), ("Yep grabbing it now", false));
        // the same text again changes nothing; a second reply keeps the first
        s.apply(&parse(b"M\x01Yep grabbing it now").unwrap(), 0);
        assert_eq!(s.items[0].mine_before(), "");
        s.apply(&parse(b"M\x01And bread").unwrap(), 0);
        assert_eq!((s.items[0].mine(), s.items[0].mine_before()), ("And bread", "Yep grabbing it now"));
        let long = b"M\x01This reply is longer than the thirty-six bytes kept";
        s.apply(&parse(long).unwrap(), 0);
        assert_eq!(s.items[0].mine().len(), MINE_MAX);
        assert!(!s.apply(&parse(b"M\x63Ok").unwrap(), 0));
        // a new message from the same chat starts the thread over
        s.apply(&parse(&new_msg(1, "and bread")).unwrap(), 0);
        assert_eq!((s.items[0].mine(), s.items[0].mine_before()), ("", ""));
    }

    #[test]
    fn remove_and_unread() {
        let mut s = Store::new();
        for id in 1..=3u8 {
            let m = new_msg(id, "x");
            s.apply(&parse(&m).unwrap(), 0);
        }
        assert_eq!(s.unread(), 3);
        assert!(s.remove(2));
        assert!(!s.remove(2));
        assert_eq!((s.len, s.items[0].id, s.items[1].id), (2, 3, 1));
    }

    #[test]
    fn text_is_ascii_clean() {
        let mut s = Store::new();
        let mut m = new_msg(1, "");
        m.extend_from_slice(&[b'a', 0xC3, 0xA9, b'\n', b'b']);
        s.apply(&parse(&m).unwrap(), 0);
        assert_eq!(s.items[0].text(), "a?? b");
    }

    #[test]
    fn age_advances_with_the_watch_clock() {
        let mut s = Store::new();
        let m = new_msg(1, "x");
        s.apply(&parse(&m).unwrap(), 1000);
        assert_eq!(s.items[0].age_min(1000), 3);
        assert_eq!(s.items[0].age_min(1000 + 125_000), 5);
    }

    #[test]
    fn reply_chunks() {
        let mut out = [0u8; 128];
        let m = reply(&mut out, 9, true, &[b'a'; 200]);
        assert_eq!((m.len(), m[0], m[1], m[2]), (128, b'R', 9, 1));
        let m = reply(&mut out, 9, false, b"hello");
        assert_eq!(m, b"R\x09\x00hello");
    }
}
