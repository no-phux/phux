import { readFileSync } from "node:fs";
import { join } from "node:path";
import { capture, captureBytes } from "./process.ts";
import { ROOT } from "./repo.ts";

export function git(args: string[], cwd = ROOT): string {
  return capture(["git", ...args], { cwd });
}

/** A file's text at a revision, or undefined when absent or not UTF-8. */
export function show(rev: string, path: string, cwd = ROOT): string | undefined {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(
      captureBytes(["git", "show", `${rev}:${path}`], { cwd }),
    );
  } catch {
    return undefined;
  }
}

/** Every path git tracks in the checkout at `cwd`. */
export function trackedPaths(cwd = ROOT): string[] {
  return git(["ls-files", "-z"], cwd).split("\0").filter(Boolean);
}

/** Every tracked text file's contents by path; binary files are left out. */
export function trackedText(cwd = ROOT): Record<string, string> {
  const files: Record<string, string> = {};
  for (const path of trackedPaths(cwd)) {
    let bytes: Buffer;
    try {
      bytes = readFileSync(join(cwd, path));
    } catch {
      continue; // a submodule or a path deleted in the working tree
    }
    if (!bytes.includes(0)) files[path] = bytes.toString("utf8");
  }
  return files;
}
