import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { LUA, parsePin, pinOf, SQLITE } from "./sources.ts";

const URL = "https://sqlite.org/2026/sqlite-amalgamation-3540100.zip";
const SUM = "0".repeat(64);
const lock = () => readFileSync(join(ROOT, "Cargo.lock"), "utf8");

test("a pin names a release of its makers and a whole checksum", () => {
  const pin = { url: URL, sha256: SUM };
  expect(parsePin(SQLITE, JSON.stringify(pin))).toEqual(pin);
  expect(() => parsePin(LUA, JSON.stringify(pin))).toThrow("release of its makers");
  const other = JSON.stringify({ url: "https://example.com/x.zip", sha256: SUM });
  expect(() => parsePin(SQLITE, other)).toThrow("release of its makers");
  const short = JSON.stringify({ url: URL, sha256: "0a9c" });
  expect(() => parsePin(SQLITE, short)).toThrow("whole checksum");
});

test("it is the SQLite that the Rust server is built with", () => {
  // libsqlite3-sys 0.39.1 bundles 3.54.1. A newer one needs a look at what it bundles, and then a new pin.
  expect(lock()).toContain('name = "libsqlite3-sys"\nversion = "0.39.1"');
  expect(pinOf(SQLITE).url).toContain("-3540100.zip");
});

test("it is the Lua that the Rust command line is built with", () => {
  const { url, sha256 } = pinOf(LUA);
  const version = /lua-src-([\d.]+)\.crate$/.exec(url)?.[1] ?? "";
  const [, entry = ""] = lock().split(`name = "lua-src"\nversion = "${version}"\n`);
  expect(entry.slice(0, 200)).toContain(`checksum = "${sha256}"`);
});
