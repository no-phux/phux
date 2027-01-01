import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath } from "../lib/repo.ts";
import { filterset, outcomes, readSuites } from "./suites.ts";

const TESTS = "crates/phux/tests";
const ATTACHES = /PtyAttach::start|pty_transcript\(|PtyClient::naked/;

/** `a/b.rs` as the module path nextest prints. */
const modulePath = (path: string): string =>
  path
    .replace(/\.rs$/, "")
    .replace(/\/main$/, "")
    .replaceAll("/", "::");

test("every file that attaches a client is accounted for", () => {
  const { judges, notApplicable } = readSuites();
  const known = [...judges, ...notApplicable.keys()];
  const files = [...new Glob("**/*.rs").scanSync({ cwd: repoPath(TESTS) })];
  const attaching = files.filter(
    (file) =>
      !file.startsWith("common/") &&
      ATTACHES.test(readFileSync(repoPath(`${TESTS}/${file}`), "utf8")),
  );
  expect(attaching.length).toBeGreaterThan(10);
  const covers = (path: string): boolean =>
    known.some((name) => name.startsWith(path) || path === name || path.startsWith(`${name}::`));
  expect(attaching.map(modulePath).filter((path) => !covers(path))).toEqual([]);
});

test("every judging test exists", () => {
  for (const name of readSuites().judges) {
    const parts = name.split("::");
    const file = readFileSync(repoPath(`${TESTS}/${parts.slice(0, -1).join("/")}.rs`), "utf8");
    expect(file).toContain(`fn ${parts.at(-1) ?? ""}(`);
  }
});

test("nextest's lines become outcomes", () => {
  const text = [
    "        PASS [   0.512s] (1/2) phux::terminal_e2e ask_e2e::one",
    "        FAIL [  20.1s] (2/2) phux::lifecycle_e2e failure_ux_e2e::two",
  ].join("\n");
  expect([...outcomes(text)]).toEqual([
    ["terminal_e2e::ask_e2e::one", true],
    ["lifecycle_e2e::failure_ux_e2e::two", false],
  ]);
  const leaks =
    " LEAK [ 1.0s] (1/3) phux::server a::x\n FAIL + LEAK [ 1.0s] (2/3) phux::server a::y\n SIGABRT [ 1.0s] (3/3) phux::server a::z\n";
  expect([...outcomes(leaks).values()]).toEqual([true, false, false]);
  expect(filterset(["a::b::c"])).toBe("(binary(=a) & test(=b::c))");
});
