// phux's changes to Blood's packages, for the desktop app: blood/desktop/patches/NNNN-name.patch.
import { readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { sh } from "../dev/shell.ts";

/** The patches in DIRECTORY in the order of their numbers. */
export function patchFiles(directory: string): string[] {
  const names = readdirSync(directory).filter((name) => name.endsWith(".patch"));
  const wrong = names.find((name) => !/^\d{4}-[A-Za-z0-9-]+\.patch$/.test(name));
  if (wrong !== undefined) throw new Failure(`${wrong}: name it NNNN-name.patch`);
  const numbers = names.map((name) => name.slice(0, 4));
  if (new Set(numbers).size !== numbers.length)
    throw new Failure(`${directory}: two patches have the same number`);
  return names.toSorted().map((name) => join(directory, name));
}

/**
 * Applies each patch to the tree at SOURCE, or fails with the names of those that do not fit. One can
 * fail only because an earlier one did. What a patch changes in files that match LEFT_OUT, such as Blood's tests, is not in the tree.
 */
export function applyPatches(
  source: string,
  patches: readonly string[],
  leftOut: readonly string[] = [],
): void {
  // SOURCE may lie inside phux's repository. git would then skip, in silence, what is not under it.
  const env = { ...process.env, GIT_CEILING_DIRECTORIES: dirname(resolve(source)) };
  const exclude = leftOut.map((pattern) => `--exclude=${pattern}`);
  const failed: string[] = [];
  for (const patch of patches) {
    const ran = sh(["git", "apply", "--whitespace=nowarn", ...exclude, patch], {
      cwd: source,
      env,
    });
    if (ran.code === 0) continue;
    const name = patch.slice(patch.lastIndexOf("/") + 1);
    failed.push(`${name} does not apply to Blood's commit:\n${ran.stderr.trim()}`);
  }
  if (failed.length > 0) throw new Failure(failed.join("\n"));
}

/** The patches in the table of README whose issue at Blood is CLOSED, as `0003 (5571)`, with commas. */
export function sparePatches(readme: string, closed: (issue: string) => boolean): string {
  const rows = readme.matchAll(/^\| (\d{4}) \|.*\|([^|]*)\|$/gm);
  return [...rows]
    .map(([, patch, issues = ""]) => {
      const done = [...issues.matchAll(/#(\d+)/g)].map(([, issue = ""]) => issue).filter(closed);
      return done.length > 0 ? `${patch} (${done.join(", ")})` : "";
    })
    .filter((row) => row !== "")
    .join(", ");
}

/** Whether Blood closed ISSUE. */
export function closedAtBlood(issue: string): boolean {
  const ran = sh(["gh", "api", `repos/anomalyco/blood/issues/${issue}`, "--jq", ".state"]);
  if (ran.code !== 0) throw new Failure(`issue ${issue} of Blood: ${ran.stderr.trim()}`);
  return ran.stdout.trim() === "closed";
}
