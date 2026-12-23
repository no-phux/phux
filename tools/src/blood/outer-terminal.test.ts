import { expect, test } from "bun:test";
import { ALT, CTRL, encode, SHIFT, type Key } from "./outer-terminal.ts";

test("a key is sent as xterm sends it, and as kitty does with its flags", () => {
  const cases: [Key, string, string][] = [
    [{ key: "a" }, "a", "a"],
    [{ key: "a", mods: SHIFT }, "A", "A"],
    [{ key: "x", mods: ALT }, "\x1bx", "\x1b[120;3u"],
    [{ key: "c", mods: CTRL }, "\x03", "\x1b[99;5u"],
    [{ key: "p", mods: CTRL | SHIFT }, "\x10", "\x1b[112:80;6u"],
    [{ key: "с", base: "c", mods: CTRL }, "\x03", "\x1b[1089::99;5u"],
    [{ key: "Up", mods: CTRL }, "\x1b[1;5A", "\x1b[1;5A"],
    [{ key: "F1" }, "\x1bOP", "\x1b[P"],
    [{ key: "F3", mods: SHIFT }, "\x1b[1;2R", "\x1b[13;2~"],
    [{ key: "F5", mods: CTRL }, "\x1b[15;5~", "\x1b[15;5~"],
    [{ key: "Escape" }, "\x1b", "\x1b[27u"],
    [{ key: "Enter", mods: ALT }, "\x1b\r", "\x1b[13;3u"],
    [{ key: "Tab", mods: SHIFT }, "\x1b[Z", "\x1b[9;2u"],
  ];
  for (const [key, old, kitty] of cases) {
    expect([encode(key, 0, false), encode(key, 5, false)]).toEqual([old, kitty]);
  }
});
