// Runs the compiler on the server's store (`blood/store`). Its C is SQLite's own release, which `.config/sqlite.json`
// pins: the one that the Rust server is built with.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from "node:fs";
import { basename, join } from "node:path";
import { step, sha256 } from "../dev/blood.ts";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { cacheDirectory, compilerPath } from "./desk.ts";

const STORE = join(ROOT, "blood/store");
const VENDOR = join(STORE, "vendor");
/** The store from the command line. */
const TOOL = join(STORE, "tool");
const PIN = ".config/sqlite.json";

export interface SqlitePin {
  readonly url: string;
  readonly sha256: string;
}

export function parseSqlitePin(text: string): SqlitePin {
  const root = table(JSON.parse(text));
  const url = str(root["url"]) ?? "";
  const digest = str(root["sha256"]) ?? "";
  if (!/^https:\/\/sqlite\.org\/\d{4}\/sqlite-amalgamation-\d+\.zip$/.test(url))
    throw new Failure(`${PIN}: url must be a release of sqlite.org`);
  if (!/^[0-9a-f]{64}$/.test(digest)) throw new Failure(`${PIN}: sha256 must be a whole checksum`);
  return { url, sha256: digest };
}

/** Puts SQLite where the package takes it from, unless this one is there. */
export function sqlite(): void {
  const pin = parseSqlitePin(readFileSync(join(ROOT, PIN), "utf8"));
  const name = basename(pin.url, ".zip");
  const kept = join(cacheDirectory(), name);
  if (!existsSync(kept)) fetchSqlite(pin, name, kept);
  mkdirSync(VENDOR, { recursive: true });
  step(["rsync", "-a", "--checksum", "--delete", `${kept}/`, `${VENDOR}/`], ROOT);
}

function fetchSqlite({ url, sha256: digest }: SqlitePin, name: string, kept: string): void {
  status("info", `fetching ${name}`);
  mkdirSync(cacheDirectory(), { recursive: true });
  const stage = mkdtempSync(`${kept}.`);
  try {
    const archive = join(stage, "sqlite.zip");
    step(["curl", "-fsSL", "--retry", "3", "--connect-timeout", "20", url, "-o", archive], stage);
    if (sha256(archive) !== digest) throw new Failure(`${url}: checksum mismatch`);
    step(["unzip", "-q", archive, "-d", "out"], stage);
    renameSync(join(stage, "out", name), kept);
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}

function compile(args: readonly string[], cwd = STORE): number {
  const run = Bun.spawnSync([compilerPath(), ...args], {
    cwd,
    stdio: ["inherit", "inherit", "inherit"],
  });
  return run.exitCode ?? 1;
}

/** Answers the status of the compiler, or of the Rust store's tests against this one. */
export function store(args: readonly string[]): number {
  sqlite();
  if (args[0] !== "prove") return compile(args);
  const program = join(ROOT, "target/blood/store");
  mkdirSync(join(ROOT, "target/blood"), { recursive: true });
  const built = compile(["build", "stored.main", "--release", "-o", program], TOOL);
  if (built !== 0) return built;
  const only = ["--run-ignored", "only", "-E", "test(blood::)"];
  const tests = ["cargo", "nextest", "run", "-p", "phux-server", "--test", "store2", ...only];
  const run = Bun.spawnSync([...tests, ...args.slice(1)], {
    cwd: ROOT,
    env: { ...process.env, STORE2_BLOOD: program },
    stdio: ["inherit", "inherit", "inherit"],
  });
  return run.exitCode ?? 1;
}
