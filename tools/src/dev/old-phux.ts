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
/** The phux that people have, from and to which the one in Blood goes. */
export const RELEASED_PIN = ".config/released-phux.json";

/** What the release has: its tools are a program of their own. */
const PROGRAMS = ["phux", "phux-mcp"] as const;
type Sums = Readonly<Record<"archive" | (typeof PROGRAMS)[number], string>>;

export interface OldPhux {
  /** A released X.Y.Z, or `next.` and the commit, or `blood.` for one from before next had that name. */
  readonly version: string;
  /** The digests of the release's archive and of the programs in it, by target. */
  readonly archives: Readonly<Record<string, Sums>>;
}

function parseOldPhux(text: string, pin = PIN): OldPhux {
  const root = table(JSON.parse(text));
  const version = str(root["version"]) ?? "";
  if (!/^(\d+\.\d+\.\d+|(next|blood)\.[0-9a-f]{40})$/.test(version))
    throw new Failure(`${pin}: version must be X.Y.Z or next.COMMIT`);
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
  return { version, archives };
}

export function target(platform: string = process.platform, arch: string = process.arch): string {
  const cpu = arch === "arm64" ? "aarch64" : "x86_64";
  return `${cpu}-${platform === "darwin" ? "apple-darwin" : "unknown-linux-gnu"}`;
}

/** Through the API when gh is signed in: its limits are ours and not those of the runner's address. */
function download(tag: string, archive: string, directory: string): void {
  const gh = ["gh", "release", "download", tag, "-R", REPO, "-p", archive];
  if (sh([...gh, "-D", directory, "--clobber"]).code === 0) return;
  const url = `https://github.com/${REPO}/releases/download/${tag}/${archive}`;
  const limits = [
    "--retry",
    "3",
    "--retry-all-errors",
    "--connect-timeout",
    "20",
    "--max-time",
    "600",
  ];
  step(["curl", "-fsSL", ...limits, url, "-o", archive], directory);
}

/** The release that has the build of a commit. */
const channelOf = ({ version }: OldPhux): string | undefined =>
  /^(next|blood)\./.exec(version)?.[1];

export const readPin = (pin: string): OldPhux =>
  parseOldPhux(readFileSync(join(ROOT, pin), "utf8"), pin);

/** The commit of the build that a letter is timed against. Its channel may not drop it. */
export const typingCommit = (pin = readPin(TYPING_PIN)): string =>
  pin.version.replace(/^(next|blood)\./, "");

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
    const label = channelOf(pin) === undefined ? `v${pin.version}` : pin.version;
    const name = `phux-${label}-${host}`;
    const archive = `${name}.tar.gz`;
    status("info", `downloading ${archive}`);
    download(channelOf(pin) ?? label, archive, stage);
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
