// What a Mac compiled of crates.io for the blood channel, handed from a commit that landed to the next candidate.
// Only crates.io: phux's own crates and those that it takes from git are built anew by everyone. A landing that
// has to build does so from nothing, but what it signs is mostly a candidate's phux, and that has these crates in it.
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { capture, captureBytes } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { pick, refusal } from "./built.ts";

const CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index";
/** Everything below cargo's target folder that this is about: one folder for each package (Cargo's build layout 2). */
const BUILD = "release/build";
const PACKED = "deps.tar.zst";

interface Lock {
  readonly crates: readonly Table[];
  /** Names of crates.io that no crate of another source has as well. */
  readonly names: ReadonlySet<string>;
}

export function readLock(text: string): Lock {
  const all = list(table(Bun.TOML.parse(text))["package"]).map(table);
  const crates = all.filter((each) => each["source"] === CRATES_IO);
  const others = new Set(all.filter((each) => !crates.includes(each)).map((each) => each["name"]));
  const names = crates.flatMap((each) => str(each["name"]) ?? []);
  return { crates, names: new Set(names.filter((name) => !others.has(name))) };
}

/** All that decides what the compiled crates are. phux's own version, which each release raises, is not in it. */
export function keyOf(lock: Lock, inputs: readonly string[]): string {
  const crates = lock.crates.map((each) => [
    each["name"],
    each["version"],
    each["checksum"],
    each["dependencies"],
  ]);
  return new Bun.CryptoHasher("sha256")
    .update(JSON.stringify([crates, inputs]))
    .digest("hex")
    .slice(0, 32);
}

/** What compiles here: each says its version. */
export function toolchain(): string[] {
  const tools = [
    ["rustc", "-vV"],
    ["cc", "--version"],
    ["uname", "-sm"],
  ];
  if (process.platform === "darwin") tools.push(["xcrun", "--show-sdk-version"]);
  return tools.map((tool) => capture(tool));
}

function key(target: string): string {
  const read = (path: string): string => readFileSync(join(ROOT, path), "utf8");
  return keyOf(readLock(read("Cargo.lock")), [
    target,
    ...toolchain(),
    // The flags are in the script, and the profile in Cargo.toml.
    read("packaging/build-release-binaries.sh"),
    read(".cargo/config.toml"),
    JSON.stringify(table(table(Bun.TOML.parse(read("Cargo.toml")))["profile"])["release"]),
  ]);
}
const artifact = (target: string): string => `deps-${target}-${key(target)}`;

/** Which entries of an archive are no part of a package of crates.io. */
export function strangers(entries: readonly string[], names: ReadonlySet<string>): string[] {
  return entries.filter((entry) => {
    const parts = entry.replace(/\/$/, "").split("/");
    const [release, build, name] = parts;
    return `${release}/${build}` !== BUILD || !names.has(name ?? "") || parts.includes("..");
  });
}

/** Pack what TARGET-DIR holds of crates.io into the folder INTO. */
export function keep(target: string, from: string, into: string): number {
  const { names } = readLock(readFileSync(join(ROOT, "Cargo.lock"), "utf8"));
  const kept = readdirSync(join(from, BUILD)).filter((name) => names.has(name));
  if (kept.length === 0) throw new Failure(`${from} holds nothing of crates.io`);
  mkdirSync(into, { recursive: true });
  const paths = join(into, "paths");
  writeFileSync(paths, kept.map((name) => `${BUILD}/${name}\n`).join(""));
  capture(["tar", "--zstd", "-cf", join(into, PACKED), "-C", from, "-T", paths]);
  rmSync(paths);
  writeOutputs({ name: artifact(target) });
  console.error(`${kept.length} packages of crates.io`);
  return 0;
}

function unpack(zip: Uint8Array, digest: string, into: string, names: ReadonlySet<string>): void {
  if (new Bun.CryptoHasher("sha256").update(zip).digest("hex") !== digest) {
    throw new Failure("the bytes are not those GitHub recorded");
  }
  const file = join(into, "deps.zip");
  const packed = join(into, PACKED);
  try {
    writeFileSync(file, zip);
    capture(["unzip", "-q", file, PACKED, "-d", into]);
    const odd = strangers(capture(["tar", "-tf", packed]).split("\n").filter(Boolean), names);
    if (odd.length > 0) throw new Failure(`it holds ${odd.slice(0, 3).join(", ")}`);
    capture(["tar", "-xf", packed, "-C", into]);
  } finally {
    rmSync(file, { force: true });
    rmSync(packed, { force: true });
  }
}

/** The newest package run whose commit is on BLOOD and that left NAME. */
export function find(
  name: string,
  github: Api,
  landed: (sha: string) => string | undefined,
): { run: string; zip: string; digest: string } | undefined {
  const repository = `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}/actions`;
  const query = `${repository}/artifacts?name=${name}&per_page=100`;
  for (const each of list(table(github.json(query))["artifacts"])) {
    const id = String(table(table(each)["workflow_run"])["id"]);
    const run = table(github.json(`${repository}/runs/${id}`));
    const sha = str(run["head_sha"]) ?? "";
    const tree = landed(sha);
    const why = tree === undefined ? "its commit is not on BLOOD" : refusal(run, sha, tree);
    if (why !== undefined) {
      console.error(`run ${id}: ${why}`);
      continue;
    }
    const { id: zip, digest } = pick([each], name, run);
    return { run: id, zip: `${repository}/artifacts/${zip}/zip`, digest };
  }
  return undefined;
}

/** The tree of SHA if BLOOD, as it was fetched last, has that commit. */
export function onBlood(sha: string): string | undefined {
  if (!/^[0-9a-f]{40}$/.test(sha)) return undefined;
  try {
    git(["merge-base", "--is-ancestor", sha, "refs/remotes/origin/BLOOD"], ROOT);
    return git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
  } catch {
    return undefined;
  }
}

/** Put them into TARGET-DIR, which has no build yet. Whatever is missing or in doubt, and all is compiled here. */
export function take(target: string, into: string): number {
  const place = join(into, BUILD);
  if (existsSync(place)) throw new Failure(`${place} is there already`);
  let run = "";
  try {
    mkdirSync(into, { recursive: true });
    const found = find(artifact(target), api, onBlood);
    if (found !== undefined) {
      const zip = captureBytes(["gh", "api", found.zip], { timeoutMs: 180_000 });
      unpack(
        zip,
        found.digest,
        into,
        readLock(readFileSync(join(ROOT, "Cargo.lock"), "utf8")).names,
      );
      run = found.run;
    }
  } catch (error) {
    rmSync(place, { recursive: true, force: true });
    console.error(describe(error));
  }
  console.error(run === "" ? "all of crates.io is compiled here" : `compiled by run ${run}`);
  writeOutputs({ run });
  return 0;
}
