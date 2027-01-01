import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { lacksEdge, readJudges, verdict } from "./judge.ts";

test("a listed test that fails or did not run is an error", () => {
  const all = new Map([
    ["a::x", true],
    ["a::y", false],
  ]);
  const everything = (): boolean => true;
  expect(verdict(["a::x"], all, new Set(), everything).code).toBe(0);
  expect(verdict(["a::y"], all, new Set(), everything).code).toBe(1);
  expect(verdict(["a::gone"], all, new Set(), everything).code).toBe(1);
  expect(verdict(["a::gone"], all, new Set(), (name) => all.has(name)).code).toBe(0);
});

test("what passes and is not listed is named, unless it needs no server", () => {
  const all = new Map([
    ["a::x", true],
    ["a::new", true],
    ["a::idle", true],
  ]);
  const { lines } = verdict(["a::x"], all, new Set(["a::idle"]), () => true);
  expect(lines).toContain('  "a::new",');
  expect(lines.join("\n")).not.toContain("a::idle");
  expect(lines.join("\n")).toContain("2 of 3 passed, and 1 more");
});

/** A file of tests, with those that it includes. */
function withIncluded(path: string): string {
  const text = readFileSync(repoPath(path), "utf8");
  const more = [...text.matchAll(/^include!\("([^"]+)"\);/gm)];
  return [text, ...more.map(([, name = ""]) => withIncluded(join(dirname(path), name)))].join("\n");
}

test("the list has tests that exist, each once and in order", () => {
  const judges = readJudges();
  expect(judges).toEqual([...new Set(judges)].toSorted());
  for (const name of judges) {
    const parts = name.split("::");
    const base = `crates/phux/tests/${parts.slice(0, -1).join("/")}`;
    const at = [`${base}.rs`, `${base}/main.rs`].find((path) => Bun.file(repoPath(path)).size > 0);
    expect(withIncluded(at ?? `${base}.rs`)).toContain(`fn ${parts.at(-1) ?? ""}(`);
  }
});

test("a run of everything does not begin without the edge beside the server", () => {
  const folder = mkdtempSync(join(tmpdir(), "phux-judge-"));
  const server = join(folder, "phuxd");
  try {
    expect(lacksEdge(server, "listed")).toContain(join(folder, "phux-edge"));
    expect(lacksEdge(server, "all()")).toContain("cargo build -p phux-edge");
    expect(lacksEdge(server, "test(/lease/)")).toBeUndefined();
    writeFileSync(join(folder, "phux-edge"), "");
    expect(lacksEdge(server, "listed")).toBeUndefined();
  } finally {
    rmSync(folder, { recursive: true });
  }
});
