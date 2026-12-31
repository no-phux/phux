// `phux config set`, `config settings` and the Settings page of the terminal client know the keys that one list
// has. The 2.0 desktop app reads `[rune]` itself, so a key that it learns works in the file and is not in the list.
import { Glob } from "bun";
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath, ROOT } from "../lib/repo.ts";

const LIST = "crates/phux-config/src/settings/catalog_rune.rs";
/** Taken over once from the older app. After that the app has its own in desktop.toml. */
const TAKEN_ONCE = ["keys", "theme"];

const read = (path: string): string => readFileSync(repoPath(path), "utf8");
const all = (text: string, pattern: RegExp): string[] =>
  [...text.matchAll(pattern)].map(([, name = ""]) => name);

function app(): string {
  const paths = [...new Glob("blood/desktop/**/*.blood").scanSync({ cwd: ROOT })];
  const code = paths.filter((path) => !path.endsWith("_tests.blood")).map(read);
  return code.join("\n").replace(/^\s*\/\/.*$/gm, "");
}

/** The keys that the code asks a table called `rune` for, or hands on with it, or writes. */
function keysOf(code: string): string[] {
  const keys = [
    ...all(code, /\brune\.get(?:_\w+)?\("([^"]+)"/g),
    ...all(code, /(?<!\bsound_at\()\brune, "([^"]+)"/g),
    ...all(code, /\bsound_at\(rune, "([^"]+)"/g).map((status) => `activity.${status}.sound`),
    ...all(code, /"rune\.([^"]+)"/g),
  ];
  return [...new Set(keys)].filter((key) => key !== "activity").sort();
}

test("config set knows every key of [rune] that the desktop app reads, and no other", () => {
  const listed = all(read(LIST), /^\s*"rune\.([^"]+)",$/gm);
  expect(listed.length).toBeGreaterThan(0);
  expect(keysOf(app())).toEqual([...listed, ...TAKEN_ONCE].sort());
});

test("the table has the name that the keys are looked for by", () => {
  const code = app();
  const taken = all(code, /(get(?:_table)?\("rune"\))/g).length;
  expect(taken).toBeGreaterThan(0);
  expect(all(code, /(\blet rune = .*get_table\("rune"\))/g).length).toBe(taken);
});

test("a key is found however the app reads it", () => {
  const code = `
    rune.get("a") rune.get_bool("b") r.number(place_of(layers, "x"), rune, "c", (0.0, 1.0), 0.0)
    rune.get_table("activity") sound_at(rune, "bell", .None) set_string("rune.d", v)`;
  expect(keysOf(code)).toEqual(["a", "activity.bell.sound", "b", "c", "d"]);
});
