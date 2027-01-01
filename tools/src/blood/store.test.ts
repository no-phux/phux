import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { parseSqlitePin } from "./store.ts";

const URL = "https://sqlite.org/2026/sqlite-amalgamation-3540100.zip";
const SUM = "0".repeat(64);

test("the pin of SQLite names a release of its makers and a whole checksum", () => {
  expect(parseSqlitePin(JSON.stringify({ url: URL, sha256: SUM }))).toEqual({
    url: URL,
    sha256: SUM,
  });
  const other = JSON.stringify({ url: "https://example.com/x.zip", sha256: SUM });
  expect(() => parseSqlitePin(other)).toThrow("sqlite.org");
  const short = JSON.stringify({ url: URL, sha256: "0a9c" });
  expect(() => parseSqlitePin(short)).toThrow("whole checksum");
});

test("it is the SQLite that the Rust server is built with", () => {
  const { url } = parseSqlitePin(readFileSync(join(ROOT, ".config/sqlite.json"), "utf8"));
  const lock = readFileSync(join(ROOT, "Cargo.lock"), "utf8");
  // libsqlite3-sys 0.39.1 bundles 3.54.1. A newer one needs a look at what it bundles, and then a new pin.
  expect(lock).toContain('name = "libsqlite3-sys"\nversion = "0.39.1"');
  expect(url).toContain("-3540100.zip");
});
