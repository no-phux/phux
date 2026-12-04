// Hermetic coverage for `worktree-prune`: a scratch origin and clone with one
// linked worktree per rule, aged past --idle-hours, then a dry run (changes
// nothing) and an applied run (removes only clean worktrees whose work
// landed, and prunes build output only where allowed).
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  realpathSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { human, linkedWorktrees } from "./prune.ts";

// Each case spawns git, just or the command itself; a loaded runner is slow.
setDefaultTimeout(60_000);

const MAIN = join(ROOT, "tools/main.ts");
let work = "";
let repo = "";
let safePath = "";

function g(args: string[], cwd = work): string {
  return capture(
    ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main", ...args],
    { cwd },
  ).trim();
}

function commitFile(dir: string, name: string, text: string, message: string): void {
  writeFileSync(join(dir, name), text);
  g(["-C", dir, "add", name]);
  g(["-C", dir, "commit", "-q", "-m", message]);
}

/** A linked worktree on a new pushed branch off main. */
function addWorktree(name: string, branch: string): string {
  const dir = join(work, name);
  g(["-C", repo, "worktree", "add", "-q", "-b", branch, dir, "main"]);
  g(["-C", dir, "push", "-q", "-u", "origin", branch]);
  return dir;
}

/** Age every file under `dir` three hours, without following links. A
 * file git removes mid-walk (a lock) is skipped, not an error. */
function age(dir: string): void {
  const then = Date.now() / 1000 - 10800;
  const walk = (path: string): void => {
    try {
      utimesSync(path, then, then);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return;
      throw error;
    }
    if (!statSync(path, { throwIfNoEntry: false })?.isDirectory()) return;
    for (const entry of readdirSync(path)) walk(join(path, entry));
  };
  walk(dir);
}

function prune(...args: string[]): string {
  const result = Bun.spawnSync(
    [process.execPath, MAIN, "worktree-prune", "--idle-hours", "1", ...args],
    {
      cwd: repo,
      env: { ...process.env, PATH: safePath, PHUX_PRUNE_BASE: "origin/main" },
      stdout: "pipe",
      stderr: "pipe",
    },
  );
  expect(result.exitCode).toBe(0);
  return result.stdout.toString();
}

const branchExists = (branch: string): boolean =>
  Bun.spawnSync(["git", "-C", repo, "rev-parse", "-q", "--verify", `refs/heads/${branch}`])
    .exitCode === 0;

beforeAll(() => {
  work = realpathSync(mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "worktree-prune-test.")));
  // Stub mbx, which always fails, and gh, which knows one merged PR (#42) and
  // the commits listed in $WORK/squashed: the test must not reach a real
  // cache or the network.
  const bin = join(work, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "mbx"), "#!/bin/sh\nexit 1\n");
  writeFileSync(
    join(bin, "gh"),
    `#!/bin/sh\nfor sha in $(cat "${work}/squashed" 2>/dev/null); do\n    case "$*" in *"$sha"*) echo 42; exit 0 ;; esac\ndone\nexit 0\n`,
  );
  chmodSync(join(bin, "mbx"), 0o755);
  chmodSync(join(bin, "gh"), 0o755);
  safePath = `${bin}:${process.env["PATH"] ?? ""}`;

  // Name the branch explicitly: cloning an empty repository takes the
  // remote's unborn HEAD, which follows the host's init.defaultBranch.
  g(["init", "-q", "--bare", join(work, "origin.git")]);
  g(["-C", join(work, "origin.git"), "symbolic-ref", "HEAD", "refs/heads/main"]);
  g(["clone", "-q", join(work, "origin.git"), join(work, "repo")]);
  repo = join(work, "repo");
  // No background gc or maintenance: it writes and removes files while
  // the fixture ages them.
  for (const dir of [repo, join(work, "origin.git")]) {
    g(["-C", dir, "config", "maintenance.auto", "false"]);
    g(["-C", dir, "config", "gc.auto", "0"]);
  }
  g(["-C", repo, "symbolic-ref", "HEAD", "refs/heads/main"]);
  commitFile(repo, ".gitignore", "target/\nnode_modules/\n", "fixture");
  g(["-C", repo, "push", "-q", "-u", "origin", "main"]);

  const merged = addWorktree("merged", "feat/merged");
  commitFile(merged, "merged.txt", "merged\n", "merged");
  g(["-C", merged, "push", "-q"]);
  mkdirSync(join(merged, "target/debug"), { recursive: true });
  g(["-C", repo, "merge", "-q", "--ff-only", "feat/merged"]);
  g(["-C", repo, "push", "-q"]);

  const dirty = addWorktree("dirty", "feat/dirty");
  writeFileSync(join(dirty, "untracked.txt"), "scratch\n");

  const unpushed = addWorktree("unpushed", "feat/unpushed");
  commitFile(unpushed, "local.txt", "local\n", "local");
  mkdirSync(join(unpushed, "target/debug"), { recursive: true });
  mkdirSync(join(unpushed, "tools/node_modules/pkg"), { recursive: true });
  writeFileSync(join(unpushed, "target/debug/out"), "build\n");

  // Never pushed under this name, squash-merged as PR #42 from another branch.
  const squashed = join(work, "squashed-wt");
  g(["-C", repo, "worktree", "add", "-q", "-b", "local/squashed", squashed, "main"]);
  commitFile(squashed, "squashed.txt", "squashed\n", "squashed");
  writeFileSync(join(work, "squashed"), `${g(["-C", squashed, "rev-parse", "HEAD"])}\n`);

  // Never pushed, but the same change reached main by another commit.
  const picked = join(work, "picked");
  g(["-C", repo, "worktree", "add", "-q", "-b", "local/picked", picked, "main"]);
  commitFile(picked, "picked.txt", "picked\n", "picked");
  commitFile(repo, "picked.txt", "picked\n", "picked (squashed)");
  g(["-C", repo, "push", "-q"]);

  const never = join(work, "never");
  g(["-C", repo, "worktree", "add", "-q", "-b", "never-pushed", never, "main"]);
  commitFile(never, "mine.txt", "mine\n", "mine");
  g(["-C", repo, "worktree", "add", "-q", "--detach", join(work, "detached"), "main"]);
  addWorktree("locked", "feat/locked");
  g(["-C", repo, "worktree", "lock", join(work, "locked")]);
  const leased = addWorktree("leased", "feat/leased");
  const recent = addWorktree("recent", "feat/recent");
  g(["-C", repo, "fetch", "-q", "origin"]);

  // Everything three hours old; then the cases that must look busy.
  age(work);
  writeFileSync(
    `${g(["-C", leased, "rev-parse", "--absolute-git-dir"])}/phux-worktree-owner`,
    `owner=other\nclaimed_at=${Math.floor(Date.now() / 1000)}\ncaller=test\n`,
  );
  writeFileSync(join(recent, "fresh.txt"), "fresh\n");
});

afterAll(() => {
  rmSync(work, { recursive: true, force: true });
});

test("a dry run plans the merged removal and changes nothing", () => {
  const out = prune();
  expect(out).toContain(`remove    ${work}/merged`);
  expect(existsSync(join(work, "merged"))).toBe(true);
  expect(existsSync(join(work, "unpushed/target"))).toBe(true);
  expect(out).toContain("Rerun with --apply");
});

test("--outputs-only never removes a worktree but prunes an idle target", () => {
  prune("--apply", "--outputs-only");
  expect(existsSync(join(work, "merged"))).toBe(true);
  expect(existsSync(join(work, "merged/target"))).toBe(false);
  mkdirSync(join(work, "merged/target/debug"), { recursive: true });
  mkdirSync(join(work, "unpushed/target/debug"), { recursive: true });
  age(join(work, "merged"));
  age(join(work, "unpushed"));
});

test("--apply removes only clean landed worktrees and prunes the rest's output", () => {
  const out = prune("--apply");
  expect(existsSync(join(work, "merged"))).toBe(false);
  expect(branchExists("feat/merged")).toBe(false);
  expect(existsSync(join(work, "dirty/untracked.txt"))).toBe(true);
  expect(out).toContain(`${work}/dirty (feat/dirty): uncommitted changes`);
  expect(existsSync(join(work, "unpushed/local.txt"))).toBe(true);
  expect(out).toContain(`${work}/unpushed (feat/unpushed): not landed, 1 unpushed commit(s)`);
  expect(existsSync(join(work, "squashed-wt"))).toBe(false);
  expect(out).toContain("landed (PR #42)");
  expect(branchExists("local/squashed")).toBe(false);
  expect(existsSync(join(work, "picked"))).toBe(false);
  expect(out).toContain("landed (already in origin/main)");
  expect(existsSync(join(work, "unpushed/target"))).toBe(false);
  expect(existsSync(join(work, "unpushed/tools/node_modules"))).toBe(false);
  expect(existsSync(join(work, "never/mine.txt"))).toBe(true);
  expect(out).toContain(`${work}/never (never-pushed): not landed`);
  expect(existsSync(join(work, "detached"))).toBe(true);
  expect(out).toContain("detached checkout");
  expect(existsSync(join(work, "locked"))).toBe(true);
  expect(out).toContain(`${work}/locked  (locked)`);
  expect(existsSync(join(work, "leased"))).toBe(true);
  expect(out).toContain("holds its lease");
  expect(existsSync(join(work, "recent"))).toBe(true);
  expect(out).toContain(`${work}/recent  (touched`);
  expect(existsSync(join(repo, ".gitignore"))).toBe(true);
});

test("bad arguments are usage errors (exit 2)", () => {
  for (const args of [["--bogus"], ["--idle-hours", "x"], ["--idle-hours"]]) {
    const result = Bun.spawnSync([process.execPath, MAIN, "worktree-prune", ...args], {
      cwd: repo,
      stdout: "pipe",
      stderr: "pipe",
    });
    expect(result.exitCode).toBe(2);
  }
});

test("porcelain parsing skips the primary checkout and keeps detached and locked entries", () => {
  const porcelain = [
    "worktree /p\nHEAD a\nbranch refs/heads/main\n",
    "worktree /w one\nHEAD b\nbranch refs/heads/feat/x\nlocked reason\n",
    "worktree /d\nHEAD c\ndetached\n",
  ].join("\n");
  expect(linkedWorktrees(porcelain)).toEqual([
    { path: "/w one", branch: "feat/x", locked: true },
    { path: "/d", branch: "", locked: false },
  ]);
  expect(human(1048576 * 1.5)).toBe("1.5G");
});
