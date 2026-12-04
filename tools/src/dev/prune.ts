// Reclaim disk from idle linked worktrees of this repository.
//
// Agent sessions leave worktrees behind, and each one keeps its build output.
// For every linked worktree that is idle (no file touched for --idle-hours, no
// live lease from lease.ts, no process working inside it, not locked):
//
//   - a clean worktree on a branch whose work has landed is removed with
//     `git worktree remove` (never --force) and its local branch deleted.
//     Landed means HEAD is an ancestor of the base ref, or merging it into the
//     base would change nothing, or GitHub finds a merged PR that contains
//     HEAD (a squash merge, under any branch name, pushed or not);
//   - any other idle worktree only loses its build output: `target` (mbx clean
//     for an mbx-managed link, rm for a real directory) and ignored
//     node_modules directories.
//
// Dirty worktrees, work that has not landed, and detached checkouts are
// reported and left alone; `git worktree lock` opts a worktree out entirely.
// The primary checkout and the caller's worktree are never touched. Dry run by
// default; --apply acts.
import { existsSync, lstatSync, readdirSync, readlinkSync, rmSync, statSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { hasLiveLease } from "./lease.ts";
import { output, sh, which } from "./shell.ts";

export interface PruneOptions {
  readonly apply: boolean;
  /** False with --outputs-only: never remove a worktree. */
  readonly remove: boolean;
  readonly idleHours: number;
  /** PHUX_PRUNE_BASE, default origin/main. */
  readonly base: string;
  /** PHUX_WORKTREE_LEASE_SECONDS, default 6h. */
  readonly leaseSeconds: number;
}

export interface Worktree {
  readonly path: string;
  /** The short branch name; "" when detached. */
  readonly branch: string;
  readonly locked: boolean;
}

/** Every worktree but the first (the primary checkout), from `git worktree list --porcelain`. */
export function linkedWorktrees(porcelain: string): Worktree[] {
  const entries = porcelain
    .split(/\n\n+/)
    .map((block) => block.split("\n").filter((line) => line !== ""))
    .filter((lines) => lines[0]?.startsWith("worktree ") === true);
  return entries.slice(1).map((lines) => ({
    path: (lines[0] ?? "").slice("worktree ".length),
    branch:
      lines
        .find((line) => line.startsWith("branch refs/heads/"))
        ?.slice("branch refs/heads/".length) ?? "",
    locked: lines.some((line) => line === "locked" || line.startsWith("locked ")),
  }));
}

/** Disk use in GiB with one decimal, as `du -sk` KiB are summed. */
export function human(kb: number): string {
  return `${(kb / 1048576).toFixed(1)}G`;
}

function say(action: string, path: string, detail = ""): void {
  console.log(`${action.padEnd(9)} ${path}${detail === "" ? "" : `  (${detail})`}`);
}

function duKb(path: string, follow: boolean): number {
  const first = output(["du", follow ? "-skL" : "-sk", "--", path]).split(/\s/)[0] ?? "";
  return /^\d+$/.test(first) ? Number(first) : 0;
}

function isLink(path: string): boolean {
  try {
    return lstatSync(path).isSymbolicLink();
  } catch {
    return false;
  }
}

/**
 * Disk use in KiB without following links, except a `target` link, which is
 * counted through to the mbx-managed directory it names.
 */
function sizeKb(path: string): number {
  const kb = isLink(path) ? duKb(path, true) : duKb(path, false);
  const link = isLink(`${path}/target`) ? duKb(`${path}/target`, true) : 0;
  return kb + link;
}

/** Working directories of every process we can see. */
function processCwds(): string[] {
  if (which("lsof") !== undefined) {
    return sh(["lsof", "-a", "-d", "cwd", "-Fn"])
      .stdout.split("\n")
      .filter((line) => line.startsWith("n"))
      .map((line) => line.slice(1));
  }
  if (!existsSync("/proc")) return [];
  return readdirSync("/proc")
    .filter((entry) => /^\d+$/.test(entry))
    .flatMap((pid) => {
      try {
        return [readlinkSync(`/proc/${pid}/cwd`)];
      } catch {
        return [];
      }
    });
}

class Pruner {
  freedKb = 0;
  readonly kept: string[] = [];
  readonly cwds: readonly string[];

  constructor(readonly options: PruneOptions) {
    this.cwds = processCwds();
  }

  private hasProcessInside(wt: string): boolean {
    return this.cwds.some((cwd) => cwd === wt || cwd.startsWith(`${wt}/`));
  }

  private touchedRecently(wt: string): boolean {
    const minutes = `-${this.options.idleHours * 60}`;
    const git = output(["git", "-C", wt, "rev-parse", "--absolute-git-dir"]);
    if (git === "") return true;
    const files = sh([
      "find",
      wt,
      "(",
      "-name",
      "target",
      "-o",
      "-name",
      "node_modules",
      ")",
      "-prune",
      "-o",
      "-mmin",
      minutes,
      "-print",
      "-quit",
    ]).stdout;
    if (files.trim() !== "") return true;
    // HEAD and its reflog move on commit, checkout and reset; the index is
    // left out because a plain `git status` (this command's own) rewrites it.
    const refs = sh([
      "find",
      `${git}/HEAD`,
      `${git}/logs/HEAD`,
      "-mmin",
      minutes,
      "-print",
      "-quit",
    ]).stdout;
    return refs.trim() !== "";
  }

  /** Why a worktree is busy, or "" when it is idle. */
  private busyReason(wt: Worktree): string {
    if (wt.locked) return "locked";
    if (this.hasProcessInside(wt.path)) return "a process is working inside it";
    if (hasLiveLease(wt.path, this.options.leaseSeconds)) return "an agent session holds its lease";
    if (this.touchedRecently(wt.path)) return `touched in the last ${this.options.idleHours}h`;
    return "";
  }

  /**
   * How the worktree's work reached the base, or "" when it has not.
   * Detached checkouts (baselines, tooling) never qualify.
   */
  private landedHow(wt: Worktree): string {
    if (wt.branch === "") return "";
    const head = output(["git", "-C", wt.path, "rev-parse", "HEAD"]);
    if (head === "") return "";
    const base = this.options.base;
    if (sh(["git", "merge-base", "--is-ancestor", head, base]).code === 0) return "ancestor";
    // A squash or cherry-pick already in the base leaves a merge with
    // nothing to add.
    const merged = output(["git", "merge-tree", "--write-tree", base, head]).split("\n")[0] ?? "";
    if (merged !== "" && merged === output(["git", "rev-parse", `${base}^{tree}`])) {
      return `already in ${base}`;
    }
    const pr = mergedPrContaining(head);
    return pr === undefined ? "" : `PR #${pr}`;
  }

  private keepReason(wt: Worktree): string {
    if (isDirty(wt.path)) return "uncommitted changes";
    if (wt.branch === "") return "detached checkout";
    const unpushed =
      output(["git", "-C", wt.path, "rev-list", "--count", "HEAD", "--not", "--remotes"]) || "?";
    if (unpushed !== "0") return `not landed, ${unpushed} unpushed commit(s)`;
    return `not landed in ${this.options.base} or a merged PR`;
  }

  private pruneTarget(wt: string): void {
    const target = `${wt}/target`;
    if (!existsSync(target)) return;
    const kb = sizeKb(target);
    if (isLink(target)) {
      if (which("mbx") === undefined) return;
      say("prune", target, `mbx-managed, ${human(kb)}`);
      if (this.options.apply) sh(["mbx", "clean", wt]);
    } else {
      if (sh(["git", "-C", wt, "check-ignore", "-q", "target"]).code !== 0) return;
      say("prune", target, human(kb));
      if (this.options.apply) rmSync(target, { recursive: true, force: true });
    }
    this.freedKb += kb;
  }

  private pruneNodeModules(wt: string): void {
    const found = sh([
      "find",
      wt,
      "-maxdepth",
      "4",
      "-name",
      "target",
      "-prune",
      "-o",
      "-name",
      "node_modules",
      "-type",
      "d",
      "-prune",
      "-print",
    ]).stdout;
    for (const dir of found.split("\n").filter((line) => line !== "")) {
      if (sh(["git", "-C", wt, "check-ignore", "-q", "--", dir]).code !== 0) continue;
      const kb = sizeKb(dir);
      say("prune", dir, human(kb));
      if (this.options.apply) rmSync(dir, { recursive: true, force: true });
      this.freedKb += kb;
    }
  }

  private removeWorktree(wt: Worktree, how: string): void {
    const kb = sizeKb(wt.path);
    say("remove", wt.path, `${wt.branch || "detached"}, landed (${how}), ${human(kb)}`);
    this.freedKb += kb;
    if (!this.options.apply) return;
    if (which("mbx") !== undefined) sh(["mbx", "clean", "--under", wt.path]);
    const removed = sh(["git", "worktree", "remove", wt.path]);
    process.stderr.write(removed.stderr);
    if (removed.code !== 0) {
      this.kept.push(`${wt.path}: git worktree remove failed`);
      return;
    }
    if (wt.branch === "") return;
    // Landed by a squash or another branch, so not an ancestor: -D.
    const deleted = sh(["git", "branch", "-q", how === "ancestor" ? "-d" : "-D", wt.branch]);
    if (deleted.code !== 0) {
      throw new Failure(`git branch could not delete ${wt.branch}: ${deleted.stderr.trim()}`);
    }
  }

  handle(wt: Worktree): void {
    const busy = this.busyReason(wt);
    if (busy !== "") {
      say("skip", wt.path, busy);
      return;
    }
    if (this.options.remove && !isDirty(wt.path)) {
      const how = this.landedHow(wt);
      if (how !== "") {
        this.removeWorktree(wt, how);
        return;
      }
    }
    if (this.options.remove) {
      this.kept.push(`${wt.path} (${wt.branch || "detached"}): ${this.keepReason(wt)}`);
    }
    this.pruneTarget(wt.path);
    this.pruneNodeModules(wt.path);
  }
}

function isDirty(wt: string): boolean {
  return (
    output([
      "git",
      "-C",
      wt,
      "--no-optional-locks",
      "status",
      "--porcelain",
      "--untracked-files=normal",
    ]) !== ""
  );
}

/**
 * The merged PR that contains `head`, by number: GitHub's commit search finds
 * it whatever the branch was called and whether this clone ever pushed it.
 */
function mergedPrContaining(head: string): string | undefined {
  if (which("gh") === undefined) return undefined;
  const number = output([
    "gh",
    "pr",
    "list",
    "--state",
    "merged",
    "--search",
    head,
    "--json",
    "number",
    "--jq",
    ".[0].number // empty",
  ]);
  return number === "" ? undefined : number;
}

/** Run the prune from the current worktree; returns the exit code. */
export function prune(options: PruneOptions): number {
  const self = output(["git", "rev-parse", "--show-toplevel"]);
  if (self === "") throw new Failure("not inside a git worktree");
  const pruner = new Pruner(options);
  if (options.apply) sh(["git", "worktree", "prune"]);
  for (const wt of linkedWorktrees(sh(["git", "worktree", "list", "--porcelain"]).stdout)) {
    if (wt.path === self) {
      say("skip", wt.path, "this worktree");
      continue;
    }
    if (!existsSync(wt.path) || !statSync(wt.path).isDirectory()) continue;
    pruner.handle(wt);
  }
  if (pruner.kept.length > 0) {
    console.log("\nKept for you to decide:");
    for (const line of pruner.kept) console.log(`  ${line}`);
  }
  if (options.apply) console.log(`\nFreed about ${human(pruner.freedKb)}.`);
  else console.log(`\nDry run: would free about ${human(pruner.freedKb)}. Rerun with --apply.`);
  return 0;
}
