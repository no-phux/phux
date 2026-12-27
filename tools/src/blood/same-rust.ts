// The phux of an earlier commit on BLOOD that was made of the same Rust and the same engine. It becomes this
// commit's when the terminal client, the page of `phux web` and the build's name in it are replaced, and nothing is compiled.
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { capture, captureBytes } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { engineName } from "../dev/blood.ts";
import { nameBuild } from "../release/build-name.ts";
import { pick, refusal } from "./built.ts";
import { put } from "./carried.ts";

/**
 * What cargo does not see. All else counts, so that a new folder makes a build too many and never one too few.
 * Of .github/, what builds phux counts: a flag may be set there.
 * The engine is of blood/ and tools/. It counts by its name, which is made of its sources, and by what builds it.
 */
const APART =
  /^(?:\.beads|\.github(?!\/actions\/|\/workflows\/build-cli\.yml$)|blood|clients|packaging\/blood-desktop|tools)\//;

const ENGINE_BUILD = "tools/src/dev/blood.ts";

/** TREE is `git ls-tree -r` of a commit. */
export function keyOf(tree: string, others: readonly string[]): string {
  const counts = tree.split("\n").filter((line) => !APART.test(line.split("\t")[1] ?? ""));
  return new Bun.CryptoHasher("sha256")
    .update(JSON.stringify([counts, others]))
    .digest("hex")
    .slice(0, 32);
}

/** FILE of tools/ and all of ours that it imports. */
export function withImports(file: string, seen = new Set<string>()): string[] {
  if (seen.has(file)) return [];
  seen.add(file);
  const read = new Bun.Transpiler({ loader: "ts" }).scanImports(readFileSync(join(ROOT, file)));
  for (const { path } of read) {
    if (path.startsWith(".")) withImports(join(dirname(file), path), seen);
  }
  return [...seen].toSorted();
}

/** What compiles here: each says its version. */
function toolchain(): string[] {
  const tools = [
    ["rustc", "-vV"],
    ["cc", "--version"],
    ["uname", "-sm"],
  ];
  if (process.platform === "darwin") tools.push(["xcrun", "--show-sdk-version"]);
  return tools.map((tool) => capture(tool));
}

function artifact(target: string): string {
  const made = withImports(ENGINE_BUILD).map((file) => git(["rev-parse", `HEAD:${file}`]));
  const engine = [engineName(ROOT, undefined), ...made];
  const key = keyOf(git(["ls-tree", "-r", "HEAD"]), [target, ...engine, ...toolchain()]);
  return `phux-${target}-${key}`;
}

/** What a run has to call the phux that it compiled. */
export function keep(target: string): number {
  writeOutputs({ name: artifact(target) });
  return 0;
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
function onBlood(sha: string): string | undefined {
  if (!/^[0-9a-f]{40}$/.test(sha)) return undefined;
  try {
    git(["merge-base", "--is-ancestor", sha, "refs/remotes/origin/BLOOD"], ROOT);
    return git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
  } catch {
    return undefined;
  }
}

function fetched(zip: string, digest: string, into: string): void {
  const bytes = captureBytes(["gh", "api", zip], { timeoutMs: 180_000 });
  if (new Bun.CryptoHasher("sha256").update(bytes).digest("hex") !== digest) {
    throw new Failure("the bytes are not those GitHub recorded");
  }
  const work = mkdtempSync(join(tmpdir(), "phux-same."));
  try {
    const archive = join(work, "phux.zip");
    writeFileSync(archive, bytes);
    capture(["unzip", "-q", archive, "phux", "-d", work]);
    mkdirSync(dirname(into), { recursive: true });
    copyFileSync(join(work, "phux"), into);
    // An artifact does not keep it.
    chmodSync(into, 0o755);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** What of blood/ is in PHUX and changes without the Rust: each is replaced, or this fails. */
export function renew(phux: string, client: string, page: string): void {
  put("client", phux, client);
  put("page", phux, page);
}

/** Make PHUX of an earlier one with CLIENT and PAGE in it. Whatever is missing or in doubt, and it is compiled. */
export function take(target: string, phux: string, client: string, page: string): number {
  if (existsSync(phux)) throw new Failure(`${phux} is there already`);
  const next = `${phux}.same`;
  let run = "";
  try {
    const blood = "+refs/heads/BLOOD:refs/remotes/origin/BLOOD";
    git(["fetch", "-q", "--no-tags", "--depth=513", "origin", blood]);
    const found = find(artifact(target), api, onBlood);
    if (found !== undefined) {
      fetched(found.zip, found.digest, next);
      renew(next, client, page);
      nameBuild(next, "blood", "HEAD");
      renameSync(next, phux);
      run = found.run;
    }
  } catch (error) {
    console.error(describe(error));
  } finally {
    rmSync(next, { force: true });
  }
  console.error(
    run === "" ? "phux is compiled here" : `phux is of run ${run}, which had the same Rust`,
  );
  writeOutputs({ run });
  return 0;
}
