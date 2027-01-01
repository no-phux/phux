// Whoever goes back to the last phux in Rust is told its version in several
// places, and all of them mean the one in .config/released-phux.json.
import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const read = (path: string): string => readFileSync(repoPath(path), "utf8");
const version = (path: string): string => (JSON.parse(read(path)) as { version: string }).version;

const LAST = version(".config/released-phux.json");

test("the hint of the command line names it", () => {
  const named = /LAST_IN_RUST: str = "v([^"]+)"/.exec(read("blood/cli/say/refusal.blood"));
  expect(named?.[1]).toBe(LAST);
});

test("the docs name no other 2.0 to go back to", () => {
  const docs = readdirSync(repoPath("docs")).filter((name) => name.endsWith(".md"));
  const named = docs.flatMap((name) =>
    [...read(`docs/${name}`).matchAll(/phux update[^`\n]* --version v(2\.[\d.]*\d)/g)].map(
      (found) => `${name}: ${found[1]}`,
    ),
  );
  expect(named.filter((one) => !one.endsWith(`: ${LAST}`))).toEqual([]);
});
