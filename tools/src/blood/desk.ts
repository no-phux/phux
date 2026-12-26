// Builds the desktop app (`blood/desktop`). It draws with Blood's `ui`, which only a workspace of its own
// can build, so one is put together in `blood/.work/desk` out of phux's two packages and Blood's.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { parseBloodPin } from "../dev/blood.ts";
import { sh } from "../dev/shell.ts";
import { applyPatches, closedAtBlood, patchFiles, sparePatches } from "./desk-patches.ts";
import { trimStore } from "./desk-store.ts";
import { withLock } from "./lock.ts";

export const DESKTOP = join(ROOT, "blood/desktop");
const PATCHES = join(DESKTOP, "patches");
/** Makes the Wayland bindings that the patches include. */
const BINDINGS = join(PATCHES, "bindings.sh");
export const WORK = join(ROOT, "blood/.work/desk");
/**
 * Blood's packages that are members, and what of them no desktop needs. All come from one commit: those
 * of the last release may not fit a newer standard library.
 */
const PACKAGES = "abi ansi diff fuzzy html http image md motion pty schedule tls toml ui vt"
  .split(" ")
  .map((name) => `pkg/${name}`);
const LEFT_OUT =
  "web android examples inbox cabi h3 export_tests refusals *_tests.blood .blood".split(" ");
/** The same, as a patch names them: Blood's patches change its tests too. */
const UNPATCHED = LEFT_OUT.map((name) => (name.includes("*") ? name : `*/${name}/*`));

function done(argv: readonly string[], cwd: string): void {
  const ran = sh(argv, { cwd });
  if (ran.code === 0) return;
  process.stderr.write(ran.stdout + ran.stderr);
  throw new Failure(`${argv.slice(0, 3).join(" ")} failed (exit ${ran.code})`);
}

/** Blood's own packages at the pinned commit, fetched once for this machine. */
function source(cache: string, commit: string): string {
  const directory = join(cache, `source-${commit.slice(0, 10)}`);
  // One that an older phux fetched may lack a package.
  if (PACKAGES.every((name) => existsSync(join(directory, name, "package.blood"))))
    return directory;
  status("info", `fetching Blood's packages at ${commit.slice(0, 10)}`);
  // Another checkout of phux may use packages there that this one does not.
  const verb = existsSync(join(directory, ".git")) ? "add" : "set";
  mkdirSync(directory, { recursive: true });
  done(["git", "init", "-q"], directory);
  done(["git", "sparse-checkout", verb, ...PACKAGES], directory);
  const url = "https://github.com/anomalyco/blood.git";
  done(["git", "fetch", "-q", "--depth", "1", "--filter=blob:none", url, commit], directory);
  done(["git", "checkout", "-q", commit], directory);
  return directory;
}

/** A package's manifest without its tests, whose packages would be fetched too. */
export function asMember(manifest: string): string {
  return manifest
    .replaceAll(/\n *test_(?:deps|caps): \[[^]*?\](?=,?\n)/g, "")
    .replaceAll(/\n *Batch \{ name: "tests"[^\n]*(?=\n)/g, "")
    .replaceAll(/\n *unloaded: [^\n]*(?=\n)/g, "");
}

/** The client's manifest with Blood's packages taken from the workspace, not fetched. */
export function withMembers(manifest: string): string {
  const source = /(name: "[\w.]+"), source: \.(?:Blood|Git \{[^}]*\})(?:, caps: \[[^\]]*\])?/g;
  const out = manifest.replaceAll(source, "$1");
  if (out === manifest || out.includes("source:"))
    throw new Failure(
      "blood/client/package.blood: its packages are named in a way desk.ts does not know",
    );
  return out;
}

/** Says whether phux's patches fit Blood's packages at COMMIT. Needs no compiler. */
export function patchCheck(commit = pinned()): number {
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Failure(`${commit}: give the whole commit`);
  const from = source(cacheDirectory(), commit);
  const tree = mkdtempSync(join(tmpdir(), "desk-patches-"));
  try {
    for (const name of PACKAGES) done(["rsync", "-a", "-R", name, `${tree}/`], from);
    const patches = patchFiles(PATCHES);
    applyPatches(tree, patches);
    status("ok", `${patches.length} patches fit Blood ${commit.slice(0, 10)}`);
    return 0;
  } finally {
    rmSync(tree, { recursive: true, force: true });
  }
}

/** Prints the patches whose issue Blood has closed, or nothing. */
export function patchSpare(): number {
  const spare = sparePatches(readFileSync(join(PATCHES, "README.md"), "utf8"), closedAtBlood);
  if (spare !== "") process.stdout.write(`${spare}\n`);
  return 0;
}

function pinned(): string {
  return parseBloodPin(readFileSync(join(ROOT, ".config/blood-toolchain.json"), "utf8")).commit;
}

function cacheDirectory(): string {
  return join(process.env["XDG_CACHE_HOME"] ?? join(homedir(), ".cache"), "phux/blood");
}

/** Blood's packages in the workspace, with phux's patches. Kept until the pin or a patch changes. */
function packages(cache: string, commit: string): void {
  const patches = existsSync(PATCHES) ? patchFiles(PATCHES) : [];
  const text = [...patches, BINDINGS].map((name) => readFileSync(name, "utf8"));
  const stamp = Bun.hash(
    [commit, asMember.toString(), ...PACKAGES, ...LEFT_OUT, ...text].join("\0"),
  ).toString();
  const mark = join(WORK, "packages");
  if (existsSync(mark) && readFileSync(mark, "utf8") === stamp) return;
  const from = source(cache, commit);
  // A patch that fails leaves a tree that no stamp may name.
  rmSync(mark, { force: true });
  const exclude = LEFT_OUT.map((name) => `--exclude=${name}`);
  mkdirSync(join(WORK, "pkg"), { recursive: true });
  for (const name of PACKAGES) {
    done(["rsync", "-a", "--delete", ...exclude, join(from, name), "pkg/"], WORK);
  }
  applyPatches(WORK, patches, UNPATCHED);
  done(["sh", BINDINGS, "pkg/ui", "desktop/native"], WORK);
  for (const file of new Bun.Glob("pkg/**/package.blood").scanSync({ cwd: WORK })) {
    const path = join(WORK, file);
    writeFileSync(path, asMember(readFileSync(path, "utf8")));
  }
  writeFileSync(mark, stamp);
}

/** The pinned compiler, or the one in BLOOD. It may not be there. */
export function compilerPath(): string {
  return process.env["BLOOD"] ?? join(cacheDirectory(), `blood-${pinned().slice(0, 10)}`, "blood");
}

/** Does `act` while nothing else of this worktree changes or uses the workspace. */
export function exclusively<T>(act: () => T, patience = Infinity): T {
  mkdirSync(WORK, { recursive: true });
  // Not inside: a new file at its root makes the compiler look at everything again.
  return withLock(join(ROOT, "blood/.work/desk.lock"), act, patience);
}

/** Puts the workspace together. */
export function workspace(): void {
  if (!existsSync(compilerPath())) throw new Failure(`no compiler at ${compilerPath()}; set BLOOD`);
  const commit = pinned();
  mkdirSync(WORK, { recursive: true });
  trimStore(join(WORK, "desktop"));
  trimStore(join(ROOT, "blood/client"));
  packages(cacheDirectory(), commit);
  const out = [
    "--exclude=.blood",
    "--exclude=package.lock",
    "--exclude=workspace",
    "--exclude=patches",
    "--exclude=/client/package.blood",
    // From bindings.sh.
    "--exclude=third_party",
  ];
  done(["rsync", "-a", "--delete", ...out, "blood/client", "blood/desktop", WORK], ROOT);
  const text = (path: string) => readFileSync(join(ROOT, "blood", path), "utf8");
  settle("client/package.blood", withMembers(text("client/package.blood")));
  settle("workspace.blood", text("desktop/workspace/workspace.blood"));
  // The compiler looks for it at the root of the workspace only.
  settle("blood-lint.json", text("desktop/blood-lint.json"));
}

/** Writes a file of the workspace. One that is written again, even the same, makes the compiler check all. */
export function settle(path: string, text: string): void {
  const file = join(WORK, path);
  if (!existsSync(file) || readFileSync(file, "utf8") !== text) writeFileSync(file, text);
}

/** Runs the compiler in the workspace. Answers its status. */
export function desk(args: string[]): number {
  return exclusively(() => {
    workspace();
    const run = Bun.spawnSync(["nice", "-n", "10", compilerPath(), ...args], {
      cwd: join(WORK, "desktop"),
      // Several of these run on one machine.
      env: { BLOOD_JOBS: "4", ...process.env },
      stdio: ["inherit", "inherit", "inherit"],
    });
    // None: a signal ended it.
    return run.exitCode ?? 1;
  });
}
