// Only one file may say that a caller speaks 1.x.
//
// `Given::line1` lets a request do what 2.0 does not allow: replace a whole
// session's layout, use reserved names, lock a tab whose last block is
// stopping. It is for the adapter that repeats what 1.x already accepted
// (crates/phux-server/src/legacy1). Anywhere else it would open those doors to
// a 2.0 client. When the adapter goes, so does this file.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";

const ADAPTER = "crates/phux-server/src/legacy1/given.rs";

const SETS = /\bline1\s*(?::(?!:)|=(?!=))/;
const HARMLESS = /\bline1\s*(?::\s*(?:false|bool)\b|=\s*false\b)/;
/** `Given { line1, .. }`: a field named by a variable of the same name. */
const SHORT = /(?:[{,]\s*|^\s*)line1\s*(?:,|\}|$)/;

/** Lines of `source` that set `line1` to anything but a plain `false`. */
function settings(source: string): string[] {
  if (!source.includes("line1")) return [];
  const code = source.split("\n").map((line) => line.replace(/\/\/.*$/, ""));
  return code.filter((line) => (SETS.test(line) && !HARMLESS.test(line)) || SHORT.test(line));
}

test("only the 1.x adapter says a caller speaks 1.x", () => {
  const paths = [...new Glob("crates/*/src/**/*.rs").scanSync(ROOT)];
  const found = paths.filter((path) => settings(readFileSync(repoPath(path), "utf8")).length > 0);
  expect(found, "`line1` may be set only in the adapter").toEqual([ADAPTER]);
}, 60_000);

test("the 2.0 edge says in one place that nobody there speaks 1.x", () => {
  const paths = [...new Glob("crates/phux-server/src/edge2/**/*.rs").scanSync(ROOT)];
  const code = paths.flatMap((path) => readFileSync(repoPath(path), "utf8").split("\n"));
  const said = code.filter((line) => /\bline1\b/.test(line.replace(/\/\/.*$/, "")));
  expect(said.map((line) => line.trim())).toEqual(["line1: false,"]);
});

test("the scan reads every way to set it", () => {
  expect(settings("line1: true,")).toHaveLength(1);
  expect(settings("given.line1 = old;")).toHaveLength(1);
  expect(settings("    line1: self.old,")).toHaveLength(1);
  expect(settings("Given { line1, ..given }")).toHaveLength(1);
  expect(settings("Given { server, line1 }")).toHaveLength(1);
  expect(settings("        line1,")).toHaveLength(1);
  expect(settings("ends && !self.given.line1")).toEqual([]);
  expect(
    settings("pub line1: bool,\nline1: false,\n// line1: true\nif given.line1 == true {}"),
  ).toEqual([]);
});
