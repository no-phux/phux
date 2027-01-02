// The Blood compiler phux's engine is built with. Blood publishes few releases and changes daily,
// so the pin is a commit whose CI passed. A digest-pinned release builds that commit.
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { download } from "../lib/download.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { checkBloodNotice } from "./blood-notice.ts";
import { dropDeadStores } from "./blood-stores.ts";
import { output, sh } from "./shell.ts";

const REPO = "anomalyco/blood";
/** Its CI keeps the compilers it built. */
const OURS = "no-phux/phux";
const PIN = ".config/blood-toolchain.json";
/** How often, in seconds, to ask for a compiler that is being built, and for how long. */
const PATIENCE = { seconds: 30, limit: 1800 };
const ENGINE = "blood/engine";
/** Those that take packages of Blood from the same commit as the compiler. */
const PACKAGES = ["engine", "engine/c", "terminal", "cli", "client", "config", "plugin"].map(
  (name) => `blood/${name}/package.blood`,
);
/** In a built engine: it is all there when this is. */
const ENGINE_LIBRARY = "lib/libghostty-vt.a";
const HOSTS: Record<string, string> = {
  "Darwin/arm64": "macos-arm64",
  "Linux/x86_64": "linux-x86_64",
  "Linux/aarch64": "linux-arm64",
  "Linux/arm64": "linux-arm64",
};

export interface BloodPin {
  readonly commit: string;
  readonly bootstrap: {
    readonly version: string;
    readonly archives: Readonly<Record<string, string>>;
  };
}

export function parseBloodPin(text: string, file = PIN): BloodPin {
  const root = table(JSON.parse(text));
  const bootstrap = table(root["bootstrap"]);
  const commit = str(root["commit"]) ?? "";
  const version = str(bootstrap["version"]) ?? "";
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Failure(`${file}: commit must be a full commit id`);
  if (!/^\d+\.\d+\.\d+$/.test(version))
    throw new Failure(`${file}: bootstrap.version must be X.Y.Z`);
  const archives: Record<string, string> = {};
  for (const [host, digest] of Object.entries(table(bootstrap["archives"]))) {
    const value = str(digest) ?? "";
    if (!/^[0-9a-f]{64}$/.test(value)) throw new Failure(`${file}: bad digest for ${host}`);
    archives[host] = value;
  }
  return { commit, bootstrap: { version, archives } };
}

/** Run a step quietly; on failure show what it printed. Stdout is only for the result. */
export function step(argv: readonly string[], cwd: string, env: Record<string, string> = {}): void {
  const ran = sh(
    ["env", ...Object.entries(env).map(([key, value]) => `${key}=${value}`), ...argv],
    { cwd },
  );
  if (ran.code === 0) return;
  process.stderr.write(ran.stdout + ran.stderr);
  throw new Failure(`${argv.slice(0, 2).join(" ")} failed (exit ${ran.code})`);
}

export function sha256(path: string): string {
  return new Bun.CryptoHasher("sha256").update(readFileSync(path)).digest("hex");
}

export function hostName(): string | undefined {
  return HOSTS[`${output(["uname", "-s"])}/${output(["uname", "-m"])}`];
}

/** The release compiler, checked against the pinned digest and unpacked under `stage`. */
export function bootstrapCompiler(pin: BloodPin, stage: string): string {
  const host = hostName();
  const digest = host === undefined ? undefined : pin.bootstrap.archives[host];
  if (host === undefined || digest === undefined)
    throw new Failure("Blood publishes no compiler for this host");
  const { version } = pin.bootstrap;
  const archive = `blood-${version}-${host}.tar.gz`;
  const url = `https://github.com/${REPO}/releases/download/v${version}/${archive}`;
  step(
    [
      "curl",
      "-fsSL",
      "--retry",
      "3",
      "--connect-timeout",
      "20",
      "--max-time",
      "600",
      url,
      "-o",
      archive,
    ],
    stage,
  );
  const actual = sha256(join(stage, archive));
  if (actual !== digest)
    throw new Failure(`${archive}: checksum mismatch (expected ${digest}, got ${actual})`);
  const directory = join(stage, "bootstrap");
  mkdirSync(directory);
  step(["tar", "-xzf", join(stage, archive)], directory);
  const found = [...new Bun.Glob("**/blood").scanSync({ cwd: directory, onlyFiles: true })];
  const binary = found.toSorted((left, right) => left.length - right.length)[0];
  if (binary === undefined) throw new Failure(`${archive} holds no blood executable`);
  return join(directory, binary);
}

/** Get the pinned commit's compiler under DIRECTORY and print ONLY the directory that holds `blood`. */
export function installBlood(directory: string): number {
  for (const folder of dropDeadStores()) status("info", `dropped the store of ${folder}`);
  console.log(compiler(directory));
  return 0;
}

/**
 * Moves what was built to DEST in one step, so that nobody finds half of it. Another job may have built
 * the same meanwhile; then that one, which holds PROOF, is as good and stays.
 */
export function place(built: string, dest: string, proof: string): void {
  try {
    renameSync(built, dest);
  } catch (error) {
    if (!existsSync(join(dest, proof))) throw error;
  }
}

/**
 * The newest run that kept the artifact NAME. Any fork can upload one by this name in a pull request,
 * so only runs of this repository's own branches count. That is for a computer of ours: what CI compiles
 * with is published, and .github/actions/blood-engine says where it may come from.
 */
export function runWith(name: string, answer: unknown): string | undefined {
  const own = list(table(answer)["artifacts"])
    .map(table)
    .find((artifact) => {
      const run = table(artifact["workflow_run"]);
      const from = run["head_repository_id"];
      const isOwn = from !== undefined && from === run["repository_id"];
      return artifact["name"] === name && artifact["expired"] === false && isOwn;
    });
  const id = table(own?.["workflow_run"])["id"];
  return typeof id === "number" ? id.toString() : undefined;
}

/** Unpacks the compiler that our CI built, which takes seconds, if gh finds one. */
function fetched(directory: string, stage: string): boolean {
  if (hostName() === undefined) return false;
  const name = `${basename(directory)}-${output(["uname", "-m"])}`;
  const found = sh(["gh", "api", `repos/${OURS}/actions/artifacts?name=${name}&per_page=100`]);
  const run = found.code === 0 ? runWith(name, JSON.parse(found.stdout)) : undefined;
  if (run === undefined) return false;
  const archive = join(stage, "toolchain.tar");
  const download = ["gh", "run", "download", run, "-R", OURS, "--name", name, "--dir", stage];
  const unpack = ["tar", "-xf", archive, "-C", stage, `./${basename(directory)}`];
  if (sh(download).code !== 0 || sh(unpack).code !== 0) return false;
  const built = join(stage, basename(directory));
  if (sh([join(built, "blood"), "--version"]).code !== 0) return false;
  place(built, directory, "blood");
  status("ok", `took ${name} from run ${run}`);
  return true;
}

const NOT_BUILT = `our CI has no build of the pinned Blood compiler for this kind of machine, or gh is not signed in.
Start the blood workflow on a branch with this pin; it takes about ten minutes. To build it here, three
minutes on 32 cores and longer on fewer, with 10 GB free, set PHUX_BUILD_BLOOD=1`;

/** Those runs of this repository's own branches in ANSWER that are not over. */
export function unfinished(answer: unknown): { id: string; sha: string }[] {
  return list(table(answer)["workflow_runs"])
    .map(table)
    .flatMap((run) => {
      const { id, head_sha: sha } = run;
      const from = table(run["head_repository"])["id"];
      const isOwn = from !== undefined && from === table(run["repository"])["id"];
      const isOver = run["status"] === "completed";
      return isOwn && !isOver && typeof id === "number" && typeof sha === "string"
        ? [{ id: id.toString(), sha }]
        : [];
    });
}

/** A run of the blood workflow that is making the compiler of COMMIT now. */
function making(commit: string): string | undefined {
  const runs = sh(["gh", "api", `repos/${OURS}/actions/workflows/blood.yml/runs?per_page=30`]);
  if (runs.code !== 0) return undefined;
  const raw = "Accept: application/vnd.github.raw";
  return unfinished(JSON.parse(runs.stdout)).find(({ sha }) => {
    const pin = sh(["gh", "api", "-H", raw, `repos/${OURS}/contents/${PIN}?ref=${sha}`]);
    return pin.code === 0 && parseBloodPin(pin.stdout).commit === commit;
  })?.id;
}

/** Waits for the compiler while a run of our CI is making it, and takes it then. */
function awaited(directory: string, stage: string, commit: string, patience = PATIENCE): boolean {
  const { seconds, limit } = patience;
  let run = making(commit);
  if (run === undefined) return false;
  const minutes = Math.ceil(limit / 60);
  status("info", `run ${run} is building ${basename(directory)}; waiting up to ${minutes} minutes`);
  for (let waited = 0; run !== undefined && waited < limit; waited += seconds) {
    Bun.sleepSync(seconds * 1000);
    if (fetched(directory, stage)) return true;
    run = making(commit);
  }
  return false;
}

/** Only CI builds the compiler unasked. */
function mayBuild(env = process.env): boolean {
  return Boolean(env["CI"]) || env["PHUX_BUILD_BLOOD"] === "1";
}

/** The directory is named by commit, so an existing one is reused as it is. */
export function compiler(directory: string, pin = readBloodPin(), patience = PATIENCE): string {
  mkdirSync(directory, { recursive: true });
  const base = resolve(directory);
  const dest = join(base, `blood-${pin.commit.slice(0, 10)}`);
  if (existsSync(join(dest, "blood"))) return dest;
  const stage = mkdtempSync(join(base, ".blood-build."));
  try {
    if (!process.env["CI"] && fetched(dest, stage)) return dest;
    if (!mayBuild()) {
      if (awaited(dest, stage, pin.commit, patience)) return dest;
      throw new Failure(NOT_BUILT);
    }
    status("info", `building Blood ${pin.commit.slice(0, 10)} with ${pin.bootstrap.version}`);
    const bootstrap = bootstrapCompiler(pin, stage);
    const source = join(stage, "source");
    mkdirSync(source);
    step(["git", "init", "-q"], source);
    const url = `https://github.com/${REPO}`;
    download(["git", "fetch", "-q", "--depth", "1", url, pin.commit], { cwd: source });
    step(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], source);
    checkBloodNotice(source);
    const workspace = join(stage, "workspace");
    step(["sh", "tools/stage-bootstrap-ws.sh", workspace], source);
    const built = join(stage, "built");
    mkdirSync(built);
    const env = { SOURCE_DATE_EPOCH: "0", ...jobs() };
    step(
      [
        bootstrap,
        "build",
        "--db",
        join(stage, "db"),
        "blood.drive.main",
        "-o",
        join(built, "blood"),
      ],
      workspace,
      env,
    );
    step([join(built, "blood"), "build", "--std-store", join(built, "std-store")], workspace, env);
    place(built, dest, "blood");
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  return dest;
}

/**
 * Names an engine by everything it is built from: the engine's files, the pin, the target and the
 * oldest systems it is for.
 */
export function engineName(root: string, target: string | undefined): string {
  const hash = new Bun.CryptoHasher("sha256").update(readFileSync(join(root, PIN)));
  hash.update(JSON.stringify(oldest(target)));
  const files = [...new Bun.Glob("**/*.blood").scanSync({ cwd: join(root, ENGINE) })];
  const own = files.toSorted().map((file) => join(ENGINE, file));
  for (const file of ["blood/package.lock", ...own]) {
    hash.update(`\0${file}\0`).update(readFileSync(join(root, file)));
  }
  return `engine-${target ?? "host"}-${hash.digest("hex").slice(0, 16)}`;
}

/**
 * Build the engine and, when needed, its compiler under DIRECTORY; prints ONLY the prefix that
 * GHOSTTY_DIR takes. TARGET is one of Blood's, such as ios-arm64. An engine whose sources have
 * not changed is reused.
 */
export function bloodEngine(directory: string, target: string | undefined, root = ROOT): number {
  const base = resolve(directory);
  const blood = join(compiler(base), "blood");
  const dest = join(base, engineName(root, target));
  if (!existsSync(join(dest, ENGINE_LIBRARY))) {
    const stage = mkdtempSync(join(base, ".engine-build."));
    try {
      status("info", `building phux's engine for ${target ?? "this host"}`);
      const source = join(root, ENGINE, "c");
      const env = { ...oldest(target), ...jobs() };
      step([blood, "pkg", "fetch"], source, env);
      const built = join(stage, "engine");
      const library = join(built, ENGINE_LIBRARY);
      const header = join(built, "include/ghostty/vt.h");
      for (const file of [library, header]) mkdirSync(dirname(file), { recursive: true });
      const options = target === undefined ? [] : ["--target", target];
      // Apple's linker would read it as the platform of an iOS build.
      const clean = isIos(target) ? ["-u", "MACOSX_DEPLOYMENT_TARGET"] : [];
      const build = [blood, "build", ".", "--rt-prefix", "engine", "--emit", "staticlib"];
      const files = ["--emit-header", header, "-o", library];
      step(["env", ...clean, ...build, ...files, ...options], source, env);
      place(built, dest, ENGINE_LIBRARY);
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
  }
  console.log(dest);
  return 0;
}

/**
 * The oldest systems phux supports. Blood would ask for AVX2 on x86-64, and a program that uses it
 * dies on a processor without it. On a Mac it asks for an M1, as phux does, and may wait with a call
 * that macOS has since 14.4: asked for anything older, it builds for 15.0 and does not say so.
 */
export function oldest(
  target: string | undefined,
  platform = process.platform,
): Record<string, string> {
  const mac = target === undefined ? platform === "darwin" : target.startsWith("macos");
  return mac ? { MACOSX_DEPLOYMENT_TARGET: "14.4" } : { BLOOD_CPU: "generic" };
}

export function isIos(target: string | undefined): boolean {
  return target?.startsWith("ios") === true;
}

export function jobs(): Record<string, string> {
  const value = process.env["BLOOD_JOBS"];
  return value === undefined ? {} : { BLOOD_JOBS: value };
}

export function readBloodPin(root = ROOT): BloodPin {
  return parseBloodPin(readFileSync(join(root, PIN), "utf8"));
}

/** The newest commit on Blood's default branch whose whole CI run passed. */
export function newestGreen(runs: unknown): string {
  for (const run of Array.isArray(runs) ? runs : []) {
    const sha = str(table(run)["headSha"]) ?? "";
    if (/^[0-9a-f]{40}$/.test(sha)) return sha;
  }
  throw new Failure("found no passing Blood CI run");
}

/** The release a compiler built from this `compiler/ir/version.blood` calls itself. */
export function bloodVersion(source: string): string {
  const parts = ["MAJOR", "MINOR", "PATCH"].map((part) => {
    const line = new RegExp(`^pub const BLOOD_VERSION_${part}: u16 = (\\d+)u16\\s*$`, "m");
    const value = line.exec(source)?.[1];
    if (value === undefined) throw new Failure(`Blood's version file has no ${part}`);
    return value;
  });
  return parts.join(".");
}

function gh(what: string, args: readonly string[]): string {
  const ran = sh(["gh", ...args]);
  if (ran.code !== 0) throw new Failure(`could not ${what}: ${ran.stderr.trim()}`);
  return ran.stdout;
}

/** GitHub answers with every tag that starts with the name, and with none rather than an error. */
function isPublished(version: string): boolean {
  const path = `repos/${REPO}/git/matching-refs/tags/v${version}`;
  const refs: unknown = JSON.parse(gh("list Blood's tags", ["api", path]));
  if (!Array.isArray(refs)) throw new Failure("could not list Blood's tags: not a list");
  return refs.some((ref) => str(table(ref)["ref"]) === `refs/tags/v${version}`);
}

/**
 * The archives of a published release, as the pin names them. Blood's source uses what its newest
 * release can compile, so a pin that moved without this would soon not build.
 */
function released(version: string): BloodPin["bootstrap"] {
  const path = `repos/${REPO}/releases/tags/v${version}`;
  const assets = table(JSON.parse(gh(`read Blood's release ${version}`, ["api", path])))["assets"];
  const digests = new Map(
    (Array.isArray(assets) ? assets : []).map((asset) => [
      str(table(asset)["name"]),
      str(table(asset)["digest"]),
    ]),
  );
  const hosts = [...new Set(Object.values(HOSTS))].toSorted();
  const archives = hosts.map((host) => {
    const archive = `blood-${version}-${host}.tar.gz`;
    const digest = /^sha256:([0-9a-f]{64})$/.exec(digests.get(archive) ?? "")?.[1];
    if (digest === undefined) throw new Failure(`Blood's release has no digest for ${archive}`);
    return [host, digest] as const;
  });
  return { version, archives: Object.fromEntries(archives) };
}

/**
 * Move the compiler and engine pins to Blood's newest green commit, and the release that builds it to
 * the one that commit calls itself; prints the commit. Locking the
 * packages of the engine and the terminal client, building and testing are the caller's job.
 *
 * Right after a release a commit calls itself the next one, which has no tag and no archives yet.
 * Then nothing is moved and nothing is printed.
 */
function newestCommit(): string {
  const query = ["run", "list", "-R", REPO, "--branch", "dev", "--workflow", "ci.yml"];
  const newest = ["--status", "success", "--limit", "1", "--json", "headSha"];
  return newestGreen(JSON.parse(gh("list Blood's CI runs", [...query, ...newest])));
}

/** To COMMIT, or Blood's newest green one: jobs of one run must all move to the same. */
export function rollBlood(root = ROOT, commit = newestCommit()): number {
  const file = `repos/${REPO}/contents/compiler/ir/version.blood?ref=${commit}`;
  const raw = ["api", "-H", "Accept: application/vnd.github.raw", file];
  const version = bloodVersion(gh("read Blood's version", raw));
  if (!isPublished(version)) {
    const short = commit.slice(0, 10);
    status("info", `Blood ${short} is ${version}, which is not published yet; the pin stays`);
    return 0;
  }
  const path = join(root, PIN);
  const text = readFileSync(path, "utf8");
  const pin = parseBloodPin(text);
  if (pin.commit === commit) status("ok", "already at Blood's newest green commit");
  else {
    const moved = { ...table(JSON.parse(text)), commit, bootstrap: released(version) };
    writeFileSync(path, `${JSON.stringify(moved, null, 2)}\n`);
    for (const name of PACKAGES) {
      const manifest = join(root, name);
      writeFileSync(manifest, readFileSync(manifest, "utf8").replaceAll(pin.commit, commit));
    }
  }
  console.log(commit);
  return 0;
}
