// Keep only what the browser client uses of an engine module: its calls and no
// debug metadata. Fails, leaving the file alone, when a call is missing.
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';

// Every function the client looks up in src/vt.rs and src/vt/*, and what the
// smoke test calls.
const CALLS = [
  'ghostty_wasm_alloc', 'ghostty_wasm_free', 'ghostty_free',
  'ghostty_wasm_alloc_opaque', 'ghostty_wasm_take_opaque', 'ghostty_wasm_free_opaque',
  'ghostty_terminal_new', 'ghostty_terminal_free', 'ghostty_terminal_get', 'ghostty_terminal_set',
  'ghostty_terminal_vt_write', 'ghostty_terminal_resize', 'ghostty_terminal_scroll_viewport',
  'ghostty_terminal_grid_ref', 'ghostty_grid_ref_hyperlink_uri',
  'ghostty_formatter_terminal_new', 'ghostty_formatter_set', 'ghostty_formatter_format_alloc', 'ghostty_formatter_free',
  'ghostty_render_state_new', 'ghostty_render_state_free', 'ghostty_render_state_update',
  'ghostty_render_state_get', 'ghostty_render_state_clean', 'ghostty_render_state_row_iterator_new',
  'ghostty_render_state_row_iterator_free', 'ghostty_render_state_row_iterator_next',
  'ghostty_render_state_row_iterator_next_dirty',
  'ghostty_render_state_row_get', 'ghostty_render_state_row_cells_new',
  'ghostty_render_state_row_cells_free', 'ghostty_render_state_row_cells_next',
  'ghostty_render_state_row_cells_get', 'ghostty_unicode_codepoint_width',
  'ghostty_snapshot_encode_alloc', 'ghostty_snapshot_decoder_new', 'ghostty_snapshot_decoder_free',
  'ghostty_snapshot_decoder_set', 'ghostty_snapshot_decoder_get', 'ghostty_snapshot_decoder_ready',
  'ghostty_snapshot_decoder_next',
];
const CUSTOM = 0, EXPORT = 7, FUNCTION = 0;

const path = process.argv[2];
assert.ok(path, 'usage: node clients/phux-web/scripts/prepare-vt-wasm.mjs ARTIFACT');
const bytes = readFileSync(path);
await WebAssembly.compile(bytes); // Validate section bounds/LEB encodings first.
let offset = 8;
function uleb() {
  let value = 0, shift = 0, byte;
  do {
    byte = bytes[offset++];
    value += (byte & 127) * 2 ** shift;
    shift += 7;
  } while (byte & 128);
  return value;
}
function leb(value) {
  const out = [];
  do {
    const low = value & 127;
    value >>>= 7;
    out.push(value ? low | 128 : low);
  } while (value);
  return Buffer.from(out);
}
/** The export section at `offset` without the functions the client does not call. */
function calledExports() {
  const kept = [];
  for (let count = uleb(); count > 0; count--) {
    const start = offset;
    const length = uleb();
    const name = bytes.toString('utf8', offset, offset + length);
    offset += length;
    const kind = bytes[offset++];
    uleb();
    if (kind !== FUNCTION || CALLS.includes(name)) kept.push(bytes.subarray(start, offset));
  }
  const body = Buffer.concat([leb(kept.length), ...kept]);
  return Buffer.concat([Buffer.from([EXPORT]), leb(body.length), body]);
}
const sections = [bytes.subarray(0, 8)];
while (offset < bytes.length) {
  const start = offset;
  const id = bytes[offset++];
  const length = uleb();
  const end = offset + length;
  // Custom sections hold names, debug paths and producers; none affect execution.
  if (id === EXPORT) sections.push(calledExports());
  else if (id !== CUSTOM) sections.push(bytes.subarray(start, end));
  offset = end;
}
const prepared = Buffer.concat(sections);
const module = await WebAssembly.compile(prepared);
// the vt driver instantiates the engine with an empty import object.
assert.deepEqual(WebAssembly.Module.imports(module), [], 'engine imports nothing');
const { exports: e } = await WebAssembly.instantiate(module, {});
assert.ok(e.memory instanceof WebAssembly.Memory, 'exported memory');
// The bell and snapshot-reader callbacks are installed by growing this table.
assert.ok(e.__indirect_function_table instanceof WebAssembly.Table, 'exported function table');
for (const name of CALLS) assert.equal(typeof e[name], 'function', `export ${name}`);
assert.equal(e.ghostty_formatter_terminal_new.length, 3, '1.0 formatter constructor');
assert.equal(e.ghostty_snapshot_decoder_next.length, 1, 'stock incremental decoder');
writeFileSync(path, prepared);
console.log(`browser calls verified; removed ${bytes.length - prepared.length} bytes`);
