// The archives of phux and its app that a landing publishes without building them again: those of a candidate, an
// earlier run of blood.yml on the very same commit. Whatever is missing or in doubt, and the landing builds.
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { capture, captureBytes } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { assetName, serverAssetName, TARGETS } from "../release/manifest.ts";
import { PARTIAL } from "./lanes.ts";
import { counts } from "./proof.ts";

/** What .github/actions/blood-built leaves for the Mac, and only there. */
export const TAKEN = "built-aarch64-apple-darwin";
/** phux, and its desktop app. */
export type Product = "cli" | "desk";
const isMac = (target: string): boolean => target.endsWith("-apple-darwin");
/** Where a target's files go. A Mac takes both products from one place, as it has to sign them. */
export const folderOf = (product: Product, target: string): string =>
  isMac(target) ? "mac" : `${product}-${target}`;

/** The files of one target's artifact. Only the Mac has a server app. */
export function filesOf(product: Product, target: string, sha: string): string[] {
  const phux = assetName("blood", sha, target);
  const names = product === "cli" ? [phux] : [phux.replace("phux-", "phux-desktop-")];
  if (product === "cli" && isMac(target)) names.push(serverAssetName("blood", sha));
  return names.flatMap((name) => [name, `${name}.sha256`]).toSorted();
}

/** Why RUN must not say what a publish of SHA consists of, or nothing. */
export function refusal(run: Table, sha: string, tree: string): string | undefined {
  if (!counts(run, tree))
    return "it is not a green run of blood.yml on a branch of this repository";
  if (run["head_sha"] !== sha) return "it is of another commit";
  if (run["status"] !== "completed") return "it is not over";
  if (str(run["display_title"])?.startsWith(PARTIAL) !== false) return "somebody chose its jobs";
  return undefined;
}

export interface Artifact {
  readonly id: number;
  /** As GitHub recorded it when the artifact came in. */
  readonly digest: string;
}

/** The artifact NAME, among all that GitHub lists for RUN. After a rerun of one job the others' files stay valid:
 * a job that runs again puts its own in the place of the old ones, or the run is not green. One that is skipped the
 * second time leaves the old ones, of the same commit, and the landing tries the app itself. */
export function pick(artifacts: readonly unknown[], name: string, run: Table): Artifact {
  const [found, ...more] = artifacts.map(table).filter((each) => each["name"] === name);
  if (found === undefined || more.length > 0) throw new Failure(`not exactly one ${name}`);
  const [began, made] = [run["created_at"], found["created_at"]].map((at) =>
    Date.parse(str(at) ?? ""),
  );
  // Also when one of them is no time.
  if (!(Number(made) >= Number(began))) throw new Failure(`${name} is older than its run`);
  if (found["expired"] !== false) throw new Failure(`${name} is gone`);
  const from = table(found["workflow_run"]);
  if (from["id"] !== run["id"] || from["head_sha"] !== run["head_sha"]) {
    throw new Failure(`${name} is of another run`);
  }
  const digest = /^sha256:([0-9a-f]{64})$/.exec(str(found["digest"]) ?? "")?.[1];
  const id = found["id"];
  if (digest === undefined || typeof id !== "number") throw new Failure(`${name} has no digest`);
  return { id, digest };
}

const sha256 = (bytes: Uint8Array): string =>
  new Bun.CryptoHasher("sha256").update(bytes).digest("hex");

/** Unpack ZIP into the folder INTO if it has the DIGEST and exactly these FILES, each with its own sum. */
export function unpack(
  zip: Uint8Array,
  digest: string,
  files: readonly string[],
  into: string,
): void {
  if (sha256(zip) !== digest) throw new Failure("the bytes are not those GitHub recorded");
  const work = mkdtempSync(join(tmpdir(), "phux-built."));
  try {
    const archive = join(work, "artifact.zip");
    writeFileSync(archive, zip);
    const names = capture(["unzip", "-Z1", archive]).split("\n").filter(Boolean).toSorted();
    if (names.join("\n") !== files.join("\n")) throw new Failure(`it holds ${names.join(", ")}`);
    mkdirSync(into, { recursive: true });
    capture(["unzip", "-q", archive, "-d", into]);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  for (const name of files.filter((each) => !each.endsWith(".sha256"))) {
    const said = readFileSync(join(into, `${name}.sha256`), "utf8").trim();
    if (said !== `${sha256(readFileSync(join(into, name)))}  ${name}`) {
      throw new Failure(`${name} is not the file that was built`);
    }
  }
}

/** For all downloads together, in ms. It takes half a minute, and the landing waits. */
const PATIENCE = 240_000;

/** Put each target's files of a run on SHA into a folder below INTO, and say which run it was. */
export function find(
  sha: string,
  tree: string,
  products: readonly Product[],
  into: string,
  github: Api,
): string {
  const repository = `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}/actions`;
  const runs = github.json(`${repository}/workflows/blood.yml/runs?head_sha=${sha}&per_page=50`);
  for (const each of list(table(runs)["workflow_runs"])) {
    const run = table(each);
    const id = String(run["id"]);
    const why = refusal(run, sha, tree);
    if (why !== undefined) {
      console.error(`run ${id}: ${why}`);
      continue;
    }
    try {
      const query = `${repository}/runs/${id}/artifacts?per_page=100`;
      const all = list(table(github.json(query))["artifacts"]);
      // The channel's notes name the run that compiled, which is another one then.
      if (all.some((one) => table(one)["name"] === TAKEN)) throw new Failure("it took them itself");
      for (const target of TARGETS) {
        for (const product of products) {
          const { id: zip, digest } = pick(all, `${product}-${target}`, run);
          const bytes = github.bytes(`${repository}/artifacts/${zip}/zip`);
          const files = filesOf(product, target, sha);
          unpack(bytes, digest, files, join(into, folderOf(product, target)));
        }
      }
      return id;
    } catch (error) {
      console.error(`run ${id}: ${describe(error)}`);
      for (const left of readdirSync(into)) rmSync(join(into, left), { recursive: true });
    }
  }
  return "";
}

/** INTO is a new folder. */
export function built(sha: string, into: string, products: readonly Product[]): number {
  let run = "";
  try {
    mkdirSync(into);
    const end = Date.now() + PATIENCE;
    const bytes = (path: string): Uint8Array =>
      captureBytes(["gh", "api", path], { timeoutMs: Math.max(1, end - Date.now()) });
    const tree = git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
    run = find(sha, tree, products, into, { ...api, bytes });
  } catch (error) {
    console.error(describe(error));
  }
  console.error(run === "" ? "all is built here" : `built by run ${run}`);
  writeOutputs({ run });
  return 0;
}
