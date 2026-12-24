// Blood's own packages as phux uses them: the ones of the pinned commit, with the patches in
// blood/ui-patches. They become members of the workspace in blood/, under the paths they have in
// Blood's repository, because the batches in their manifests are written from its root.
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { fetchBlood, place, readBloodPin } from "./blood.ts";
import { sh } from "./shell.ts";

const PATCHES = "blood/ui-patches";
/** What the terminal client and the desktop app name in their manifests. */
const WANTED = ["ui", "ui.app", "ui.desktop", "ui.terminal", "vt", "toml"];
/** Beside the packages: the name of the set they are from. */
const STAMP = ".phux-packages";

interface Package {
  readonly directory: string;
  readonly deps: readonly string[];
}

/** The patches in the order of their numbers. */
export function patchFiles(root = ROOT): string[] {
  const directory = join(root, PATCHES);
  const names = readdirSync(directory).filter((name) => name.endsWith(".patch"));
  const wrong = names.find((name) => !/^\d{4}-[a-z0-9-]+\.patch$/.test(name));
  if (wrong !== undefined) throw new Failure(`${PATCHES}/${wrong}: name it NNNN-name.patch`);
  const numbers = names.map((name) => name.slice(0, 4));
  if (new Set(numbers).size !== numbers.length)
    throw new Failure(`${PATCHES}: two patches have the same number`);
  return names.toSorted().map((name) => join(directory, name));
}

/** Applies each patch to the checkout at SOURCE, or fails with the name of the one that does not fit. */
export function applyPatches(source: string, patches: readonly string[], commit: string): void {
  for (const patch of patches) {
    // Without this, git would look for a repository above SOURCE and skip what is outside of it.
    const env = { ...process.env, GIT_CEILING_DIRECTORIES: dirname(resolve(source)) };
    const ran = sh(["git", "apply", "--whitespace=nowarn", patch], { cwd: source, env });
    if (ran.code === 0) continue;
    const name = patch.slice(patch.lastIndexOf("/") + 1);
    throw new Failure(
      `${PATCHES}/${name} does not apply to Blood ${commit.slice(0, 10)}:\n${ran.stderr.trim()}`,
    );
  }
}

/** Every package under SOURCE/pkg by name. Names of batches do not count, only those of a Dep. */
function packages(source: string): Map<string, Package> {
  const found = new Map<string, Package>();
  for (const file of new Bun.Glob("pkg/**/package.blood").scanSync({ cwd: source })) {
    const text = readFileSync(join(source, file), "utf8").replaceAll(/^\s*\/\/.*$/gm, "");
    const name = /\bname:\s*"([^"]+)"/.exec(text)?.[1];
    if (name === undefined) throw new Failure(`Blood's ${file} has no name`);
    const deps = [...text.matchAll(/\bDep\s*\{\s*name:\s*"([^"]+)"/g)].map((dep) => dep[1] ?? "");
    found.set(name, { directory: dirname(file), deps });
  }
  return found;
}

/** The directories of the packages named and of all they need, for their tests too. */
export function neededDirectories(source: string, wanted: readonly string[] = WANTED): string[] {
  const all = packages(source);
  const directories = new Set<string>();
  const left = [...wanted];
  for (let name = left.pop(); name !== undefined; name = left.pop()) {
    const found = all.get(name);
    if (found === undefined) throw new Failure(`Blood has no package ${name}`);
    if (directories.has(found.directory)) continue;
    directories.add(found.directory);
    left.push(...found.deps);
  }
  return [...directories].toSorted();
}

/**
 * Copies those packages to DEST. A package inside another one's directory comes only if it is needed
 * itself. Blood's tests stay behind: `blood test` would run them with phux's own.
 */
export function copyPackages(source: string, dest: string): void {
  const needed = new Set(neededDirectories(source));
  const others = new Set(
    [...packages(source).values()]
      .map((one) => join(source, one.directory))
      .filter((directory) => !needed.has(directory.slice(source.length + 1))),
  );
  for (const directory of needed) {
    cpSync(join(source, directory), join(dest, directory), {
      recursive: true,
      filter: (path) => !others.has(path) && !path.endsWith("_tests.blood"),
    });
  }
}

/** Names the packages by all that decides them: the commit, the patches and this file. */
export function packagesName(root = ROOT): string {
  const { commit } = readBloodPin(root);
  const hash = new Bun.CryptoHasher("sha256").update(readFileSync(import.meta.path));
  for (const patch of patchFiles(root))
    hash.update(`\0${patch.slice(root.length)}\0`).update(readFileSync(patch));
  return `packages-${commit.slice(0, 10)}-${hash.digest("hex").slice(0, 16)}`;
}

/** The patched packages under BASE, made when they are not there yet. */
function patched(base: string, root: string): string {
  const { commit } = readBloodPin(root);
  const dest = join(base, packagesName(root));
  if (existsSync(join(dest, STAMP))) return dest;
  const stage = mkdtempSync(join(base, ".packages."));
  try {
    status("info", `patching the packages of Blood ${commit.slice(0, 10)}`);
    const source = join(stage, "source");
    fetchBlood(source, commit);
    applyPatches(source, patchFiles(root), commit);
    const built = join(stage, "built");
    copyPackages(source, built);
    writeFileSync(join(built, STAMP), `${packagesName(root)}\n`);
    place(built, dest, STAMP);
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  return dest;
}

/**
 * Puts the packages into blood/pkg, which git ignores, and prints ONLY that directory. DIRECTORY
 * keeps them for the next checkout. Blood refuses a symbolic link here, so this is a copy.
 */
export function bloodPackages(directory: string, root = ROOT): number {
  const base = resolve(directory);
  const dest = join(root, "blood/pkg");
  const stamp = join(dest, STAMP);
  const name = packagesName(root);
  if (!existsSync(stamp) || readFileSync(stamp, "utf8").trim() !== name) {
    mkdirSync(base, { recursive: true });
    const from = patched(base, root);
    const stage = mkdtempSync(join(root, "blood/.pkg."));
    try {
      cpSync(join(from, "pkg"), join(stage, "pkg"), { recursive: true });
      cpSync(join(from, STAMP), join(stage, "pkg", STAMP));
      rmSync(dest, { recursive: true, force: true });
      renameSync(join(stage, "pkg"), dest);
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
  }
  console.log(dest);
  return 0;
}
