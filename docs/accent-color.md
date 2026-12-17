# Accent color (loader of 2026-12-13, no ABI bump)

An app can read the active watch face and the accent color the user picked for it in the face editor
(long press the face -> its gear -> **Colour**). Stock side: `docs/recon.md`, "Watch face boot guard" (the
face list `WfmPara`). Emulator proof: `scripts/accent_e2e.py` on the fork, and the app
[accent-color](https://github.com/cmf-tech-community/apps/tree/main/apps/accent-color) that this service was
built for.

## What the watch stores

The accent is a **per-face index**, not an RGB value. The user's choice lives in the face list in RAM,
`WfmPara` at `0x3801AE50` (JX402 1.0.0.73), in the active style's entry at `+7` (entries are 16 B from
`0xC`). The face's own resources map the index to a color; the editor cycles the indices (swipe up = next,
down = previous, crown press sets it), 1 to 10 (`0` = not set, "Already the last colour" at 10). The stock
saves the list to NAND (data_storage type 1), so the choice survives a reboot.

Because the palette belongs to the face, no color *names* exist on the watch. `wp2_core::accent::PALETTE`
is the WP2 Activity Mood palette, sampled from the panel in the emulator (the emulator dims colors, so a
shade may read darker than on the watch).

## Watch 3 Pro

The same entry layout on 1.0.1.77, with the list at `0x38026CAC` (`wfguard::WP3`). Turning the crown in the
Duskscape editor writes 1 to 7 to `+7`: orange, grey, red, yellow, green, cream, mint
(`cmf_wp2_app::accent::PALETTE_WP3`, sampled from the editor's color dots in the emulator). The other faces' colors are
not sampled.

## The call

SDK: `cmf_wp2_app::accent::Accent`.

```rust
use cmf_wp2_app::accent::Accent;
let Ok(accent) = Accent::open(api) else { /* older loader: no accent service */ };
let face = accent.face()?;        // Face { count, active, att, kind, id, color }
face.color;                      // the index, e.g. 1
face.color();                    // Some(("Red", 0xA141)) from the watch's palette, None when the face is not sampled
face.kind_name();                // "Built-in" | "Album" | "Download"
```

- `Accent::open(api)` probes the service once: `Err(UNSUPPORTED)` (`-95`) on a loader without it, or when
  `abi_minor < 2`.
- `face()` returns the active face and its color index. `count()` 0 means the face list is not ready yet
  (the response is zeroed) - retry after a moment or on `RESUME`.
- The index is what the editor shows; show it even when the palette has no name for it (`Color N`).

## Wire format

A batch holding one ACCENT record, alone, `wp2_core::accent::request`:

```text
[0x1E, 0x80, 0x00, 0x00, op, index_lo, index_hi, 0, <124 bytes of response space>]
 ^ opcode  ^ payload length 128    ^ operation (0 = face)  ^ index u16 LE, 0
```

132 bytes in all (`wp2_core::accent::RECORD`). The loader fills the response space (offsets from the
record start):

| Offset | Field |
|---|---|
| 8 | magic u32 LE `0x3DAFB58D` |
| 12 | face count |
| 13 | active face index |
| 14 | active face attributes |
| 15 | active face kind (0 built-in, 1 album/photo, 2 download) |
| 16 | **accent color index** |
| 17 | model: 0 Watch Pro 2, 1 Watch 3 Pro |
| 20 | active face id u32 LE |

Returns 0 (response filled), 1 (face list not ready, response zeroed), `-22` (malformed request), `-95`
(Watch 3 Pro loader before it had the face list).

`0x1E` is the first opcode free after the memory arena's `0x1D`; an older loader answers `-22` to it.

## For agents

- Read the current accent:
  `Accent::open(api)` then `face()`; use `face.color` (index), `face.color()` (name and RGB565, if known),
  `face.kind_name()` and `face.id`.
- Do not invent color names: the watch stores only the index, and the palette is the face's
  (`wp2_core::accent::PALETTE` covers the stock WP2 face).
- The service runs on the UI thread like storage: call it from the app thread, not in a busy loop; one
  call per screen or `RESUME` is enough (the value only changes while the editor is open, and the face
  is not visible then).
- To draw the color: `lv::Prop::BgColor` with `i32::from(rgb565)`, a circle with `stock::CIRCLE`.
- Verify changes in the emulator (`scripts/accent_e2e.py` on the fork) before a watch gets anything.
