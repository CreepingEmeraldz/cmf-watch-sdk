//! The active watch face's accent color (ACCENT). See `docs/abi-1.4.md`, "Accent color".
//! Calls run synchronously on the app thread. An older loader returns `UNSUPPORTED`.
use crate::Api;
use core::sync::atomic::{AtomicBool, Ordering};
pub const UNSUPPORTED: i32 = -95;
pub const RESPONSE: usize = 124;
/// Album style entries in a response.
pub const STYLES: usize = 8;
static BUSY: AtomicBool = AtomicBool::new(false);
static mut REQUEST: [u8; 132] = [0; 132];

/// One album style: its id, position and color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub id: u16,
    pub x: i16,
    pub y: i16,
    pub color: u16,
}

impl Style {
    /// The color as `#RRGGBB`: the stored value is RGB565.
    pub fn rgb565_hex(&self) -> [u8; 7] {
        let (r, g, b) = (((self.color >> 11) & 0x1F) as u8, ((self.color >> 5) & 0x3F) as u8, (self.color & 0x1F) as u8);
        let (r, g, b) = ((r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2));
        let mut out = *b"#000000";
        for (i, v) in [r, g, b].into_iter().enumerate() {
            out[1 + 2 * i] = b"0123456789ABCDEF"[usize::from(v >> 4)];
            out[2 + 2 * i] = b"0123456789ABCDEF"[usize::from(v & 15)];
        }
        out
    }
}

/// The album ("photo") face's config: the selected style in the header, then the styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Album {
    /// Set when the file holds styles.
    pub flag: u8,
    pub count: u8,
    /// The selected style: the one on screen.
    pub selected: Style,
    styles: [Style; STYLES],
}

impl Album {
    /// Style `i` of the file, `i < count()`.
    pub fn style(&self, i: usize) -> Option<Style> {
        (i < self.count()).then(|| self.styles[i])
    }

    /// Styles in the file, `STYLES` at most.
    pub fn count(&self) -> usize {
        usize::from(self.count).min(STYLES)
    }

    fn parse(b: &[u8; RESPONSE]) -> Album {
        let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let i16_at = |o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
        let mut a = Album {
            flag: b[4],
            count: b[5],
            selected: Style { x: i16_at(6), id: u16_at(8), y: i16_at(10), color: u16_at(12) },
            styles: [Style::default(); STYLES],
        };
        for (i, s) in a.styles.iter_mut().enumerate() {
            let o = 14 + i * 8;
            *s = Style { id: u16_at(o), x: i16_at(o + 2), y: i16_at(o + 4), color: u16_at(o + 6) };
        }
        a
    }
}

/// The ACCENT service.
pub struct Accent<'a>(&'a Api);

impl<'a> Accent<'a> {
    /// Probes the service: `Err(UNSUPPORTED)` on a loader without it.
    pub fn open(api: &'a Api) -> Result<Self, i32> {
        if api.abi_minor < 2 {
            return Err(UNSUPPORTED);
        }
        let a = Self(api);
        a.album().map(|_| a).map_err(|e| if e == -22 { UNSUPPORTED } else { e })
    }

    fn call(&self, op: u8, index: u16) -> Result<[u8; RESPONSE], i32> {
        if BUSY.swap(true, Ordering::Acquire) {
            return Err(-16);
        }
        let p = core::ptr::addr_of_mut!(REQUEST);
        unsafe {
            p.write([0; 132]);
            let b = &mut *p;
            b[..4].copy_from_slice(&[0x1E, 128, 0, 0]);
            b[4] = op;
            b[5..7].copy_from_slice(&index.to_le_bytes());
        }
        let rc = (self.0.lv_submit)(p.cast(), 132);
        let mut out = [0u8; RESPONSE];
        if rc >= 0 {
            unsafe {
                out.copy_from_slice(&(&*p)[8..]);
            }
        }
        BUSY.store(false, Ordering::Release);
        if rc < 0 { Err(rc) } else { Ok(out) }
    }

    /// The album config of the active face: `count()` is 0 when the face keeps none.
    pub fn album(&self) -> Result<Album, i32> {
        let b = self.call(0, 0)?;
        Ok(Album::parse(&b))
    }
}
