import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { E2E_BINARIES } from "../dev/e2e.ts";
import { capture } from "../lib/process.ts";
import { check, missing } from "./test-archive.ts";

test("a chosen program that the archive lacks is named", () => {
  const all = ["phux", "phux-server::attach", ...E2E_BINARIES];
  expect(missing(all, "", true)).toEqual([]);
  expect(missing(all, "phux-server:attach:,phux:terminal_e2e:", true)).toEqual([]);
  // The whole archive is without what needs a feature of its own.
  expect(missing(all, "phux-server:stress:stress", true)).toEqual(["phux-server::stress"]);
  expect(missing(["phux"], "", false)).toEqual([]);
  expect(missing(["phux"], "", true)).toEqual([...E2E_BINARIES]);
  expect(missing(["phux::terminal_e2e"], "phux:terminal_e2e:", true)).toEqual([]);
});

test("an archive without one, or that is none, is red", () => {
  const root = mkdtempSync(join(tmpdir(), "phux-archive-test."));
  try {
    const [list, file] = [join(root, "target/nextest"), join(root, "tests.tar.zst")];
    mkdirSync(list, { recursive: true });
    const programs = { "rust-binaries": { "phux::one": {} } };
    writeFileSync(join(list, "binaries-metadata.json"), JSON.stringify(programs));
    capture(["sh", "-c", 'tar -cf - -C "$1" target | zstd -q -o "$2"', "sh", root, file]);
    expect(check(file, "phux:one:", false)).toBe(0);
    expect(() => check(file, "phux:two:", false)).toThrow("lacks phux::two");
    writeFileSync(file, "no archive");
    expect(() => check(file, "", false)).toThrow();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
