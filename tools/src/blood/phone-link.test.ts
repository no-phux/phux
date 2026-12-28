import { expect, test } from "bun:test";
import { byOwner, given, missing } from "./phone-link.ts";

const LOG = `Undefined symbols for architecture arm64:
  "_phux_native_title", referenced from:
      _draw in libBloodPhone.a[2](a.o)
      _open in libBloodPhone.a[2](a.o)
  "_ui_host_open", referenced from:
      _draw in libBloodPhone.a[2](a.o)
  "_fork", referenced from:
      _spawn in libBloodPhone.a[3](b.o)
  "_ui_host_open", referenced from:
      _more in libBloodPhone.a[4](c.o)
ld: symbol(s) not found for architecture arm64
`;

test("each missing symbol is named once", () => {
  expect(missing(LOG)).toEqual(["_fork", "_phux_native_title", "_ui_host_open"]);
  expect(missing("ld: framework 'Nope' not found\n")).toEqual([]);
});

test("symbols go to who gives them", () => {
  expect([...byOwner(missing(LOG))]).toEqual([
    ["other", ["fork"]],
    ["phux_native", ["phux_native_title"]],
    ["ui", ["ui_host_open"]],
  ]);
});
test("what the view exports is given", () => {
  const view = `@MainActor @_cdecl("ui_host_open")\nfunc open() {}\n`;
  expect([...given(view)]).toEqual(["_ui_host_open"]);
});
