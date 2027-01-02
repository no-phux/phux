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
  "teleport",
  "usage",
];

/** Files that start with a dot, tests and what Python leaves behind stay out of the program. */
const isCarried = (file: string) =>
  !file
    .split("/")
    .some((part) => part.startsWith(".") || part.startsWith("test_") || part === "__pycache__");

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
