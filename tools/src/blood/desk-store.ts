// Keeps the compiler's stores of a worktree small. Blood never drops an object there, and `blood cache
// prune` also empties the store that all checkouts share.
import { existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const MOST = 800e6;
const KEEP = 400e6;

interface Kept {
  readonly path: string;
  readonly bytes: number;
  readonly written: number;
}

/** Which to drop so that the newest `keep` bytes stay; none while there are no more than `most`. */
export function outdated(files: readonly Kept[], most = MOST, keep = KEEP): string[] {
  if (files.reduce((sum, file) => sum + file.bytes, 0) <= most) return [];
  let kept = 0;
  const newest = files.toSorted((a, b) => b.written - a.written);
  return newest.filter((file) => (kept += file.bytes) > keep).map((file) => file.path);
}

/** To be called while nothing builds in the worktree. What is dropped and still needed is made again. */
export function trimStore(store: string, commit: string): void {
  if (!existsSync(store)) return;
  const mark = join(store, "pin");
  // Another compiler can use nothing of it.
  if (existsSync(mark) && readFileSync(mark, "utf8") !== commit)
    rmSync(join(store, "store-main"), { recursive: true, force: true });
  writeFileSync(mark, commit);
  const objects = join(store, "store-main/k2-objects");
  if (!existsSync(objects)) return;
  const files = readdirSync(objects, { recursive: true, encoding: "utf8" }).flatMap((name) => {
    const path = join(objects, name);
    const stat = statSync(path, { throwIfNoEntry: false });
    return stat?.isFile() ? [{ path, bytes: stat.size, written: stat.mtimeMs }] : [];
  });
  for (const path of outdated(files)) rmSync(path, { force: true });
}
