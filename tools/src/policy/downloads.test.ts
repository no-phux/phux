// A download that is cut midway is tried again. curl's `--retry` alone gives up then (curl 18 and 56), and a
// release whose commit has one red job never goes out (docs/ci.md).
import { expect, test } from "bun:test";
import { capture } from "../lib/process.ts";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { job, run, steps, workflow } from "./workflows.ts";

const PLACES = [".github", "packaging", "tools/src", "clients", "integrations", "plugins"];

/** The lines on which curl tries again, but not after every failure. Comments do not count. */
function halfTries(text: string): string[] {
  const code = text
    .split("\n")
    .filter((line) => !/^\s*(#|\/\/|\*)/.test(line))
    .join("\n");
  // A list of arguments may have one on each line.
  return [...code.matchAll(/--retry(?![-\w])(?:["'=,\s]|\d)*(?<next>\S*)/g)]
    .filter((found) => !/^-?-?retry-all-errors\b/.test(found.groups?.["next"] ?? ""))
    .map((found) => found[0]);
}

test("a retry of curl that stops at a cut transfer is found", () => {
  expect(halfTries("curl -fsSL --retry 3 -o a b")).toHaveLength(1);
  expect(halfTries('["curl", "--retry", "3", "--max-time", "600"]')).toHaveLength(1);
  expect(halfTries("curl --retry 3 --retry-all-errors -o a b")).toEqual([]);
  expect(halfTries('"--retry",\n      "3",\n      "--retry-all-errors",')).toEqual([]);
  expect(halfTries("# `--retry` starts over")).toEqual([]);
});

// Not the installer: it may meet a curl older than 7.71, and asks the API for a file that failed.
test("curl tries again after every failure wherever CI and packaging use --retry", () => {
  const files = capture(["git", "grep", "-lI", "-e", "--retry", "--", ...PLACES], {
    cwd: repoPath("."),
  });
  const found = files
    .split("\n")
    .filter((path) => path !== "" && !path.endsWith("downloads.test.ts"))
    .flatMap((path) =>
      halfTries(readFileSync(repoPath(path), "utf8")).map((line) => `${path}: ${line}`),
    );
  expect(files).toContain(".github/actions/setup-jdix/action.yml");
  expect(found).toEqual([]);
});

test("the guards get their tools in tries of their own, and main runs them in ci.yml alone", () => {
  for (const [file, id] of [
    ["ci.yml", "guards"],
    ["blood-guards.yml", "guards"],
  ] as const) {
    const script = steps(job(workflow(file), id))
      .map(run)
      .find((each) => each.includes("just guards"));
    expect(script).toContain('.github/again.sh jdix x --no-build "${tools[@]}" -- true\n');
  }
  expect(job(workflow("blood.yml"), "guards")["if"]).toContain("github.ref != 'refs/heads/main'");
});
