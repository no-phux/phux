import { afterEach, beforeEach, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import {
  applyPatches,
  copyPackages,
  neededDirectories,
  packagesName,
  patchFiles,
} from "./blood-packages.ts";

const COMMIT = "a".repeat(40);
let base = "";

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "blood-packages-"));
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

function patch(name: string, from: string, to: string): string {
  const lines = [
    "--- a/pkg/ui/a.blood",
    "+++ b/pkg/ui/a.blood",
    "@@ -1 +1 @@",
    `-${from}`,
    `+${to}`,
  ];
  return write(`blood/ui-patches/${name}`, `${lines.join("\n")}\n`);
}

test("patches are applied one after the other", () => {
  const file = write("source/pkg/ui/a.blood", "one\n");
  const patches = [patch("0002-b.patch", "two", "three"), patch("0001-a.patch", "one", "two")];
  expect(patchFiles(base)).toEqual(patches.toReversed());
  applyPatches(join(base, "source"), patchFiles(base), COMMIT);
  expect(readFileSync(file, "utf8")).toBe("three\n");
});

test("a patch that does not apply is named", () => {
  write("source/pkg/ui/a.blood", "changed\n");
  const patches = [patch("0007-right-button.patch", "one", "two")];
  expect(() => {
    applyPatches(join(base, "source"), patches, COMMIT);
  }).toThrow("blood/ui-patches/0007-right-button.patch does not apply to Blood aaaaaaaaaa");
});

test("a patch has a number of its own", () => {
  patch("0001-a.patch", "one", "two");
  const second = patch("0001-b.patch", "two", "three");
  expect(() => patchFiles(base)).toThrow("same number");
  rmSync(second);
  patch("right.patch", "two", "three");
  expect(() => patchFiles(base)).toThrow("right.patch: name it NNNN-name.patch");
});

/** A package whose manifest also names batches, like Blood's. */
function pkg(directory: string, name: string, deps: readonly string[]): void {
  const list = deps.map((dep) => `Dep { name: "${dep}", allow_ffi: true }`).join(", ");
  const batch = `Batch { name: "tests", include: ["${directory}/*_tests.blood"] }`;
  const manifest = `/// The package \`${name}\`.\nPackage {\n    name: "${name}"\n    // Dep { name: "gone" }\n    deps: [${list}]\n    batches: [${batch}]\n}\n`;
  write(`source/${directory}/package.blood`, manifest);
  write(`source/${directory}/${name}.blood`, "");
  write(`source/${directory}/${name}_tests.blood`, "");
}

test("the packages come with all they need, and without what lies inside them unused", () => {
  pkg("pkg/ui", "ui", ["abi"]);
  pkg("pkg/ui/app", "ui.app", ["ui"]);
  pkg("pkg/ui/desktop", "ui.desktop", []);
  pkg("pkg/ui/terminal", "ui.terminal", ["ui", "vt"]);
  pkg("pkg/ui/web", "ui.web", ["http"]);
  for (const name of ["abi", "vt", "toml", "http"]) pkg(`pkg/${name}`, name, []);
  const source = join(base, "source");
  const names = ["abi", "toml", "ui", "ui/app", "ui/desktop", "ui/terminal", "vt"];
  expect(neededDirectories(source)).toEqual(names.map((name) => `pkg/${name}`));
  copyPackages(source, join(base, "dest"));
  const copied = (path: string): boolean => existsSync(join(base, "dest/pkg", path));
  expect(["ui/ui.blood", "ui/app/ui.app.blood", "vt/vt.blood"].every(copied)).toBe(true);
  expect(["ui/web", "http", "ui/ui_tests.blood", "vt/vt_tests.blood"].some(copied)).toBe(false);
});

test("a package that Blood does not have is an error", () => {
  pkg("pkg/ui", "ui", ["abi"]);
  expect(() => neededDirectories(join(base, "source"), ["ui"])).toThrow("no package abi");
});

test("the name of the packages changes with a patch", () => {
  expect(packagesName(ROOT)).toMatch(/^packages-[0-9a-f]{10}-[0-9a-f]{16}$/);
  write(
    ".config/blood-toolchain.json",
    readFileSync(join(ROOT, ".config/blood-toolchain.json"), "utf8"),
  );
  patch("0001-a.patch", "one", "two");
  const before = packagesName(base);
  expect(packagesName(base)).toBe(before);
  patch("0001-a.patch", "one", "three");
  expect(packagesName(base)).not.toBe(before);
});
