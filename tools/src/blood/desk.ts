// Builds the desktop app (`blood/desktop`) and the client for a browser (`blood/web`). The app draws with Blood's `ui`, which only a workspace of its own
// can build, so one is put together in `blood/.work/desk` out of phux's packages and Blood's.
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { download } from "../lib/download.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { compiler, parseBloodPin } from "../dev/blood.ts";
import { sh } from "../dev/shell.ts";
import { applyPatches, closedAtBlood, patchFiles, sparePatches } from "./desk-patches.ts";
import { trimStore } from "./desk-store.ts";
import { withLock } from "./lock.ts";

export const DESKTOP = join(ROOT, "blood/desktop");
/** The font of the icons, which the phone apps have too. A program built here looks for it in the folder above its own. */
const ICONS = "clients/rune/assets/fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf";
const PATCHES = join(DESKTOP, "patches");
/** Makes the Wayland bindings of our own C. */
const BINDINGS = join(PATCHES, "bindings.sh");
export const WORK = join(ROOT, "blood/.work/desk");
/** The packages of phux that are members. What they name decides which of Blood's are. */
const OURS = ["client", "config", "words", "web", "phone", "desktop", "desktop/native"];
/** Those that name Blood's packages by their commit, which are members here. */
const LINKED = ["client", "config"];
/** What of Blood's packages no desktop needs. */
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

/** The folders of Blood's `pkg` that hold what MANIFESTS name: `ui.tokens` is in `ui`. */
export function foldersOf(manifests: readonly string[]): string[] {
  const text = manifests.map(asMember).join("\n");
  const names = (pattern: RegExp) => [...text.matchAll(pattern)].map((found) => found[1] ?? "");
  const own = new Set(names(/^ {4}name: "([^"]+)"/gm));
  const others = names(/\bDep \{ name: "([^"]+)"/g).filter((name) => !own.has(name));
  return [...new Set(others.map((name) => name.replace(/\..*/, "")))];
}

function wanted(): string[] {
  const manifest = (name: string) => join(ROOT, "blood", name, "package.blood");
  return foldersOf(OURS.map((name) => readFileSync(manifest(name), "utf8")));
}

/** The folders that phux wants, and those that they need in turn, as far as they are in PKG. */
export function needed(pkg: string, from = wanted()): string[] {
  const all = new Set(from);
  // A set hands out what is added on the way too.
  for (const folder of all) {
    const manifests = [...new Bun.Glob(`${folder}/**/package.blood`).scanSync({ cwd: pkg })]
      .filter((file) => !file.split("/").some((part) => LEFT_OUT.includes(part)))
      .map((file) => readFileSync(join(pkg, file), "utf8"));
    for (const other of foldersOf(manifests)) all.add(other);
  }
  return [...all].toSorted();
}

/**
 * Blood's packages at COMMIT that phux needs, fetched once for this machine. All come from one commit:
 * those of the last release may not fit a newer standard library.
 */
function source(cache: string, commit: string, from = wanted()): { pkg: string; names: string[] } {
  const directory = join(cache, `source-${commit.slice(0, 10)}`);
  const pkg = join(directory, "pkg");
  mkdirSync(pkg, { recursive: true });
  const lacks = (name: string) => !existsSync(join(pkg, name, "package.blood"));
  for (;;) {
    const names = needed(pkg, from);
    const missing = names.filter(lacks);
    if (missing.length === 0) return { pkg, names };
    fetchPackages(directory, commit, missing);
    const gone = missing.filter(lacks);
    if (gone.length > 0) throw new Failure(`Blood ${commit} has no pkg/${gone.join(", pkg/")}`);
  }
}

function fetchPackages(directory: string, commit: string, names: readonly string[]): void {
  status("info", `fetching ${names.join(", ")} of Blood ${commit.slice(0, 10)}`);
  // Another checkout of phux may use packages there that this one does not.
  const verb = existsSync(join(directory, ".git")) ? "add" : "set";
  done(["git", "init", "-q"], directory);
  done(["git", "sparse-checkout", verb, ...names.map((name) => `pkg/${name}`)], directory);
  const url = "https://github.com/anomalyco/blood.git";
  const within = { cwd: directory };
  download(["git", "fetch", "-q", "--depth", "1", "--filter=blob:none", url, commit], within);
  // This fetches the files themselves.
  download(["git", "checkout", "-q", commit], within);
}

/** A package's manifest without its tests, whose packages would be fetched too. */
export function asMember(manifest: string): string {
  return manifest
    .replaceAll(/\n *test_(?:deps|caps): \[[^]*?\](?=,?\n)/g, "")
    .replaceAll(/\n *Batch \{ name: "tests"[^\n]*(?=\n)/g, "")
    .replaceAll(/\n *unloaded: [^\n]*(?=\n)/g, "");
}

/** The client's manifest with Blood's packages taken from the workspace, not fetched, and without its program. */
export function withMembers(manifest: string): string {
  const source = /(name: "[\w.]+"), source: \.(?:Blood|Git \{[^}]*\})(?:, caps: \[[^\]]*\])?/g;
  const out = manifest.replaceAll(source, "$1");
  if (out === manifest || out.includes("source:"))
    throw new Failure(
      "a package.blood names its packages in a way desk.ts does not know",
    );
  return out.replace(/\n *entry: [^\n]*/, "");
}

/** Says whether phux's patches fit Blood's packages at COMMIT. Needs no compiler. */
export function patchCheck(commit = pinned()): number {
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Failure(`${commit}: give the whole commit`);
  const { pkg, names } = source(cacheDirectory(), commit);
  const tree = mkdtempSync(join(tmpdir(), "desk-patches-"));
  try {
    done(["rsync", "-a", ...names, `${tree}/pkg/`], pkg);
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

/** The folder of one of Blood's packages at the pinned commit, as Blood has it. */
export function bloodPackage(name: string): string {
  return join(source(cacheDirectory(), pinned(), [name]).pkg, name);
}

/** The View host is shipped with ui, but is not a desktop workspace member. */
export function androidUi(): string {
  return join(cacheDirectory(), `source-${pinned().slice(0, 10)}`, "pkg/ui/android");
}

export function cacheDirectory(): string {
  return join(process.env["XDG_CACHE_HOME"] ?? join(homedir(), ".cache"), "phux/blood");
}

/** Blood's packages in the workspace, with phux's patches. Kept until the pin or a patch changes. */
function packages(cache: string, commit: string): void {
  const patches = existsSync(PATCHES) ? patchFiles(PATCHES) : [];
  const text = [...patches, BINDINGS].map((name) => readFileSync(name, "utf8"));
  // Without it there are no bindings. It may be installed after the first time, as CI does.
  const scanner = Bun.which("wayland-scanner") ?? "";
  const from = [commit, asMember.toString(), ...wanted(), ...LEFT_OUT, scanner, ...text];
  const stamp = Bun.hash(from.join("\0")).toString();
  const mark = join(WORK, "packages");
  if (existsSync(mark) && readFileSync(mark, "utf8") === stamp) return;
  const { pkg, names } = source(cache, commit);
  // A patch that fails leaves a tree that no stamp may name.
  rmSync(mark, { force: true });
  const exclude = LEFT_OUT.map((name) => `--exclude=${name}`);
  mkdirSync(join(WORK, "pkg"), { recursive: true });
  // Every folder there is a member, also one that nothing needs any longer.
  const old = readdirSync(join(WORK, "pkg")).filter((name) => !names.includes(name));
  for (const name of old) rmSync(join(WORK, "pkg", name), { recursive: true });
  const folders = names.map((name) => join(pkg, name));
  done(["rsync", "-a", "--delete", ...exclude, ...folders, "pkg/"], WORK);
  applyPatches(WORK, patches, UNPATCHED);
  done(["sh", BINDINGS, "desktop/native"], WORK);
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
  if (process.env["BLOOD"] === undefined) compiler(cacheDirectory());
  else if (!existsSync(compilerPath()))
    throw new Failure(`BLOOD: no compiler at ${compilerPath()}`);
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
    ...LINKED.map((name) => `--exclude=/${name}/package.blood`),
    "--exclude=/desktop/base/version.blood",
    "--exclude=/web/page",
    // From bindings.sh.
    "--exclude=third_party",
  ];
  done(
    [
      "rsync",
      "-a",
      "--delete",
      ...out,
      "blood/client",
      "blood/config",
      "blood/words",
      "blood/web",
      "blood/phone",
      "blood/desktop",
      WORK,
    ],
    ROOT,
  );
  done(["rsync", "-a", ICONS, "packaging/blood-desktop/PhuxMarks.ttf", "blood/.work/"], ROOT);
  const text = (path: string) => readFileSync(join(ROOT, "blood", path), "utf8");
  for (const name of LINKED)
    settle(`${name}/package.blood`, withMembers(text(`${name}/package.blood`)));
  settle("desktop/base/version.blood", versionFile(readFileSync(join(ROOT, "Cargo.toml"), "utf8")));
  for (const file of ["workspace.blood", "package.blood"])
    settle(file, text(`desktop/workspace/${file}`));
  // The compiler looks for it at the root of the workspace only.
  settle("blood-lint.json", text("desktop/blood-lint.json"));
}

/** The app has phux's version, which stands in phux's `Cargo.toml` alone. */
export function versionFile(cargo: string): string {
  const found = /^\[workspace\.package\]\n(?:(?!\[).*\n)*?version = "(\d+\.\d+\.\d+)"$/m.exec(
    cargo,
  );
  if (found?.[1] === undefined) throw new Failure("Cargo.toml has no version of phux");
  return `/// Written by tools/src/blood/desk.ts.\nnamespace desk.base\n\n/// That of phux, without the build.\npub const VERSION: str = "${found[1]}"\n`;
}

/** Writes a file of the workspace. One that is written again, even the same, makes the compiler check all. */
export function settle(path: string, text: string): void {
  const file = join(WORK, path);
  if (!existsSync(file) || readFileSync(file, "utf8") !== text) writeFileSync(file, text);
}

/** Runs the compiler on one of our packages in the workspace. Answers its status. */
export function desk(args: string[], member = "desktop", env: Record<string, string> = {}): number {
  return exclusively(() => {
    workspace();
    const run = Bun.spawnSync(["nice", "-n", "10", compilerPath(), ...args], {
      cwd: join(WORK, member),
      // Several of these run on one machine.
      env: { BLOOD_JOBS: "4", ...env, ...process.env },
      stdio: ["inherit", "inherit", "inherit"],
    });
    // None: a signal ended it.
    return run.exitCode ?? 1;
  });
}
