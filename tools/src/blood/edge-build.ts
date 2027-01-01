// Which phux-edge a build of phux carries. It is compiled only when something has changed of what goes into it: else
// it is the one that a green run on one of main's commits made. Any machine can tell, as the workflow that compiles it
// names its systems.
import { existsSync, readFileSync, rmSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { Failure, UsageError } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table, type Table } from "../lib/value.ts";
import { fetched, fetchMain, find, keyOf, onMain } from "./same-rust.ts";

/** The package that the program phux-edge is of. */
const EDGE = "crates/phux-pairing";
/** Where phux has the place for it. */
const PLACE = "blood/inside/inside.c";
export const WORKFLOW = ".github/workflows/build-edge.yml";

/** Besides its crates. The portable processor and the flags are in the first script. */
export const BUILDS = [
  "packaging/build-release-binaries.sh",
  "packaging/check-binary-portability.sh",
  "packaging/setup-linux-release-userspace.sh",
  WORKFLOW,
  "Cargo.toml",
  "Cargo.lock",
  "rust-toolchain.toml",
];

/** The systems that phux is released for, each with a job in the workflow. */
export const TARGETS = [
  "x86_64-unknown-linux-gnu",
  "aarch64-unknown-linux-gnu",
  "aarch64-apple-darwin",
];

function known(target: string): string {
  if (!TARGETS.includes(target)) throw new Failure(`no edge is built for ${target}`);
  return target;
}

const manifest = (folder: string, root: string): Table =>
  table(Bun.TOML.parse(readFileSync(join(root, folder, "Cargo.toml"), "utf8")));

/** What a package is compiled with. What only its tests need is not in a release. */
function dependencies(crate: Table): [string, unknown][] {
  const systems = Object.values(table(crate["target"])).map(table);
  return [crate, ...systems].flatMap((one) =>
    ["dependencies", "build-dependencies"].flatMap((kind) => Object.entries(table(one[kind]))),
  );
}

/** The folders of our own crates in the edge. */
export function crates(root = ROOT): string[] {
  const shared = table(table(manifest("", root)["workspace"])["dependencies"]);
  const seen = new Set<string>();
  const add = (folder: string): void => {
    if (seen.has(folder)) return;
    seen.add(folder);
    for (const [name, own] of dependencies(manifest(folder, root))) {
      const isShared = table(own)["workspace"] === true;
      const path = str(table(isShared ? shared[name] : own)["path"]);
      if (path !== undefined) add(isShared ? join(path) : join(folder, path));
    }
  };
  add(EDGE);
  return [...seen].toSorted();
}

/** What a crate has beside its program. `check` fails if any of it does go in. */
const BESIDE = /^crates\/[^/]+\/(?:(?:tests|benches|examples)\/|.*\.md$)/;

/** Whether FILE, as git names it, goes into the edge. */
export function counts(file: string, own: readonly string[]): boolean {
  if (BESIDE.test(file)) return false;
  return (
    BUILDS.includes(file) ||
    file.startsWith(".cargo/") ||
    own.some((folder) => file.startsWith(`${folder}/`))
  );
}

/** What a run has to call the edge that it compiled from TREE, the `git ls-tree -r` of a commit. */
export function nameOf(target: string, tree: string, own: readonly string[]): string {
  const lines = tree.split("\n").filter((line) => counts(line.split("\t")[1] ?? "", own));
  return `phux-edge-${target}-${keyOf(lines.join("\n"), [target], /^$/)}`;
}

const name = (target: string): string =>
  nameOf(known(target), git(["ls-tree", "-r", "HEAD"]), crates());

/**
 * This run's own edge counts as well: what comes of it is published only when all of the run is green. A numbered
 * release, for CHANNEL stable, takes no other: it compiles everything.
 */
export function look(
  target: string,
  channel: string,
  github: Api,
  onto = onMain,
): ReturnType<typeof find> {
  const own = process.env["GITHUB_RUN_ID"] ?? "";
  const landed = channel === "stable" ? () => undefined : onto;
  return find(name(target), github, landed, (run) => own !== "" && String(run["id"]) === own);
}

/** HOSTS as build-cli.yml says them. */
export function targetsOf(hosts: string): string[] {
  const isMac = (target: string): boolean => target.endsWith("-apple-darwin");
  if (hosts === "all") return TARGETS;
  if (hosts === "macos") return TARGETS.filter(isMac);
  if (hosts === "linux") return TARGETS.filter((target) => !isMac(target));
  throw new UsageError("all, linux or macos");
}

/** Says in output `missing` which systems' edges are to be compiled, and what to call each. */
export function plan(hosts: string, channel: string, github: Api = api): number {
  const targets = targetsOf(hosts);
  fetchMain();
  const missing = targets.filter((target) => {
    const found = look(target, channel, github);
    console.error(`${target}: ${found === undefined ? "to compile" : `of run ${found.run}`}`);
    return found === undefined;
  });
  const names = Object.fromEntries(missing.map((target) => [target, name(target)]));
  writeOutputs({ missing: JSON.stringify(names) });
  return 0;
}

/** Takes the edge for TARGET to FILE. By now there has to be one. */
export function take(target: string, file: string, channel: string): number {
  rmSync(file, { force: true });
  fetchMain();
  const found = look(target, channel, api);
  if (found === undefined) throw new Failure(`no run has left ${name(target)}`);
  fetched(found.zip, found.digest, "phux-edge", file);
  console.error(`the edge is of run ${found.run}`);
  return 0;
}

/** The files of ROOT that LIST, which cargo wrote beside the program, names and that do not count. */
export function forgotten(list: string, own: readonly string[], root = ROOT): string[] {
  const files = list
    .slice(list.indexOf(":") + 1)
    .split(/(?<!\\)\s+/)
    .filter(Boolean)
    .map((file) => relative(root, file.replaceAll("\\ ", " ")));
  // What is made in the build comes of what counts.
  return files.filter((file) => !/^(?:\.\.\/|target\/)/.test(file) && !counts(file, own));
}

/** What TREE, of `cargo tree --prefix none`, has of SQLite. The edge asks the keeper of a store and opens none. */
export function databases(tree: string): string[] {
  const names = tree.split("\n").map((line) => line.split(" ")[0] ?? "");
  return [...new Set(names.filter((name) => name.includes("sqlite")))];
}

/** All that is compiled for the edge, its tests' own needs left out. */
function compiled(): string {
  const words = ["tree", "--locked", "--manifest-path", join(ROOT, EDGE, "Cargo.toml")];
  const ran = Bun.spawnSync(["cargo", ...words, "-e", "normal,build", "--prefix", "none"], {
    stderr: "inherit",
  });
  if (ran.exitCode !== 0) throw new Failure("cargo does not say what the edge is compiled with");
  return ran.stdout.toString();
}

/** How many bytes phux has for its edge, as SOURCE, which makes the place, says. */
export function roomIn(source: string): number {
  const said = /^#define EDGE_ROOM \((\d+)u << 20\)$/m.exec(source)?.[1];
  if (said === undefined) throw new Failure(`${PLACE} does not say how much room the edge has`);
  return Number(said) * 2 ** 20;
}

/** What to say of an edge with SIZE bytes: that it is nearly too large. It fails when it is. */
export function nearly(size: number, room: number): string | undefined {
  const both = `phux-edge has ${size} bytes, and phux has room for ${room} (${PLACE})`;
  if (size > room) throw new Failure(both);
  return size >= room * 0.9 ? both : undefined;
}

/** Fails if PROGRAM, as it goes into phux, has no room there. So this is known before phux is built. */
export function fits(program: string): number {
  const room = roomIn(readFileSync(join(ROOT, PLACE), "utf8"));
  const near = nearly(statSync(program).size, room);
  if (near !== undefined) console.log(`::warning title=The edge nearly fills its place::${near}`);
  return 0;
}

/** Fails if PROGRAM, just compiled, was made of a file that does not count, or has a database in it. */
export function check(program: string): number {
  const list = `${program}.d`;
  if (!existsSync(list)) throw new Failure(`cargo has not said what ${program} is made of`);
  const text = readFileSync(list, "utf8");
  if (!text.includes(join(ROOT, EDGE, "src/main.rs"))) throw new Failure(`${list} is of no edge`);
  const not = forgotten(text, crates());
  if (not.length > 0)
    throw new Failure(
      `${not.join(", ")} goes into the edge and does not count: tools/src/blood/edge-build.ts`,
    );
  const has = databases(compiled());
  if (has.length > 0)
    throw new Failure(`${has.join(", ")} is in the edge: phux-work has its store for others`);
  return fits(program);
}
