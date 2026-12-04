// Heal a worktree `target` symlink after mbx garbage-collects its cache
// directory. Cargo then fails with "Not a directory" (os error 20) until the
// destination exists again. Only an mbx-managed path is recreated; any other
// symlink is left alone.
import { existsSync, lstatSync, mkdirSync, readlinkSync } from "node:fs";
import { resolve } from "node:path";

/** Recreate `root/target`'s missing mbx destination; false when that fails. */
export function healMbxTarget(root: string): boolean {
  const link = `${root}/target`;
  let dest: string;
  try {
    if (!lstatSync(link).isSymbolicLink()) return true;
    dest = readlinkSync(link);
  } catch {
    return true;
  }
  // A relative link names a path from the link's own directory.
  if (dest === "" || existsSync(resolve(root, dest))) return true;
  if (!/\/mbx\/targets\//.test(dest)) return true;
  try {
    mkdirSync(resolve(root, dest), { recursive: true });
    return true;
  } catch {
    return false;
  }
}
