//! ABI constants from ghostty's `include/ghostty/vt.h`, as phux's engine lays it
//! out in a browser: arguments are wasm32's, but a pointer or a `size_t` in
//! memory is a [`WORD`] of 64 bits, as on every other target.

/// Bytes of a pointer or `size_t` in memory.
pub(super) const WORD: u32 = 8;

pub(super) const TERMINAL_OPT_SCROLLBACK_MAX_BYTES: f64 = 28.0;
pub(super) const TERMINAL_OPT_SCROLLBACK_MAX_LINES: f64 = 29.0;
pub(super) const TERMINAL_DATA_SCROLLBACK_MAX_BYTES: f64 = 34.0;
pub(super) const TERMINAL_DATA_SCROLLBACK_MAX_LINES: f64 = 35.0;

// ── ABI constants (from include/ghostty/vt.h) ────────────────────────────────
pub(super) const GHOSTTY_SUCCESS: i32 = 0;
pub(super) const GHOSTTY_NO_VALUE: i32 = -4;
// `GhosttySnapshotDecoderOption` / `GhosttySnapshotDecoderData` tags.
pub(super) const SNAPSHOT_DECODER_OPT_MAX_CONTINUATION_BYTES: f64 = 1.0;
pub(super) const SNAPSHOT_DECODER_DATA_PROGRESS_ROWS: f64 = 6.0;
pub(super) const SNAPSHOT_DECODER_DATA_PROGRESS_REMAINING: f64 = 7.0;
pub(super) const SNAPSHOT_DECODER_DATA_PROGRESS_KIND: f64 = 11.0;
pub(super) const SNAPSHOT_PROGRESS_PAGE: u32 = 0;
pub(super) const SNAPSHOT_PROGRESS_IMAGE: u32 = 1;
// `GhosttyReader`: `{ read: fn-table index, userdata: ptr }`, passed by pointer.
pub(super) const READER_SIZE: u32 = 2 * WORD;
// RenderStateData (whole-frame reads via ghostty_render_state_get)
pub(super) const RENDER_STATE_DATA_COLS: f64 = 1.0;
pub(super) const RENDER_STATE_DATA_ROWS: f64 = 2.0;
pub(super) const RENDER_STATE_DATA_ROW_ITERATOR: f64 = 4.0;
pub(super) const RENDER_STATE_DATA_COLOR_BG: f64 = 5.0;
pub(super) const RENDER_STATE_DATA_COLOR_FG: f64 = 6.0;
// RenderStateRowData (per-row reads via ghostty_render_state_row_get)
pub(super) const RENDER_STATE_ROW_DATA_CELLS: f64 = 3.0;

// `ghostty_terminal_get` data tags (GhosttyTerminalData in ghostty/vt/terminal.h).
pub(super) const TERMINAL_DATA_CURSOR_X: f64 = 3.0;
pub(super) const TERMINAL_DATA_CURSOR_Y: f64 = 4.0;
pub(super) const TERMINAL_DATA_CURSOR_VISIBLE: f64 = 7.0;
pub(super) const TERMINAL_DATA_TITLE: f64 = 12.0;
pub(super) const TERMINAL_DATA_VIEWPORT_ACTIVE: f64 = 32.0;
pub(super) const TERMINAL_DATA_SCROLLBAR: f64 = 9.0;
pub(super) const TERMINAL_DATA_MOUSE_TRACKING: f64 = 11.0;
pub(super) const TERMINAL_DATA_MODE: f64 = 37.0;
// `GhosttyTerminalModeConfig`: `{ mode: u16, value: bool }`.
pub(super) const MODE_CONFIG_VALUE_OFFSET: u32 = 2;
pub(super) const TERMINAL_OPT_BELL: f64 = 3.0;
/// Room for the largest value read through a terminal's scratch: a `GhosttyString`.
pub(super) const SCRATCH_SIZE: u32 = 2 * WORD;
/// Longest title read back; OSC 0/2 titles are short, a hostile one is not.
pub(super) const MAX_TITLE_BYTES: u32 = 1024;
/// Longest OSC 8 URI read back; a longer one is not offered as a link.
pub(super) const MAX_HYPERLINK_BYTES: u32 = 8 * 1024;
pub(super) const GHOSTTY_OUT_OF_SPACE: i32 = -3;
// `GhosttyPoint`: a u32 tag, then an 8-aligned coordinate `{ x: u16, y: u32 }`;
// passed by pointer on wasm32.
pub(super) const POINT_SIZE: u32 = 24;
pub(super) const POINT_TAG_VIEWPORT: u32 = 1;
// Frozen 1.0 `GhosttyGridRef`: `{ node: ptr, x: u16, y: u16 }`.
pub(super) const GRID_REF_SIZE: u32 = 16;
// Frozen `GhosttySelection`: `{ start: GridRef, end: GridRef, rectangle: bool }`.
pub(super) const SELECTION_SIZE: u32 = 40;
pub(super) const FORMATTER_OPT_UNWRAP: f64 = 2.0;
pub(super) const FORMATTER_OPT_SELECTION: f64 = 4.0;
pub(super) const SCROLL_VIEWPORT_TOP: u32 = 0;
/// A one-function module that re-exports its imported JS function as a wasm
/// function, the only kind a `funcref` table accepts: the engine's bell
/// option takes an indirect-function-table index, not a JS callback.
/// `(module (type (func (param i32 i32))) (import "e" "f" (func (type 0)))
/// (export "f" (func 0)))`.
pub(super) const BELL_TRAMPOLINE_WASM: [u8; 32] = [
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version
    0x01, 0x06, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x00, // type: (i32, i32) -> ()
    0x02, 0x07, 0x01, 0x01, 0x65, 0x01, 0x66, 0x00, 0x00, // import "e" "f"
    0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00, // export "f"
];
/// The same re-export for the snapshot decoder's `GhosttyReaderFn`:
/// `(func (param i32 i32 i32 i32) (result i32))`.
pub(super) const READER_TRAMPOLINE_WASM: [u8; 35] = [
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version
    0x01, 0x09, 0x01, 0x60, 0x04, 0x7f, 0x7f, 0x7f, 0x7f, 0x01, 0x7f, // type
    0x02, 0x07, 0x01, 0x01, 0x65, 0x01, 0x66, 0x00, 0x00, // import "e" "f"
    0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00, // export "f"
];
// `GhosttyTerminalScrollViewport`: a u32 tag, then an 8-aligned value union
// whose `delta` is a signed word; passed by pointer on wasm32.
pub(super) const SCROLL_VIEWPORT_SIZE: u32 = 24;
pub(super) const SCROLL_VIEWPORT_VALUE_OFFSET: u32 = 8;
pub(super) const SCROLL_VIEWPORT_BOTTOM: u32 = 1;
pub(super) const SCROLL_VIEWPORT_DELTA: u32 = 2;
// RenderStateRowCellsData (per-cell reads via ghostty_render_state_row_cells_get)
pub(super) const ROW_CELLS_DATA_STYLE: f64 = 2.0;
// Frozen GhosttyStyle C ABI: three four-byte colors, flags:u16, reserved:u16.
pub(super) const CELL_STYLE_SIZE: u32 = 16;
pub(super) const CELL_STYLE_FLAGS_OFFSET: u32 = 12;
pub(super) const CELL_STYLE_FLAG_INVERSE: u8 = 1 << 4;
pub(super) const ROW_CELLS_DATA_GRAPHEMES_BUF: f64 = 4.0;
// GhosttyCodepointBuffer { ptr, cap, len }, followed by one base codepoint.
pub(super) const CODEPOINT_BUFFER_SIZE: u32 = 3 * WORD;
pub(super) const GRAPHEME_SCRATCH_SIZE: u32 = CODEPOINT_BUFFER_SIZE + 4;
pub(super) const ROW_CELLS_DATA_BG_COLOR: f64 = 5.0;
pub(super) const ROW_CELLS_DATA_FG_COLOR: f64 = 6.0;
