// The Blood terminal client (blood/client) as a release of the `blood` channel carries it.
import { chmodSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { compiler, jobs, oldest, step } from "./blood.ts";

/**
 * Builds the client for the oldest systems phux supports and writes it to FILE. The compiler is found
 * or built under DIRECTORY, as for the engine.
 */
export function bloodClient(directory: string, file: string, root = ROOT): number {
  const blood = join(compiler(resolve(directory)), "blood");
  const source = join(root, "blood/client");
  const dest = resolve(file);
  mkdirSync(dirname(dest), { recursive: true });
  // Packed relocations need the loader of glibc 2.36.
  const env = { ...oldest(undefined), ...jobs(), BLOOD_NO_RELR: "1" };
  const build = [blood, "build", "bphux.main", "--release"];
  status("info", "building phux's Blood terminal client");
  step([blood, "pkg", "fetch"], source, env);
  if (process.platform === "linux") {
    // The program has the C library's start code too, so the check reads the client's own.
    const stage = mkdtempSync(join(tmpdir(), "phux-blood-client."));
    try {
      const archive = join(stage, "client.a");
      step([...build, "--emit", "staticlib", "-o", archive], source, env);
      step(["sh", join(root, "packaging/check-engine-baseline.sh"), archive], root);
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
  }
  // A crash names its functions with the symbols. What a debugger needs besides is four times the program.
  step([...build, "--symbols", "-o", dest], source, env);
  step(["strip", "-S", dest], root);
  chmodSync(dest, 0o755);
  step([dest, "--version"], root);
  return 0;
}
