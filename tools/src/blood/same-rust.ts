// The phux of an earlier commit on BLOOD that was made of the same Rust and the same engine. It becomes this
// commit's when the terminal client and the build's name in it are replaced, and nothing is compiled.
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api } from "../lib/github.ts";
import { capture, captureBytes } from "../lib/process.ts";
import { nameBuild } from "../release/build-name.ts";
import { put } from "./carried.ts";
import { find, onBlood, toolchain } from "./deps.ts";

/**
 * What cargo does not see. All else counts, so that a new folder makes a build too many and never one too few.
 * The engine is of blood/ and tools/, and counts by the name of its folder, which is made of what it was built from.
 */
const APART = /^(?:\.beads|\.github|blood|clients|packaging\/blood-desktop|tools)\//;

/** TREE is `git ls-tree -r` of a commit. */
export function keyOf(tree: string, others: readonly string[]): string {
  const counts = tree.split("\n").filter((line) => !APART.test(line.split("\t")[1] ?? ""));
  return new Bun.CryptoHasher("sha256")
    .update(JSON.stringify([counts, others]))
    .digest("hex")
    .slice(0, 32);
}

function artifact(target: string): string {
  const engine = basename(process.env["GHOSTTY_DIR"] ?? "");
  if (!engine.startsWith("engine-")) throw new Failure(`GHOSTTY_DIR names no engine: ${engine}`);
  const key = keyOf(git(["ls-tree", "-r", "HEAD"]), [target, engine, ...toolchain()]);
  return `phux-${target}-${key}`;
}

/** What a run has to call the phux that it compiled. */
export function keep(target: string): number {
  writeOutputs({ name: artifact(target) });
  return 0;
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

/** Make PHUX of an earlier one with CLIENT in it. Whatever is missing or in doubt, and it is compiled. */
export function take(target: string, phux: string, client: string): number {
  if (existsSync(phux)) throw new Failure(`${phux} is there already`);
  const next = `${phux}.same`;
  let run = "";
  try {
    const found = find(artifact(target), api, onBlood);
    if (found !== undefined) {
      fetched(found.zip, found.digest, next);
      put(next, client);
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
