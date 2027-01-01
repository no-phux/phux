// Which server `phux` reaches is decided by one name, DEFAULT_SOCKET. A place
// that spells the socket itself goes on reaching the old one after a change.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";
import { productionFiles } from "./rust-production.ts";

const NAME = /\bphux2?\.sock\b/g;
const HOME = "crates/phux-config-core/src/socket/line_two.rs";
/** The command line in Blood, which takes the place of the one in Rust. */
const COMMANDS = "blood/cli/link/place.blood";
/** The server in Blood, which takes the place of the other. */
const SERVER = "blood/server/place.blood";
/** What a person reads: it has to name the default, and nothing else. */
const TEXT = [
  ...["commands/man.rs", "environment.rs", "refdocs/files.rs"].map(
    (path) => `crates/phux/src/${path}`,
  ),
  "blood/cli/pages.blood",
];

const TESTS = /testkit|_tests(\.rs$|\/)/;

const read = (path: string): string => readFileSync(repoPath(path), "utf8");
const under = (glob: string): string[] => [...new Glob(glob).scanSync({ cwd: ROOT })];

function named(files: Readonly<Record<string, string>>): Map<string, string[]> {
  const found = Object.entries(files).map(
    ([path, source]) => [path, [...source.matchAll(NAME)].map(([name]) => name)] as const,
  );
  return new Map(found.filter(([, names]) => names.length > 0));
}

function rust(): Map<string, string[]> {
  const sources = under("crates/*/src/**/*.rs").filter((path) => !TESTS.test(path));
  // `all(test, ..)` is a test as much as `any(test, ..)`, which is looked for.
  const text = (path: string): string => read(path).replaceAll("cfg(all(test", "cfg(any(test");
  return named(productionFiles(Object.fromEntries(sources.map((path) => [path, text(path)]))));
}

function blood(): Map<string, string[]> {
  const sources = under("blood/**/*.blood").filter((path) => !path.endsWith("_tests.blood"));
  const code = sources.map((path) => [path, read(path).replace(/^\s*\/\/.*$/gm, "")]);
  return named(Object.fromEntries(code) as Record<string, string>);
}

// All of it is read once, and no test waits for that.
const RUST = rust();
const BLOOD = blood();

test("one place names the socket", () => {
  const all = [...RUST.keys(), ...BLOOD.keys()].filter((path) => !TEXT.includes(path));
  expect(all.sort()).toEqual([COMMANDS, SERVER, HOME]);
  const [, name] = /LINE_TWO: str = "([^"]+)"/.exec(read(COMMANDS)) ?? [];
  const [, server] = /SOCKET: str = "([^"]+)"/.exec(read(SERVER)) ?? [];
  expect(server).toBe(name ?? "");
  expect(read(HOME)).toContain(`"${name}"`);
});

test("the help names the socket that is used", () => {
  const source = read(HOME);
  const [, constant] = /DEFAULT_SOCKET: &str = (\w+);/.exec(source) ?? [];
  const [, name = ""] = new RegExp(`${constant}: &str = "([^"]+)"`).exec(source) ?? [];
  for (const path of TEXT)
    expect(new Set(RUST.get(path) ?? BLOOD.get(path))).toEqual(new Set([name]));
});
