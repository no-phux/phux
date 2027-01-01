// What this computer keeps of builds that take long, each in a folder named after all that it was made of. They are
// for a developer's own phux: nothing that is published is made of them.
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
  utimesSync,
} from "node:fs";
import { join } from "node:path";

/** So many of a kind stay: the branches that somebody goes back and forth between. */
const MOST = 4;
/** One that is younger may be in the hands of another worktree, which has only read its name so far. */
const YOUNG_MS = 60 * 60 * 1000;

/** The FILE in the folder NAME of ALL, or nothing. One that is asked for stays longer. */
export function look(all: string, name: string, file: string): string | undefined {
  const path = join(all, name, file);
  if (!existsSync(path)) return undefined;
  const now = new Date();
  utimesSync(join(all, name), now, now);
  return path;
}

/** Takes away all but the last MOST of ALL. */
export function prune(all: string, now = Date.now()): void {
  const age = (name: string): number =>
    now - (statSync(join(all, name), { throwIfNoEntry: false })?.mtimeMs ?? 0);
  const folders = readdirSync(all).map((name) => ({ name, age: age(name) }));
  for (const { name, age: old } of folders.toSorted((a, b) => a.age - b.age).slice(MOST))
    if (old > YOUNG_MS) rmSync(join(all, name), { recursive: true, force: true });
}

/** The FILE of the folder NAME, which MAKE writes when it is not there, or says that it can't. Nobody finds half of one. */
export function keep(
  all: string,
  name: string,
  file: string,
  make: (path: string) => boolean,
): string | undefined {
  const there = look(all, name, file);
  if (there !== undefined) return there;
  mkdirSync(all, { recursive: true });
  const stage = mkdtempSync(join(all, ".new-"));
  try {
    if (!make(join(stage, file))) return undefined;
    try {
      renameSync(stage, join(all, name));
    } catch (error) {
      // Another worktree has made the same meanwhile.
      if (!existsSync(join(all, name, file))) throw error;
    }
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  prune(all);
  return join(all, name, file);
}
