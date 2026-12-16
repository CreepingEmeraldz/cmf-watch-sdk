//! ACCENT service: the active watch face and its accent color for apps (docs/abi-1.4.md, "Accent color").
//! WP2 only. UI thread, like storage:: the app thread waits in `lv::submit` while this runs.
use wp2_core::accent::{self, Face};

/// WfmPara, the stock's face list in RAM (docs/recon.md, "Watch face boot guard": 0x3801AE50 on 1.0.0.73).
const PARA: usize = 0x3801_AE50;

/// UI thread; `buf` is the whole ACCENT record in the app block, already range-checked by lv::submit.
#[cfg_attr(feature = "wp3", allow(unused_variables))]
pub fn execute(buf: &mut [u8]) -> i32 {
    #[cfg(feature = "wp3")]
    return -95; // ENOTSUP: the face list address is the Watch Pro 2's
    #[allow(unreachable_code)]
    {
        let Some((op, index)) = accent::request(buf) else { return -22 };
        if op != accent::OP_FACE || index != 0 {
            return -22;
        }
        let raw = unsafe { core::slice::from_raw_parts(PARA as *const u8, accent::PARA_SIZE) };
        let out = &mut buf[8..];
        match Face::parse(raw) {
            Some(f) => {
                f.response(out);
                0
            }
            // not initialised yet: no face list to report
            None => {
                out.fill(0);
                1
            }
        }
    }
}
