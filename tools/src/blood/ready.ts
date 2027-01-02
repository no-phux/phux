// What phux in Blood carries and nobody who changes its Blood wants to wait for: the edge, which is Rust, and the page
// of `phux web`. Each has a name made of its sources. It is here from an earlier build, or a run of a commit
// on main or before this one left it, or it is made now. Only a developer's phux is made of these: in CI nothing here answers, and what is
// published takes its edge by edge-build.ts.
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { describe, Failure, UsageError } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { status } from "../lib/output.ts";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { compiler, step } from "../dev/blood.ts";
import { put } from "./carried.ts";
import { cacheDirectory } from "./desk.ts";
import { BUILDS, check, crates, nameOf, TARGETS } from "./edge-build.ts";
import { keep, look } from "./kept.ts";
import { APART_OF_TESTS, fetched, find, isOfHistory, keyOf } from "./same-rust.ts";
import { sources } from "./sources.ts";
import { belong, replace } from "../release/build-name.ts";
import { mainBase, workingChanges } from "../routing/detect.ts";
import { nameOfPage, webBuild, PACKED, pageSources } from "./web-app.ts";

/** Where this computer keeps KIND. */
export const shelf = (kind: string): string => join(cacheDirectory(), "..", "ready", kind);

function notInCi(): void {
  if (process.env["CI"]) throw new Failure("CI says itself which edge, page and tests it takes");
}

/** `git ls-tree -r` of PATHS as they are now, with what nobody has committed yet. */
export function treeNow(paths: readonly string[], root = ROOT): string {
  const work = mkdtempSync(join(tmpdir(), "phux-tree."));
  try {
    const index = join(work, "index");
    copyFileSync(resolve(root, git(["rev-parse", "--git-path", "index"], root).trim()), index);
    const own = { cwd: root, env: { ...process.env, GIT_INDEX_FILE: index } };
    const there = paths.filter((path) => existsSync(join(root, path)));
    capture(["git", "add", "--all", "--", ...there], own);
    return capture(["git", "ls-tree", "-r", capture(["git", "write-tree"], own).trim()], own);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** Variables that say how much is done at once, where, and what is printed. All others of Rust and C may change a build. */
const HARMLESS =
  /^(?:CARGO_(?:BUILD_JOBS|TARGET_DIR|TERM_\w+|HOME|INCREMENTAL)|RUST_(?:LOG|BACKTRACE)|RUSTUP_HOME)$/;
const OF_A_BUILD =
  /^(?:RUST|CARGO|CC|CXX|CPP|CFLAGS|LD|AR|AS|AWS_LC|CMAKE|GHOSTTY|SDKROOT|MACOSX|PKG_CONFIG)/;

/** What this computer compiles Rust with. */
export function rustHere(
  env: Readonly<Record<string, string | undefined>> = process.env,
  ask: (argv: string[]) => string = (argv) => capture(argv, { cwd: ROOT }),
): string[] {
  const says = [
    ["rustc", "-vV"],
    ["cc", "--version"],
    ["uname", "-sm"],
  ];
  if (process.platform === "darwin") says.push(["xcrun", "--show-sdk-version"]);
  else says.push(["getconf", "GNU_LIBC_VERSION"]);
  const set = Object.entries(env)
    .filter(([name]) => OF_A_BUILD.test(name) && !HARMLESS.test(name))
    .map(([name, value]) => `${name}=${value}`);
  const own = ["config.toml", "config"]
    .map((name) => join(env["CARGO_HOME"] ?? join(homedir(), ".cargo"), name))
    .filter((file) => existsSync(file))
    .map((file) => readFileSync(file, "utf8"));
  return [...says.map(ask), ...set.toSorted(), ...own];
}

/** This system as a release names it. */
function target(): string {
  const [system, cpu] = capture(["uname", "-sm"]).trim().split(" ");
  const name = `${cpu === "arm64" ? "aarch64" : cpu}-${system === "Darwin" ? "apple-darwin" : "unknown-linux-gnu"}`;
  if (!TARGETS.includes(name)) throw new Failure(`no edge is built for ${name}`);
  return name;
}

/**
 * The FILE of the artifact NAME, if a run on a commit of main or before this one left it: never one of another branch
 * or a fork. Its bytes have the digest that GitHub recorded.
 */
export function left(name: string, file: string, into: string, github: Api = api): boolean {
  try {
    const found = find(name, github, () => undefined, isOfHistory);
    if (found === undefined) return false;
    fetched(found.zip, found.digest, file, into);
    status("ok", `took ${name} from run ${found.run}`);
    return true;
  } catch (error) {
    status(
      "info",
      `GitHub gives no ${name}, so it is built here: ${describe(error).split("\n")[0]}`,
    );
    return false;
  }
}

/** What cargo builds goes here. */
const built = (name: string): string =>
  join(process.env["CARGO_TARGET_DIR"] ?? join(ROOT, "target"), "debug", name);

function cargo(args: readonly string[]): void {
  const ran = Bun.spawnSync(["cargo", ...args], { cwd: ROOT, stdio: ["ignore", 2, 2] });
  if (ran.exitCode !== 0) throw new Failure(`cargo ${args[0]} failed (exit ${ran.exitCode})`);
}

function makeEdge(path: string): boolean {
  status("info", "compiling phux-edge: no run has left one of these sources");
  cargo(["build", "--locked", "-p", "phux-pairing"]);
  check(built("phux-edge"));
  copyFileSync(built("phux-edge"), path);
  // With its names it is larger than its place in phux.
  step(["strip", path], ROOT);
  return true;
}

const EDGE = "phux-edge";

/** The name of an edge that this computer compiles. It is as good only for the same compiler, flags and libc. */
function here(name: string): string | undefined {
  try {
    return `${name}-${keyOf("", rustHere(), /^$/)}`;
  } catch {
    // Who has no Rust can still take one.
    return undefined;
  }
}

/** The program phux-edge of the sources as they are now. */
export function edge(): string {
  notInCi();
  const own = crates();
  const name = nameOf(target(), treeNow([...BUILDS, ".cargo", ...own]), own);
  const all = shelf("edge");
  const mine = here(name);
  const taken = (path: string): boolean => {
    if (!left(name, EDGE, path)) return false;
    chmodSync(path, 0o755);
    return true;
  };
  const found =
    look(all, name, EDGE) ??
    (mine === undefined ? undefined : look(all, mine, EDGE)) ??
    keep(all, name, EDGE, taken) ??
    keep(all, mine ?? name, EDGE, makeEdge);
  if (found === undefined) throw new Failure("there is no phux-edge");
  return found;
}

/** What a run calls the page of its commit. */
export const pageOfHead = (): string => nameOfPage(git(["ls-tree", "-r", "HEAD"]));

/** The page of `phux web` of the sources as they are now, in one file. */
export async function page(): Promise<string> {
  notInCi();
  const all = shelf("page");
  const make = async (into: string): Promise<string> => {
    if ((await webBuild(into)) !== 0) throw new Failure("the page of phux web was not built");
    return join(into, PACKED);
  };
  // Another compiler makes another page, which nobody else has.
  if (process.env["BLOOD"] !== undefined) return make(join(ROOT, "target/blood/web"));
  const name = nameOfPage(treeNow(pageSources()));
  const found =
    look(all, name, PACKED) ?? keep(all, name, PACKED, (path) => left(name, PACKED, path));
  if (found !== undefined) return found;
  const made = await make(join(ROOT, "target/blood/web"));
  const kept = keep(all, name, PACKED, (path) => {
    copyFileSync(made, path);
    return true;
  });
  return kept ?? made;
}

/**
 * The archive of phux's end-to-end tests of this Rust, compiled once for all worktrees of this computer. Nothing while
 * somebody changes that Rust: cargo does less then than an archive takes. CI's own run only where there is Nix.
 */
export function tests(): string | undefined {
  notInCi();
  const files = git(["status", "--porcelain", "--no-renames", "-uall"]).split("\n").filter(Boolean);
  if (files.some((line) => !APART_OF_TESTS.test(line.slice(3)))) return undefined;
  const compiles = [...rustHere(), capture(["cargo", "nextest", "--version"])];
  const name = keyOf(git(["ls-tree", "-r", "HEAD"]), compiles, APART_OF_TESTS);
  return keep(shelf("tests"), `phux-tests-${name}`, "phux-tests.tar.zst", (path) => {
    status("info", "compiling phux's tests, once for this state of the Rust");
    cargo(["nextest", "archive", "--locked", "-p", "phux", "--tests", "--archive-file", path]);
    return true;
  });
}

/** The compiler that BLOOD names, else the pinned one. */
const blood = (): string => process.env["BLOOD"] ?? join(compiler(cacheDirectory()), "blood");

/** The edge and the tests for a judge, as far as nobody named them. In CI somebody always does. */
export function forJudges(env = process.env): void {
  if (env["CI"]) return;
  env["PHUX_TEST_EDGE"] ??= edge();
  const archive = env["PHUX_TEST_ARCHIVE"] ?? tests();
  if (archive !== undefined) env["PHUX_TEST_ARCHIVE"] = archive;
}

export interface How {
  /** As people get it. Else it is compiled quicker. */
  readonly release: boolean;
  /** It takes longer than phux itself when the terminal client has changed. */
  readonly page: boolean;
  /** A finished phux-edge, or whether it gets one: without it nothing goes over a network. */
  readonly edge: string | boolean;
}

/** Builds phux in Blood to OUT, for a developer. CI's own tests have one too, and say what it carries. */
export async function phux(out: string, how: How): Promise<number> {
  const [program, file] = [blood(), resolve(out)];
  mkdirSync(dirname(file), { recursive: true });
  sources();
  const cwd = join(ROOT, "blood/cli");
  step([program, "pkg", "fetch"], cwd);
  const build = [
    program,
    "build",
    "phux.main",
    how.release ? "--release" : "--dev",
    "-o",
    `${file}.new`,
  ];
  const ran = Bun.spawnSync(build, { cwd, stdio: ["ignore", "inherit", "inherit"] });
  if (ran.exitCode !== 0) return ran.exitCode ?? 1;
  const inside = how.edge === true ? edge() : how.edge;
  if (inside !== false) put("edge", `${file}.new`, inside);
  if (how.page) put("page", `${file}.new`, await page());
  const built = readFileSync(`${file}.new`);
  belong(built, "developer");
  // It signs for a Mac too, which starts nothing whose signature is of another content.
  replace(`${file}.new`, built);
  renameSync(`${file}.new`, file);
  // One that a judge has put there would be used in place of its own.
  rmSync(join(dirname(file), EDGE), { force: true });
  return 0;
}

/** The packages that phux in Blood is made of. */
export function packages(): readonly string[] {
  const text = readFileSync(join(ROOT, "blood/workspace.blood"), "utf8");
  return [...text.matchAll(/"([a-z/]+)"/g)].map(([, name = ""]) => name);
}

/** Those of them that PATHS are in. A package in a folder of another is one of its own. */
export function packagesOf(paths: readonly string[], all = packages()): readonly string[] {
  const deepest = all.toSorted((a, b) => b.length - a.length);
  const found = paths.flatMap(
    (path) => deepest.find((one) => path.startsWith(`blood/${one}/`)) ?? [],
  );
  return [...new Set(found)].toSorted();
}

/** Those of them that have tests: Blood calls it a failure when there is nothing to run. */
export function testedOf(paths: readonly string[]): readonly string[] {
  const files = git(["grep", "-lE", "--untracked", "^test ", "--", "blood"]).split("\n");
  const tested = packagesOf(files);
  return packagesOf(paths).filter((name) => tested.includes(name));
}

/** Runs Blood's own tests of the packages NAMES, or of those that differ from main. */
export function test(names: readonly string[]): number {
  const unknown = names.find((name) => !packages().includes(name));
  if (unknown !== undefined) throw new UsageError(`there is no package blood/${unknown}`);
  const chosen = names.length > 0 ? names : testedOf(workingChanges(mainBase()));
  sources();
  const program = blood();
  const failed = chosen.filter((name) => {
    status("info", `testing blood/${name}`);
    const cwd = join(ROOT, "blood", name);
    step([program, "pkg", "fetch"], cwd);
    return Bun.spawnSync([program, "test", "."], { cwd, stdio: ["ignore", 1, 2] }).exitCode !== 0;
  });
  if (failed.length > 0)
    throw new Failure(`failed: ${failed.map((name) => `blood/${name}`).join(", ")}`);
  return 0;
}
