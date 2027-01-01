import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import {
  askedOfRust,
  cliVerdict,
  excused,
  hasBrowser,
  parseShard,
  readCliList,
  readJudges,
  shareOf,
  verdict,
} from "./judge.ts";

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

test("each listed test is in one shard, which answers for it when it did not run", () => {
  const listed = ["a::1", "a::2", "a::3", "b::4", "b::5"];
  const shares = ["1/3", "2/3", "3/3"].map((text) => shareOf(listed, parseShard(text)));
  expect(shares.flat().toSorted()).toEqual(listed);
  expect(shares[0]).toEqual(["a::1", "b::4"]);
  expect(shareOf(listed, undefined)).toEqual(listed);
  // A test of another shard is not missed, and one of its own is.
  const all = new Map([["a::1", true]]);
  const { lines, code } = verdict(shares[0] ?? [], all, new Set(), () => true);
  expect(code).toBe(1);
  expect(lines.slice(-2)).toEqual(["\nlisted, and did not pass:", "  b::4"]);
  for (const text of ["0/3", "4/3", "1/0", "1", "a/b", "count:1/3"])
    expect(() => parseShard(text)).toThrow("--shard is M/N");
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

/** Each is a function of the file that its name says. */
/** A file of tests, with those that it includes. */
function withIncluded(path: string): string {
  const text = readFileSync(repoPath(path), "utf8");
  const more = [...text.matchAll(/^include!\("([^"]+)"\);/gm)];
  return [text, ...more.map(([, name = ""]) => withIncluded(join(dirname(path), name)))].join("\n");
}

function exist(tests: readonly string[]): void {
  for (const name of tests) {
    const parts = name.split("::");
    const base = `crates/phux/tests/${parts.slice(0, -1).join("/")}`;
    const at = [`${base}.rs`, `${base}/main.rs`].find((path) => Bun.file(repoPath(path)).size > 0);
    expect(withIncluded(at ?? `${base}.rs`)).toContain(`fn ${parts.at(-1) ?? ""}(`);
  }
}

test("the list has tests that exist, each once and in order", () => {
  const judges = readJudges();
  expect(judges).toEqual([...new Set(judges)].toSorted());
  exist(judges);
});

test("those that need a browser are left out without one, but never in CI", () => {
  expect(hasBrowser({ CHROME: "chrome", CI: "true" })).toBe(true);
  expect(hasBrowser({})).toBe(false);
  expect(() => hasBrowser({ CI: "true" })).toThrow("CHROME");
  expect(() => hasBrowser({ CHROME: "", CI: "true" })).toThrow("CHROME");
  expect(readJudges(false).length).toBeLessThan(readJudges().length);
});

test("with another command line every test has to pass but those named", () => {
  const all = new Map([
    ["a::x", true],
    ["a::late", false],
    ["a::fixed", true],
  ]);
  const named = new Map([["a::late", "attach"]]);
  expect(cliVerdict(named, all)).toEqual({ lines: ["2 of 3 passed"], code: 0 });
  expect(cliVerdict(new Map(), all).code).toBe(1);
  const fixed = cliVerdict(new Map([...named, ["a::fixed", "x"]]), all);
  expect(fixed.code).toBe(0);
  expect(fixed.lines).toContain("  a::fixed");
  const lacks = new Map([...named.keys()].map((test) => [test, "here: needs a screen"]));
  expect(cliVerdict(lacks, all).lines[1]).toStartWith("1 that did not pass lack");
});

test("where there is a browser, what lacked only that has to pass", () => {
  const fails = new Map([
    ["a::page", "here: needs a browser that may make its sandbox"],
    ["a::window", "here: needs a screen and programs with windows"],
    ["a::film", "here: needs ffmpeg"],
    ["a::talk", "here: needs Claude Code"],
    ["a::late", "attach"],
  ]);
  expect(excused(fails, false, [])).toEqual(fails);
  expect([...excused(fails, true, []).keys()]).toEqual(["a::late"]);
  expect([...excused(fails, true, ["ffmpeg"]).keys()]).toEqual(["a::film", "a::late"]);
});

test("what the command line in Blood does not pass has a cause and exists", () => {
  const { fails } = readCliList();
  expect([...fails.keys()]).toEqual([...fails.keys()].toSorted());
  expect([...fails.values()].filter((cause) => cause === "")).toEqual([]);
  exist([...fails.keys()]);
});

test("says what the server had the Rust phux do", () => {
  expect(askedOfRust("")).toContain("no command");
  expect(askedOfRust("creator\nkeeper\ncreator\n")).toEndWith("creator (2), keeper (1)");
});
