// A download that is cut midway is tried again. curl's `--retry` alone gives up then (curl 18 and 56), and a
// release whose commit has one red job never goes out (docs/ci.md). What is tried again goes to a file.
import { expect, test } from "bun:test";
import { capture } from "../lib/process.ts";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const PLACES = [".github", "packaging", "tools/src", "clients", "integrations", "plugins"];

/** The lines that are code: comments do not count. */
const lines = (text: string) => text.split("\n").filter((line) => !/^\s*(#|\/\/|\*)/.test(line));

/** The lines on which curl tries again, but not after every failure. */
function halfTries(text: string): string[] {
  const code = lines(text).join("\n");
  // A list of arguments may have one on each line.
  return [...code.matchAll(/--retry(?![-\w])(?:["'=,\s]|\d)*(?<next>\S*)/g)]
    .filter((found) => !/^-?-?retry-all-errors\b/.test(found.groups?.["next"] ?? ""))
    .map((found) => found[0]);
}

/**
 * The lines on which curl tries again after a cut transfer, but writes to no file of its own. Only such a
 * file does it empty before the next try: in its stdout the half stays in front of the whole answer, and
 * curl ends with 0. The `-o` is looked for on the line and the eight after it, for a list of arguments.
 */
function keptHalves(text: string): string[] {
  const code = lines(text);
  const toFile = /(^|[\s"'])(-o|--output)(?=$|[\s"',=])/;
  return code.filter(
    (line, at) =>
      line.includes("--retry-all-errors") && !toFile.test(code.slice(at, at + 9).join("\n")),
  );
}

test("a retry of curl that stops at a cut transfer is found", () => {
  expect(halfTries("curl -fsSL --retry 3 -o a b")).toHaveLength(1);
  expect(halfTries('["curl", "--retry", "3", "--max-time", "600"]')).toHaveLength(1);
  expect(halfTries("curl --retry 3 --retry-all-errors -o a b")).toEqual([]);
  expect(halfTries('"--retry",\n      "3",\n      "--retry-all-errors",')).toEqual([]);
  expect(halfTries("# `--retry` starts over")).toEqual([]);
});

test("a retry of curl that keeps the half of a cut transfer is found", () => {
  expect(keptHalves("curl -fsSL --retry 3 --retry-all-errors url | tar -xz")).toHaveLength(1);
  expect(keptHalves('"curl --retry 3 --retry-all-errors --max-filesize {} {}"')).toHaveLength(1);
  expect(keptHalves("curl --retry 3 --retry-all-errors url\nset -euo pipefail")).toHaveLength(1);
  expect(keptHalves("curl --retry 3 --retry-all-errors -o a b")).toEqual([]);
  expect(keptHalves('"--retry-all-errors",\n  "20",\n  url,\n  "-o",\n  archive,')).toEqual([]);
  expect(keptHalves("# --retry-all-errors also after a cut")).toEqual([]);
});

// Not the installer: it may meet a curl older than 7.71, and asks the API for a file that failed.
test("curl tries again after every failure, into a file, wherever CI and packaging use --retry", () => {
  const files = capture(["git", "grep", "-lI", "-e", "--retry", "--", ...PLACES], {
    cwd: repoPath("."),
  });
  const found = files
    .split("\n")
    .filter((path) => path !== "" && !path.endsWith("downloads.test.ts"))
    .flatMap((path) => {
      const text = readFileSync(repoPath(path), "utf8");
      return [...halfTries(text), ...keptHalves(text)].map((line) => `${path}: ${line}`);
    });
  expect(files).toContain(".github/actions/setup-jdix/action.yml");
  expect(found).toEqual([]);
});
