// Per-worktree ownership lease for agent sessions.
//
// Two agent sessions sharing one git worktree produced builds and test runs
// whose exit code, source-root line and cwd were all correct while the commit
// or the file contents underneath belonged to the other session
// (phux-cockpit-tnt). Documentation alone did not stop it, so every just
// recipe that builds, tests or formats the tree takes a lease through
// `bun tools/main.ts worktree-lease claim` first (lease.test.ts holds the
// wired list and fails when one loses its claim):
//
//   - The lease lives in the worktree's OWN git dir (`git rev-parse
//     --absolute-git-dir`), so sibling worktrees never share it and it is
//     never tracked.
//   - The owner is the agent session id: PHUX_WORKTREE_OWNER if set, else
//     CLAUDE_CODE_SESSION_ID, else OPENCODE_SESSION_ID, else CODEX_THREAD_ID.
//     A plain human shell has none of these and is never checked.
//   - A live lease held by a different session refuses the run (exit 3). The
//     lease is refreshed on every claim and goes stale after
//     PHUX_WORKTREE_LEASE_SECONDS (default 6h); a stale lease is taken over
//     with a notice. `just worktree-release` drops the caller's own lease when
//     a session hands the worktree on; PHUX_WORKTREE_TAKEOVER=1 takes over a
//     live one, for a deliberate handoff the previous session did not release.
//   - The claim records HEAD. The long runs (`test`, `e2e`) re-check it after
//     success through `worktree-lease verify` and fail (exit 3) when HEAD
//     moved or the lease changed hands mid-run, because their green no longer
//     describes one commit. This is detection, not prevention: a session that
//     edits files or switches branches without running a guarded recipe is
//     never stopped, and uncommitted edits under a run are not seen.
//   - An agent session never builds in the primary checkout or on `main`
//     (exit 3): changes happen on a branch in a linked worktree, and the
//     primary checkout only integrates. PHUX_PRIMARY_CHECKOUT=1 is the escape
//     for a deliberate integration run there.
//   - CI (GITHUB_ACTIONS) has one checkout per job and is never checked.
//
// The lease file is `key=value` lines: owner, claimed_at (Unix seconds),
// caller and head. dev/worktree-prune and clients/rune/upstream/tick.sh read
// or remove it by that name and format.
import { existsSync, readFileSync, realpathSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { output } from "./shell.ts";

/** A refusal: the message lines for stderr, and exit 3. */
export const REFUSED = 3;

export const LEASE_NAME = "phux-worktree-owner";
export const DEFAULT_LEASE_SECONDS = 21600;

type Env = Record<string, string | undefined>;

function say(line: string): void {
  process.stderr.write(`${line}\n`);
}

/** The running agent session id, or undefined for a human shell. */
export function ownerId(env: Env = process.env): string | undefined {
  for (const name of [
    "PHUX_WORKTREE_OWNER",
    "CLAUDE_CODE_SESSION_ID",
    "OPENCODE_SESSION_ID",
    "CODEX_THREAD_ID",
  ]) {
    const id = env[name];
    if (id) return id;
  }
  return undefined;
}

function gitDir(dir: string): string | undefined {
  return output(["git", "-C", dir, "rev-parse", "--absolute-git-dir"]) || undefined;
}

/** The lease file of the worktree holding `dir`, or undefined outside git. */
export function leasePath(dir: string): string | undefined {
  const git = gitDir(dir);
  return git === undefined ? undefined : `${git}/${LEASE_NAME}`;
}

/** The first `key=` value in a lease file, or "". */
export function leaseField(lease: string, key: string): string {
  let text: string;
  try {
    text = readFileSync(lease, "utf8");
  } catch {
    return "";
  }
  const prefix = `${key}=`;
  const line = text.split("\n").find((candidate) => candidate.startsWith(prefix));
  return line === undefined ? "" : line.slice(prefix.length);
}

/** HEAD's commit, or "". */
function head(dir: string): string {
  return output(["git", "-C", dir, "rev-parse", "-q", "--verify", "HEAD"]);
}

function now(): number {
  return Math.floor(Date.now() / 1000);
}

function realpath(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

/** Refuse (exit 3) the primary checkout and the `main` branch. */
function placement(dir: string, caller: string, env: Env): number {
  if (env["PHUX_PRIMARY_CHECKOUT"] === "1") return 0;
  const git = gitDir(dir);
  if (git === undefined) return 0;
  const common = realpath(
    resolve(
      dir,
      output(["git", "-C", dir, "rev-parse", "--path-format=absolute", "--git-common-dir"]),
    ),
  );
  const branch = output(["git", "-C", dir, "symbolic-ref", "-q", "--short", "HEAD"]);
  let why = "";
  if (realpath(git) === common) why = "this is the primary checkout";
  else if (branch === "main") why = "this worktree is on main";
  if (why === "") return 0;
  say(`${caller}: REFUSING: ${why}; agent sessions work on a branch in a linked worktree.`);
  say("  git worktree add -b BRANCH ../NAME origin/main");
  say("  (PHUX_PRIMARY_CHECKOUT=1 for a deliberate integration run here.)");
  return REFUSED;
}

/** Lease the worktree holding `dir` to the running session, or refuse (exit 3). */
export function claim(dir: string, caller: string, env: Env = process.env): number {
  if (env["GITHUB_ACTIONS"]) return 0;
  const owner = ownerId(env);
  if (owner === undefined) return 0;
  const refused = placement(dir, caller, env);
  if (refused !== 0) return refused;
  const lease = leasePath(dir);
  if (lease === undefined) return 0;
  const at = now();
  const ttl = Number(env["PHUX_WORKTREE_LEASE_SECONDS"] || DEFAULT_LEASE_SECONDS);

  if (existsSync(lease)) {
    const heldOwner = leaseField(lease, "owner");
    const claimedAt = leaseField(lease, "claimed_at");
    const heldBy = leaseField(lease, "caller");
    const age = at - (/^\d+$/.test(claimedAt) ? Number(claimedAt) : 0);
    if (heldOwner !== "" && heldOwner !== owner) {
      if (age < ttl && env["PHUX_WORKTREE_TAKEOVER"] !== "1") {
        say(`${caller}: REFUSING: this worktree is leased to another agent session.`);
        say(`  worktree:    ${output(["git", "-C", dir, "rev-parse", "--show-toplevel"])}`);
        say(`  held by:     ${heldOwner} (via ${heldBy || "?"}, ${age}s ago)`);
        say(`  you are:     ${owner}`);
        say("  Work in your own worktree (git worktree add ...). For a deliberate");
        say("  handoff, the holder runs just worktree-release, or rerun with");
        say(`  PHUX_WORKTREE_TAKEOVER=1. Lease file: ${lease}`);
        return REFUSED;
      }
      say(`${caller}: taking over the worktree lease from ${heldOwner} (${age}s old)`);
    }
  }

  const temporary = `${lease}.tmp.${process.pid}`;
  writeFileSync(
    temporary,
    `owner=${owner}\nclaimed_at=${at}\ncaller=${caller}\nhead=${head(dir)}\n`,
  );
  renameSync(temporary, lease);
  return 0;
}

/**
 * After a long run: fail (exit 3) when the lease changed hands or HEAD moved
 * since this session's claim, so a green that straddled two commits is not
 * reported as one.
 */
export function verify(dir: string, caller: string, env: Env = process.env): number {
  if (env["GITHUB_ACTIONS"]) return 0;
  const owner = ownerId(env);
  if (owner === undefined) return 0;
  const lease = leasePath(dir);
  if (lease === undefined) return 0;
  if (!existsSync(lease)) {
    say(`${caller}: REFUSING the result: the worktree lease was released during the run.`);
    return REFUSED;
  }
  const heldOwner = leaseField(lease, "owner");
  if (heldOwner !== owner) {
    say(
      `${caller}: REFUSING the result: session ${heldOwner} took this worktree over during the run (you are ${owner}).`,
    );
    return REFUSED;
  }
  const heldHead = leaseField(lease, "head");
  const current = head(dir);
  if (heldHead !== current) {
    say(
      `${caller}: REFUSING the result: HEAD moved from ${heldHead || "none"} to ${current || "none"} during the run,`,
    );
    say("  so it does not describe one commit. Rerun on a quiet worktree.");
    return REFUSED;
  }
  return 0;
}

/**
 * Drop the lease when the running session holds it, so the next session in
 * this worktree needs no takeover. Another session's lease is left in place.
 */
export function release(dir: string, caller: string, env: Env = process.env): number {
  const owner = ownerId(env);
  if (owner === undefined) return 0;
  const lease = leasePath(dir);
  if (lease === undefined || !existsSync(lease)) return 0;
  const heldOwner = leaseField(lease, "owner");
  if (heldOwner !== owner) {
    say(
      `${caller}: the lease is held by ${heldOwner}, not this session (${owner}); left in place.`,
    );
    return REFUSED;
  }
  rmSync(lease, { force: true });
  say(`${caller}: released the worktree lease.`);
  return 0;
}

/** A lease younger than `ttl` seconds: a session still owns the worktree. */
export function hasLiveLease(dir: string, ttl: number): boolean {
  const lease = leasePath(dir);
  if (lease === undefined || !existsSync(lease)) return false;
  const claimedAt = leaseField(lease, "claimed_at");
  return /^\d+$/.test(claimedAt) && now() - Number(claimedAt) < ttl;
}
