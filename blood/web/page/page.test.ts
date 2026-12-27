import { describe, expect, test } from "bun:test";
import { aimOf } from "./address.ts";
import { rowsIn } from "./draw.ts";
import { bytesOf, mouseOf, pasteOf, type Press } from "./keys.ts";
import { whyNot } from "./refused.ts";
import { toldIn } from "./told.ts";

const SECRET = "0123456789abcdef".repeat(4);
const link = (url: string) =>
  aimOf(`https://phux.sh/connect?url=${encodeURIComponent(url)}#token=${SECRET}`);

describe("the address", () => {
  test("a link says that it is one, and its secret is in no address that is dialed", () => {
    expect(link("wss://box.example:8787")).toEqual({
      url: "wss://box.example:8787/",
      secret: SECRET,
      session: "",
      watches: false,
      shared: true,
    });
  });
  test("an invitation is not tried, and says where it can be used", () => {
    const invitation = `https://phux.sh/connect?url=wss://box.example&name=plan#enroll=abc&token=${SECRET}`;
    expect(aimOf(invitation)).toContain("phux chat join");
    expect(aimOf(invitation)).not.toContain(SECRET);
  });
  test("nothing unencrypted goes to another computer", () => {
    for (const url of [
      "ws://box.example",
      "http://box.example",
      "javascript:1",
      "wss://a:b@box.example",
      "no",
    ])
      expect(link(url)).toBeString();
    expect(link("ws://127.0.0.1:9")).toMatchObject({ url: "ws://127.0.0.1:9/" });
  });
  test("without an address it is the server that the page is from, if that is this computer", () => {
    expect(aimOf(`http://127.0.0.1:9/#token=${SECRET}`)).toMatchObject({
      url: "ws://127.0.0.1:9/ws",
      watches: false,
      shared: false,
    });
    expect(aimOf(`https://phux.sh/connect#token=${SECRET}`)).toBeString();
  });
  test("a secret that is cut short, or in the open part, is none", () => {
    expect(aimOf(`http://127.0.0.1:9/#token=${SECRET.slice(1)}`)).toBeString();
    expect(aimOf(`http://127.0.0.1:9/?token=${SECRET}`)).toBeString();
  });
});

const key = (key: string, more: Partial<Press> = {}): Press => ({
  key,
  code: "",
  shiftKey: false,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  altGraph: false,
  ...more,
});

describe("keys", () => {
  test("text and what the browser needs is left to it", () => {
    for (const e of [
      key("a"),
      key("é"),
      key("c", { metaKey: true }),
      key("@", { altGraph: true, ctrlKey: true, altKey: true }),
      key("V", { ctrlKey: true, shiftKey: true, code: "KeyV" }),
      key("Shift", { shiftKey: true }),
    ])
      expect(bytesOf(e, false)).toBeUndefined();
  });
  test("keys without text and with modifiers go as Kitty has them", () => {
    expect(bytesOf(key("Enter"), false)).toBe("\r");
    expect(bytesOf(key("Enter", { shiftKey: true }), false)).toBe("\x1b[13;2u");
    expect(bytesOf(key("ArrowUp"), false)).toBe("\x1b[57352;1u");
    expect(bytesOf(key("a", { ctrlKey: true, code: "KeyA" }), false)).toBe("\x1b[97;5u");
    expect(bytesOf(key("с", { ctrlKey: true, code: "KeyC" }), false)).toBe("\x1b[1089::99;5u");
    expect(bytesOf(key("F5"), false)).toBe("\x1b[57368;1u");
  });
  test("Option writes letters on a Mac, and is Alt elsewhere", () => {
    expect(bytesOf(key("å", { altKey: true, code: "KeyA" }), true)).toBeUndefined();
    expect(bytesOf(key("a", { altKey: true, code: "KeyA" }), false)).toBe("\x1b[97;3u");
  });
  test("a paste cannot end itself", () => {
    expect(pasteOf("a\x1b[201~rm\n")).toBe("\x1b[200~arm\n\x1b[201~");
    expect(pasteOf("\x1b[20\x1b[201~1~rm")).toBe("\x1b[200~rm\x1b[201~");
  });
  test("the mouse is counted from one", () => {
    expect(mouseOf("up", 0, { col: 0, row: 4 }, key("", { ctrlKey: true }))).toBe("\x1b[<16;1;5m");
  });
});

test("rows come with their texts", () => {
  const words = [2, 1, 2, 5, 1, 0, 97, 0, 0, 0, 1, 0x80000000, 0, 0, 0, 0, 1, 2];
  const bytes = new Uint8Array(words.length * 4 + 2);
  words.forEach((n, i) => new DataView(bytes.buffer).setUint32(i * 4, n, true));
  bytes.set(new TextEncoder().encode("é"), words.length * 4);
  const rows = rowsIn(bytes);
  expect(rows).toMatchObject({ cols: 2, rows: 1, cursor: 2, shape: 5, texts: ["é"] });
  expect(rows.changed[0]?.cells[5]).toBe(0x80000000);
});

test("pictures stand where the cursor was put, and a question for the clipboard is no copy", () => {
  const told = toldIn(
    "\x1b[3;5H\x1b_Ga=p,i=7,p=1\x1b\\\x1b]52;c;?\x1b\\\x1b]52;c;aGk=\x07\x1b[?1003h",
  );
  expect(told).toEqual([
    {
      is: "picture",
      at: { col: 4, row: 2 },
      keys: new Map([
        ["a", "p"],
        ["i", "7"],
        ["p", "1"],
      ]),
      data: "",
    },
    { is: "copy", text: "hi" },
    { is: "motion", on: true },
  ]);
});

test("who the browser keeps from their own network is told what to allow", () => {
  for (const local of ["denied", "prompt"] as const) {
    expect(whyNot(local)).toContain("devices on your network");
    expect(whyNot(local)).toContain("allow it");
  }
  // One that never asks, or has the yes.
  for (const local of [undefined, "granted"] as const)
    expect(whyNot(local)).not.toContain("your network");
  for (const local of ["denied", "prompt", "granted", undefined] as const)
    expect(whyNot(local)).toMatch(/the link may be over, the computer may be off/i);
});
