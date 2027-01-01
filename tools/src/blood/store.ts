// Runs the compiler on the server's store (`blood/store`). Its C is SQLite's own release, which `.config/sqlite.json`
// pins: the one that the Rust server is built with.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { compilerPath } from "./desk.ts";
import { sources } from "./sources.ts";

const STORE = join(ROOT, "blood/store");
/** The store from the command line. */
const TOOL = join(STORE, "tool");
function compile(args: readonly string[], cwd = STORE): number {
  const run = Bun.spawnSync([compilerPath(), ...args], {
    cwd,
    stdio: ["inherit", "inherit", "inherit"],
  });
  return run.exitCode ?? 1;
}

/** Answers the status of the compiler, or of the Rust store's tests against this one. */
export function store(args: readonly string[]): number {
  sources();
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
