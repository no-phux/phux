import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "../../..");
const OWN = [
  "agent-stats",
  "agent-tools",
  "browser",
  "continuum",
  "host-stats",
  "mission",
  "omarchy",
  "opencode-talk",
  "teleport",
  "usage",
];

/** Files that start with a dot, tests and what Python leaves behind stay out of the program. */
const isCarried = (file: string) =>
  !file
    .split("/")
    .some((part) => part.startsWith(".") || part.startsWith("test_") || part === "__pycache__");

/** The packages in blood/ that this one is built with. */
function builtWith(name: string): string[] {
  const text = readFileSync(join(ROOT, `blood/${name}/package.blood`), "utf8");
  return [...text.matchAll(/Dep \{\s*name: "([^"]+)"/g)].map(([, dep]) => dep ?? "");
}

// The compiler refuses what a package doesn't name here.
test("missions are built on what any plugin has, and no part of phux on missions", () => {
  // `store` is how it reads SQLite, and `tile` and `wire` are what docs/creators.md says to every creator.
  expect(builtWith("mission").sort()).toEqual(["store", "tile", "wire"]);
  const packages = [...new Bun.Glob("*/package.blood").scanSync(join(ROOT, "blood"))];
  const users = packages.map((file) => file.split("/")[0] ?? "");
  // The program that people get is one file, and is also the program of the plugin.
  expect(users.filter((name) => builtWith(name).includes("mission"))).toEqual(["cli"]);
});

test("the talk with OpenCode is built on what any plugin has, and no part of phux on it", () => {
  // `agents` is how the lines of docs/plugin-talks.md are written, and `http` is Blood's own.
  expect(builtWith("opencode").sort()).toEqual(["agents", "http", "wire"]);
  const packages = [...new Bun.Glob("*/package.blood").scanSync(join(ROOT, "blood"))];
  const users = packages.map((file) => file.split("/")[0] ?? "");
  expect(users.filter((name) => builtWith(name).includes("opencode"))).toEqual(["cli"]);
});

test("the program carries every file of phux's own plugins, each with its own name", () => {
  const listed = Bun.spawnSync(
    ["git", "ls-files", "distros/starter", ...OWN.map((name) => `plugins/${name}`)],
    { cwd: ROOT },
  );
  const want = listed.stdout.toString().trim().split("\n").filter(isCarried).sort();
  const source = readFileSync(join(ROOT, "blood/plugin/carried.c"), "utf8");
  const embedded = [...source.matchAll(/f(\d+)\[\] = \{\n#embed "\.\.\/\.\.\/([^"]+)"/g)].map(
    ([, n, file]) => `${n} ${file}`,
  );
  const named = [...source.matchAll(/\{"([^"]+)", f(\d+), sizeof f(\d+) - 1\}/g)].map(
    ([, file, n, size]) => {
      expect(size).toBe(n);
      return `${n} ${file}`;
    },
  );
  expect(named).toEqual(embedded);
  expect(named.map((line) => line.slice(line.indexOf(" ") + 1)).sort()).toEqual(want);
});

test("every built-in plugin has a toggle in desktop Settings", () => {
  const sheet = readFileSync(join(ROOT, "blood/desktop/settings/sheet.blood"), "utf8");
  for (const name of OWN) {
    expect(sheet).toContain(`"plugin-${name}"`);
  }
});
