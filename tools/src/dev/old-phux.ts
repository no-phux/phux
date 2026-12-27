// The released phux 1.x that the tests of the iPhone app's 1.x client start: this tree has no 1.x
// server any more. crates/phux-old-server looks for it at the same place. And the build of the blood
// channel that a typed letter is timed against.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { sha256, step } from "./blood.ts";
import { sh } from "./shell.ts";

const REPO = "no-phux/phux";
export const PIN = ".config/old-phux.json";
export const TYPING_PIN = ".config/typing-phux.json";

/** What the release has: its tools are a program of their own. */
const PROGRAMS = ["phux", "phux-mcp"] as const;
type Sums = Readonly<Record<"archive" | (typeof PROGRAMS)[number], string>>;

export interface OldPhux {
  /** A released X.Y.Z, or `blood.` and the commit. */
  readonly version: string;
  /** The run on GitHub that built it. The channel itself keeps only its last two builds. */
  readonly run?: number;
  /** The digests of the release's archive and of the programs in it, by target. */
  readonly archives: Readonly<Record<string, Sums>>;
}

export function parseOldPhux(text: string, pin = PIN): OldPhux {
  const root = table(JSON.parse(text));
  const version = str(root["version"]) ?? "";
  const run = typeof root["run"] === "number" ? root["run"] : undefined;
  const good = run === undefined ? /^\d+\.\d+\.\d+$/ : /^blood\.[0-9a-f]{40}$/;
  if (!good.test(version))
    throw new Failure(`${pin}: version must be X.Y.Z, or blood.COMMIT with its run`);
  const archives: Record<string, Sums> = {};
  for (const [target, sums] of Object.entries(table(root["archives"]))) {
    const digest = (name: string): string => {
      const sum = str(table(sums)[name]) ?? "";
      if (!/^[0-9a-f]{64}$/.test(sum)) throw new Failure(`${pin}: bad digest for ${target}`);
      return sum;
    };
    archives[target] = {
      archive: digest("archive"),
      phux: digest("phux"),
      "phux-mcp": digest("phux-mcp"),
    };
  }
  return { version, archives, ...(run === undefined ? {} : { run }) };
}

export function target(platform: string = process.platform, arch: string = process.arch): string {
  const cpu = arch === "arm64" ? "aarch64" : "x86_64";
  return `${cpu}-${platform === "darwin" ? "apple-darwin" : "unknown-linux-gnu"}`;
}

/** Through the API when gh is signed in: its limits are ours and not those of the runner's address. */
function download(
  { version, run }: OldPhux,
  archive: string,
  host: string,
  directory: string,
): void {
  if (run !== undefined) {
    const from = ["gh", "run", "download", String(run), "-R", REPO, "-n", `cli-${host}`];
    step([...from, "-D", directory], directory);
    return;
  }
  const gh = ["gh", "release", "download", `v${version}`, "-R", REPO, "-p", archive];
  if (sh([...gh, "-D", directory, "--clobber"]).code === 0) return;
  const url = `https://github.com/${REPO}/releases/download/v${version}/${archive}`;
  const limits = ["--retry", "3", "--connect-timeout", "20", "--max-time", "600"];
  step(["curl", "-fsSL", ...limits, url, "-o", archive], directory);
}

export const readPin = (pin: string): OldPhux =>
  parseOldPhux(readFileSync(join(ROOT, pin), "utf8"), pin);

/** Gets the pinned program once, and says where it is. Several jobs may do so at a time. */
export function oldPhux(
  pin = readPin(PIN),
  cache = process.env["XDG_CACHE_HOME"] || join(homedir(), ".cache"),
  host = target(),
): string {
  const sums = pin.archives[host];
  if (sums === undefined) throw new Failure(`phux ${pin.version} was not released for ${host}`);
  const old = join(cache, "phux/old");
  const dest = join(old, `${pin.version}-${host}`);
  const program = join(dest, "phux");
  const missing = PROGRAMS.filter((name) => {
    const there = join(dest, name);
    if (!existsSync(there)) return true;
    if (sha256(there) === sums[name]) return false;
    throw new Failure(`${there} is not the pinned one; remove ${dest} and run this again`);
  });
  if (missing.length === 0) return program;
  mkdirSync(dest, { recursive: true });
  const stage = mkdtempSync(join(old, ".download."));
  try {
    const name = `phux-${pin.run === undefined ? "v" : ""}${pin.version}-${host}`;
    const archive = `${name}.tar.gz`;
    status("info", `downloading ${archive}`);
    download(pin, archive, host, stage);
    if (sha256(join(stage, archive)) !== sums.archive)
      throw new Failure(`${archive}: checksum mismatch`);
    step(["tar", "-xzf", archive, ...missing.map((file) => `${name}/${file}`)], stage);
    for (const file of missing) {
      const unpacked = join(stage, name, file);
      if (sha256(unpacked) !== sums[file])
        throw new Failure(`the ${file} in ${archive} is not the pinned one`);
      renameSync(unpacked, join(dest, file));
    }
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  return program;
}
