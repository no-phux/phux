// The released phux 1.x that the tests of the iPhone app's 1.x client start: this tree has no 1.x
// server any more. crates/phux-old-server looks for it at the same place.
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { place, sha256, step } from "./blood.ts";
import { sh } from "./shell.ts";

const REPO = "no-phux/phux";
export const PIN = ".config/old-phux.json";

export interface OldPhux {
  readonly version: string;
  /** The digests of the release's archive and of the program in it, by target. */
  readonly archives: Readonly<Record<string, { archive: string; phux: string }>>;
}

export function parseOldPhux(text: string): OldPhux {
  const root = table(JSON.parse(text));
  const version = str(root["version"]) ?? "";
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Failure(`${PIN}: version must be X.Y.Z`);
  const archives: Record<string, { archive: string; phux: string }> = {};
  for (const [target, sums] of Object.entries(table(root["archives"]))) {
    const [archive, phux] = ["archive", "phux"].map((name) => str(table(sums)[name]) ?? "");
    for (const sum of [archive, phux]) {
      if (!/^[0-9a-f]{64}$/.test(sum ?? "")) throw new Failure(`${PIN}: bad digest for ${target}`);
    }
    archives[target] = { archive: archive ?? "", phux: phux ?? "" };
  }
  return { version, archives };
}

export function target(platform: string = process.platform, arch: string = process.arch): string {
  const cpu = arch === "arm64" ? "aarch64" : "x86_64";
  return `${cpu}-${platform === "darwin" ? "apple-darwin" : "unknown-linux-gnu"}`;
}

/** Through the API when gh is signed in: its limits are ours and not those of the runner's address. */
function download(version: string, archive: string, directory: string): void {
  const gh = ["gh", "release", "download", `v${version}`, "-R", REPO, "-p", archive];
  if (sh([...gh, "-D", directory, "--clobber"]).code === 0) return;
  const url = `https://github.com/${REPO}/releases/download/v${version}/${archive}`;
  const limits = ["--retry", "3", "--connect-timeout", "20", "--max-time", "600"];
  step(["curl", "-fsSL", ...limits, url, "-o", archive], directory);
}

/** Gets the pinned program once, and says where it is. Several jobs may do so at a time. */
export function oldPhux(
  pin = parseOldPhux(readFileSync(join(ROOT, PIN), "utf8")),
  cache = process.env["XDG_CACHE_HOME"] || join(homedir(), ".cache"),
  host = target(),
): string {
  const sums = pin.archives[host];
  if (sums === undefined) throw new Failure(`phux ${pin.version} was not released for ${host}`);
  const old = join(cache, "phux/old");
  const dest = join(old, `${pin.version}-${host}`);
  const program = join(dest, "phux");
  if (existsSync(program)) {
    if (sha256(program) === sums.phux) return program;
    throw new Failure(`${program} is not the pinned phux; remove ${dest} and run this again`);
  }
  mkdirSync(old, { recursive: true });
  const stage = mkdtempSync(join(old, ".download."));
  try {
    const name = `phux-v${pin.version}-${host}`;
    const archive = `${name}.tar.gz`;
    status("info", `downloading ${archive}`);
    download(pin.version, archive, stage);
    if (sha256(join(stage, archive)) !== sums.archive)
      throw new Failure(`${archive}: checksum mismatch`);
    step(["tar", "-xzf", archive, `${name}/phux`], stage);
    const ready = join(stage, "ready");
    mkdirSync(ready);
    copyFileSync(join(stage, name, "phux"), join(ready, "phux"));
    if (sha256(join(ready, "phux")) !== sums.phux)
      throw new Failure(`the phux in ${archive} is not the pinned one`);
    place(ready, dest, "phux");
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  return program;
}
