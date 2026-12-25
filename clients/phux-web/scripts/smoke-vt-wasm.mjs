// Behavioral smoke of a ghostty-vt.wasm candidate through the calls
// the vt driver makes: write VT bytes, then read the cursor, title, a DEC mode,
// and a styled cell back. Run after prepare-vt-wasm.mjs has frozen the ABI.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const path = process.argv[2];
assert.ok(path, 'usage: node clients/phux-web/scripts/smoke-vt-wasm.mjs ARTIFACT');
const { instance } = await WebAssembly.instantiate(readFileSync(path), {});
const e = instance.exports;
const view = () => new DataView(e.memory.buffer);
const ok = (status, what) => assert.equal(status, 0, `${what} failed with ${status}`);
// A pointer or a size_t in memory is 64 bits, as natively.
const readWord = (at) => Number(view().getBigUint64(at, true));
const writeWord = (at, value) => view().setBigUint64(at, BigInt(value), true);
const slot = e.ghostty_alloc(0, 8);
const opaque = (status, what) => {
  ok(status, what);
  const handle = readWord(slot);
  assert.notEqual(handle, 0, `${what} handle`);
  return handle;
};
const terminal = opaque(e.ghostty_terminal_new(0, slot, 20, 3), 'terminal_new');
const input = new TextEncoder().encode('\x1b]2;smoke ✓\x07\x1b[?1002h\x1b[38;2;255;0;0mR\x1b[0m');
const inputPtr = e.ghostty_alloc(0, input.length);
new Uint8Array(e.memory.buffer, inputPtr, input.length).set(input);
e.ghostty_terminal_vt_write(terminal, inputPtr, input.length);
e.ghostty_free(0, inputPtr, input.length);

const out = e.ghostty_alloc(0, 32);
const get = (tag, what) => {
  writeWord(out, 0);
  ok(e.ghostty_terminal_get(terminal, tag, out), what);
};
get(3, 'CURSOR_X');
assert.equal(view().getUint16(out, true), 1, 'cursor advanced past R');
get(12, 'TITLE');
const title = new Uint8Array(e.memory.buffer, readWord(out), readWord(out + 8));
assert.equal(new TextDecoder().decode(title), 'smoke ✓', 'OSC 2 title');
for (const [mode, expected] of [[1002, true], [1003, false]]) {
  view().setUint32(out, mode, true); // GhosttyTerminalModeConfig { mode, value: false }
  ok(e.ghostty_terminal_get(terminal, 37, out), `MODE ${mode}`);
  assert.equal(view().getUint8(out + 2) !== 0, expected, `DEC mode ${mode}`);
}

const state = opaque(e.ghostty_render_state_new(0, slot), 'render_state_new');
const rows = opaque(e.ghostty_render_state_row_iterator_new(0, slot), 'row_iterator_new');
const cells = opaque(e.ghostty_render_state_row_cells_new(0, slot), 'row_cells_new');
ok(e.ghostty_render_state_update(state, terminal), 'render_state_update');
ok(e.ghostty_render_state_get(state, 1, out), 'render COLS');
assert.equal(view().getUint16(out, true), 20, 'render cols');
writeWord(out, rows);
ok(e.ghostty_render_state_get(state, 4, out), 'render ROW_ITERATOR');
assert.notEqual(e.ghostty_render_state_row_iterator_next(rows), 0, 'first row');
writeWord(out, cells);
ok(e.ghostty_render_state_row_get(rows, 3, out), 'row CELLS');
assert.notEqual(e.ghostty_render_state_row_cells_next(cells), 0, 'first cell');
writeWord(out, out + 24); // GhosttyCodepointBuffer { ptr, cap, len }
writeWord(out + 8, 1);
writeWord(out + 16, 0);
ok(e.ghostty_render_state_row_cells_get(cells, 4, out), 'cell GRAPHEMES_BUF');
assert.equal(readWord(out + 16), 1, 'one base codepoint');
assert.equal(view().getUint32(out + 24, true), 'R'.codePointAt(0), 'first cell grapheme');
ok(e.ghostty_render_state_row_cells_get(cells, 6, out), 'cell FG_COLOR');
assert.deepEqual([0, 1, 2].map((i) => view().getUint8(out + i)), [255, 0, 0], 'truecolor fg');

e.ghostty_free(0, out, 32);
e.ghostty_render_state_row_cells_free(cells);
e.ghostty_render_state_row_iterator_free(rows);
e.ghostty_render_state_free(state);
e.ghostty_terminal_free(terminal);
e.ghostty_free(0, slot, 8);
console.log(`engine smoke passed: ${path}`);
