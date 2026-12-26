import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { applyPatches, patchFiles, sparePatches } from "./desk-patches.ts";

let base = "";

// Inside phux's repository, as the workspace of the desktop app is.
beforeEach(() => {
  mkdirSync(join(ROOT, "blood/.work"), { recursive: true });
  base = mkdtempSync(join(ROOT, "blood/.work/patches-test-"));
});
afterEach(() => {
  rmSync(base, { recursive: true, force: true });
});

function write(path: string, text: string): string {
  const file = join(base, path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, text);
  return file;
}

function patch(name: string, from: string, to: string, file = "a"): string {
  const path = `pkg/ui/${file}.blood`;
  const lines = [`--- a/${path}`, `+++ b/${path}`, "@@ -1 +1 @@", `-${from}`, `+${to}`];
  return write(`patches/${name}`, `${lines.join("\n")}\n`);
}

test("patches are applied one after the other, and the README is none", () => {
  const file = write("source/pkg/ui/a.blood", "one\n");
  const patches = [patch("0002-b.patch", "two", "three"), patch("0001-a.patch", "one", "two")];
  write("patches/README.md", "");
  expect(patchFiles(join(base, "patches"))).toEqual(patches.toReversed());
  applyPatches(join(base, "source"), patches.toReversed());
  expect(readFileSync(file, "utf8")).toBe("three\n");
});

test("every patch that does not apply is named", () => {
  write("source/pkg/ui/a.blood", "changed\n");
  const patches = [
    patch("0007-right-button.patch", "one", "two"),
    patch("0008-left.patch", "x", "y"),
  ];
  expect(() => {
    applyPatches(join(base, "source"), patches);
  }).toThrow(
    /0007-right-button.patch does not apply to Blood's commit:\nerror: patch failed[^]*0008-left.patch does not/,
  );
});

test("a change to a file that was left out is left out too, and only that", () => {
  mkdirSync(join(base, "source"));
  const patches = [patch("0001-a.patch", "one", "two", "a_tests")];
  applyPatches(join(base, "source"), patches, ["*_tests.blood"]);
  expect(() => {
    applyPatches(join(base, "source"), patches);
  }).toThrow("0001-a.patch");
});

test("a patch has a number of its own", () => {
  patch("0001-a.patch", "one", "two");
  const second = patch("0001-b.patch", "two", "three");
  const directory = join(base, "patches");
  expect(() => patchFiles(directory)).toThrow("same number");
  rmSync(second);
  patch("right.patch", "two", "three");
  expect(() => patchFiles(directory)).toThrow("right.patch: name it NNNN-name.patch");
});

test("a patch can go when Blood has closed its issue", () => {
  const readme =
    "| Patch | Gives | Issue |\n| 0001 | keys, see #9 | #159, #4339 |\n| 0002 | more | #7 |\n| 0003 | tests | ours |\n";
  expect(sparePatches(readme, (issue) => ["9", "4339"].includes(issue))).toBe("0001 (4339)");
});
