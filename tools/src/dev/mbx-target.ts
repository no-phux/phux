// Heal a worktree `target` symlink after mbx garbage-collects its cache
// directory. Cargo then fails with "Not a directory" (os error 20) until the
// destination exists again. Only an mbx-managed path is recreated; any other
// symlink is left alone.
import { existsSync, lstatSync, mkdirSync, readlinkSync } from "node:fs";
import { resolve } from "node:path";

/** A root claim also covers recipes that change into standalone Cargo workspaces. */
export function healMbxTarget(root: string): boolean {
  let ok = true;
  for (const dir of [".", "clients/phux-web", "clients/rune", "plugins/nvim"]) {
    if (!healTarget(resolve(root, dir))) ok = false;
  }
  return ok;
}

function healTarget(root: string): boolean {
  const link = `${root}/target`;
  let dest: string;
  try {
    if (!lstatSync(link).isSymbolicLink()) return true;
    dest = resolve(root, readlinkSync(link));
  } catch {
    return true;
  }
  if (existsSync(dest)) return true;
  if (!/\/mbx\/targets\//.test(dest)) return true;
  try {
    mkdirSync(dest, { recursive: true });
    return true;
  } catch {
    return false;
  }
}
