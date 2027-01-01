// phux's programs in Blood as a release has them: the terminal client (blood/tui) that the phux in Rust carries, and
// the whole of phux (blood/cli), which carries the edge.
import { chmodSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { sources } from "../blood/sources.ts";
import { compiler, jobs, oldest, step } from "./blood.ts";

interface Program {
  readonly folder: string;
  readonly entry: string;
  readonly called: string;
}

/** Builds the terminal client, as `release` does. */
export const bloodClient = (directory: string, file: string): number =>
  release(
    { folder: "blood/tui", entry: "tui.main", called: "Blood terminal client" },
    directory,
    file,
  );

/** Builds phux itself, as `release` does. Its place for the edge is empty. */
export function bloodPhux(directory: string, file: string): number {
  sources();
  return release(
    { folder: "blood/cli", entry: "phux.main", called: "program in Blood" },
    directory,
    file,
  );
}

/**
 * Builds PROGRAM for the oldest systems phux supports and writes it to FILE. The compiler is found
 * or built under DIRECTORY, as for the engine.
 */
function release(program: Program, directory: string, file: string, root = ROOT): number {
  const blood = join(compiler(resolve(directory)), "blood");
  const source = join(root, program.folder);
  const dest = resolve(file);
  mkdirSync(dirname(dest), { recursive: true });
  // Packed relocations need the loader of glibc 2.36.
  const env = { ...oldest(undefined), ...jobs(), BLOOD_NO_RELR: "1" };
  const build = [blood, "build", program.entry, "--release"];
  status("info", `building phux's ${program.called}`);
  step([blood, "pkg", "fetch"], source, env);
  // A crash names its functions with the symbols. What a debugger needs besides is four times the program.
  step([...build, "--symbols", "-o", dest], source, env);
  step(["strip", "-S", dest], root);
  chmodSync(dest, 0o755);
  if (process.platform === "linux")
    step(["sh", join(root, "packaging/check-engine-baseline.sh"), dest], root);
  step([dest, "--version"], root);
  return 0;
}
