import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { engineName, newestGreen, parseBloodPin, readBloodPin } from "./blood.ts";

const COMMIT = "a".repeat(40);
const pin = (over: object = {}): string =>
  JSON.stringify({
    commit: COMMIT,
    bootstrap: { version: "0.0.19", archives: { "linux-x86_64": "b".repeat(64) } },
    ...over,
  });

test("the checked-in pin is valid and covers every CI host", () => {
  expect(Object.keys(readBloodPin().bootstrap.archives).toSorted()).toEqual([
    "linux-arm64",
    "linux-x86_64",
    "macos-arm64",
  ]);
});

test("a pin needs a full commit and full digests", () => {
  expect(parseBloodPin(pin()).commit).toBe(COMMIT);
  expect(() => parseBloodPin(pin({ commit: "dev" }))).toThrow("full commit id");
  expect(() =>
    parseBloodPin(pin({ bootstrap: { version: "0.0.19", archives: { x: "short" } } })),
  ).toThrow("bad digest");
});

test("the newest passing run names the commit", () => {
  expect(newestGreen([{ headSha: COMMIT }, { headSha: "c".repeat(40) }])).toBe(COMMIT);
  expect(() => newestGreen([])).toThrow("no passing");
});

test("the engine and its lock come from the compiler's commit", () => {
  const { commit } = readBloodPin();
  for (const file of ["package.blood", "package.lock"]) {
    const text = readFileSync(join(ROOT, "blood/ghostty", file), "utf8");
    expect(new Set(text.match(/\b[0-9a-f]{40}\b/g))).toEqual(new Set([commit]));
  }
});

test("an engine's name changes with its target and nothing else in the same tree", () => {
  const host = engineName(ROOT, undefined);
  expect(host).toMatch(/^engine-host-[0-9a-f]{16}$/);
  expect(engineName(ROOT, undefined)).toBe(host);
  expect(engineName(ROOT, "ios-arm64")).toMatch(/^engine-ios-arm64-[0-9a-f]{16}$/);
});
