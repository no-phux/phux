import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "./command.ts";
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

/** Whether OLDER is in the history of SHA. */
export function isAncestor(older: string, sha: string, cwd: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", older, sha], cwd);
    return true;
  } catch {
    return false;
  }
}

/**
 * Whether a build of OLDER came before SHA. phux 2.0 was made on BLOOD and is on main in other commits, so a build
 * of BLOOD that people still have comes before each of main's.
 */
export function isEarlier(older: string, sha: string, cwd = ROOT): boolean {
  if (isAncestor(older, sha, cwd)) return true;
  const blood = "refs/remotes/origin/BLOOD";
  return isAncestor(older, blood, cwd) && !isAncestor(sha, blood, cwd);
}

/** Whether PREVIOUS comes after SHA and has it in it. Fails when neither comes after the other. */
export function overtaken(previous: string, sha: string, cwd = process.cwd()): boolean {
  if (previous === "" || previous === sha) return false;
  if (isEarlier(previous, sha, cwd)) return false;
  if (isAncestor(sha, previous, cwd)) return true;
  throw new Failure(`${previous} is not older than ${sha}`);
}
