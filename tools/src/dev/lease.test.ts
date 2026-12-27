// Hermetic coverage for the per-worktree agent lease (lease.ts), its command
// (`worktree-lease claim|verify|release`), the mbx target heal, and its wiring
// into every just recipe that builds, tests or formats the tree: a scratch
// repo with linked worktrees, every lease rule exercised against it, then the
// real `worktree-claim` recipe run through just.
import { afterAll, beforeAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import { healMbxTarget } from "./mbx-target.ts";

// Each case spawns git, just or the command itself; a loaded runner is slow.
setDefaultTimeout(60_000);

const MAIN = join(ROOT, "tools/main.ts");
const IDENTITY = [
  "CLAUDE_CODE_SESSION_ID",
  "OPENCODE_SESSION_ID",
  "CODEX_THREAD_ID",
  "PHUX_WORKTREE_OWNER",
  "PHUX_WORKTREE_TAKEOVER",
  "GITHUB_ACTIONS",
  "PHUX_WORKTREE_LEASE_SECONDS",
  "PHUX_PRIMARY_CHECKOUT",
];

let work = "";

/** A clean environment per call: only the identity variables a case sets. */
function envAs(owner: string, extra: Record<string, string> = {}): Record<string, string> {
  const env: Record<string, string> = {};
  for (const [name, value] of Object.entries(process.env)) {
    if (value !== undefined && !IDENTITY.includes(name)) env[name] = value;
  }
  if (owner !== "") env["CLAUDE_CODE_SESSION_ID"] = owner;
  return { ...env, ...extra };
}

interface Outcome {
  code: number;
  out: string;
}

function lease(
  op: string,
  owner: string,
  dir: string,
  extra: Record<string, string> = {},
): Outcome {
  const result = Bun.spawnSync([process.execPath, MAIN, "worktree-lease", op, "test"], {
    cwd: dir,
    env: envAs(owner, extra),
    stdout: "pipe",
    stderr: "pipe",
  });
  return { code: result.exitCode ?? 1, out: result.stdout.toString() + result.stderr.toString() };
}

function git(args: string[], cwd = work): string {
  return capture(["git", "-c", "user.name=t", "-c", "user.email=t@t", ...args], { cwd }).trim();
}

function leaseFile(dir: string): string {
  return `${git(["-C", dir, "rev-parse", "--absolute-git-dir"])}/phux-worktree-owner`;
}

function holds(dir: string, line: string): boolean {
  const file = leaseFile(dir);
  return existsSync(file) && readFileSync(file, "utf8").split("\n").includes(line);
}

// PRIMARY is the primary checkout on main; REPO and SIBLING are linked
// worktrees on their own branches, where agent sessions work.
let primary = "";
let repo = "";
let sibling = "";

beforeAll(() => {
  work = realpathSync(mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "worktree-owner-test.")));
  primary = join(work, "primary");
  mkdirSync(primary);
  // The just wiring runs `bun tools/main.ts` from the scratch worktree.
  symlinkSync(join(ROOT, "tools"), join(primary, "tools"));
  git(["-C", primary, "init", "-q", "-b", "main"]);
  git(["-C", primary, "add", "-A"]);
  git(["-C", primary, "commit", "-q", "-m", "fixture"]);
  repo = join(work, "repo");
  sibling = join(work, "sibling");
  git(["-C", primary, "worktree", "add", "-q", "-b", "work", repo]);
  git(["-C", primary, "worktree", "add", "-q", "-b", "sibling", sibling]);
});

afterAll(() => {
  rmSync(work, { recursive: true, force: true });
});

describe("placement", () => {
  test("an agent session is refused in the primary checkout (exit 3)", () => {
    const outcome = lease("claim", "session-p", primary);
    expect(outcome.code).toBe(3);
    expect(outcome.out).toContain("primary checkout");
    expect(existsSync(leaseFile(primary))).toBe(false);
  });

  test("humans and CI may build in the primary checkout", () => {
    expect(lease("claim", "", primary).code).toBe(0);
    expect(lease("claim", "session-p", primary, { GITHUB_ACTIONS: "true" }).code).toBe(0);
  });

  test("PHUX_PRIMARY_CHECKOUT=1 allows a deliberate integration run", () => {
    expect(lease("claim", "session-p", primary, { PHUX_PRIMARY_CHECKOUT: "1" }).code).toBe(0);
    rmSync(leaseFile(primary), { force: true });
  });

  test("an agent session is refused on main in a linked worktree (exit 3)", () => {
    git(["-C", primary, "switch", "-q", "-c", "trunk"]);
    git(["-C", primary, "worktree", "add", "-q", join(work, "on-main"), "main"]);
    const outcome = lease("claim", "session-p", join(work, "on-main"));
    expect(outcome.code).toBe(3);
    expect(outcome.out).toContain("on main");
  });
});

describe("worktree lease", () => {
  test("no session id: passes, no lease", () => {
    expect(lease("claim", "", repo).code).toBe(0);
    expect(existsSync(leaseFile(repo))).toBe(false);
  });

  test("first session claims the lease, and the holder reclaims", () => {
    expect(lease("claim", "session-a", repo).code).toBe(0);
    expect(holds(repo, "owner=session-a")).toBe(true);
    expect(lease("claim", "session-a", repo).code).toBe(0);
  });

  test("another session is refused (exit 3), told who holds it, and the lease is untouched", () => {
    const outcome = lease("claim", "session-b", repo);
    expect(outcome.code).toBe(3);
    expect(outcome.out).toContain("held by:     session-a");
    expect(holds(repo, "owner=session-a")).toBe(true);
  });

  test("a subdirectory shares the worktree lease", () => {
    const nested = join(repo, "dev/lib/nested");
    mkdirSync(nested, { recursive: true });
    expect(lease("claim", "session-b", nested).code).toBe(3);
  });

  test("a sibling worktree leases independently", () => {
    expect(lease("claim", "session-b", sibling).code).toBe(0);
    expect(holds(sibling, "owner=session-b")).toBe(true);
    expect(holds(repo, "owner=session-a")).toBe(true);
  });

  test("PHUX_WORKTREE_TAKEOVER=1 hands the lease over", () => {
    expect(lease("claim", "session-b", repo, { PHUX_WORKTREE_TAKEOVER: "1" }).code).toBe(0);
    expect(holds(repo, "owner=session-b")).toBe(true);
  });

  test("a stale lease is taken over with a notice", () => {
    const file = leaseFile(repo);
    writeFileSync(file, readFileSync(file, "utf8").replace(/^claimed_at=.*$/m, "claimed_at=1"));
    const outcome = lease("claim", "session-c", repo);
    expect(outcome.code).toBe(0);
    expect(holds(repo, "owner=session-c")).toBe(true);
    expect(outcome.out).toContain("taking over the worktree lease from session-b");
  });

  test("CI ignores the lease", () => {
    expect(lease("claim", "session-d", repo, { GITHUB_ACTIONS: "true" }).code).toBe(0);
    expect(holds(repo, "owner=session-c")).toBe(true);
  });

  test("PHUX_WORKTREE_OWNER names the owner explicitly", () => {
    expect(lease("claim", "session-x", repo, { PHUX_WORKTREE_OWNER: "session-c" }).code).toBe(0);
  });

  test("CODEX_THREAD_ID is a session id", () => {
    expect(lease("claim", "", repo, { CODEX_THREAD_ID: "thread-z" }).code).toBe(3);
  });
});

describe("verify and release", () => {
  test("claim records HEAD; verify passes on an unmoved HEAD and skips humans and CI", () => {
    expect(lease("claim", "session-v", repo, { PHUX_WORKTREE_TAKEOVER: "1" }).code).toBe(0);
    expect(holds(repo, `head=${git(["-C", repo, "rev-parse", "HEAD"])}`)).toBe(true);
    expect(lease("verify", "session-v", repo).code).toBe(0);
    expect(lease("verify", "", repo).code).toBe(0);
    expect(lease("verify", "session-z", repo, { GITHUB_ACTIONS: "true" }).code).toBe(0);
  });

  test("verify refuses a run whose HEAD moved (exit 3)", () => {
    git(["-C", repo, "commit", "-q", "--allow-empty", "-m", "moved"]);
    const outcome = lease("verify", "session-v", repo);
    expect(outcome.code).toBe(3);
    expect(outcome.out).toContain("HEAD moved from");
  });

  test("verify refuses a run whose lease changed hands (exit 3)", () => {
    expect(lease("claim", "session-v", repo).code).toBe(0);
    expect(lease("claim", "session-w", repo, { PHUX_WORKTREE_TAKEOVER: "1" }).code).toBe(0);
    const outcome = lease("verify", "session-v", repo);
    expect(outcome.code).toBe(3);
    expect(outcome.out).toContain("took this worktree over");
  });

  test("release leaves another session's lease in place; the holder releases its own", () => {
    expect(lease("release", "session-v", repo).code).toBe(3);
    expect(holds(repo, "owner=session-w")).toBe(true);
    expect(lease("release", "session-w", repo).code).toBe(0);
    expect(existsSync(leaseFile(repo))).toBe(false);
  });

  test("after a release the next session claims without a takeover", () => {
    const outcome = lease("claim", "session-n", repo);
    expect(outcome.code).toBe(0);
    expect(holds(repo, "owner=session-n")).toBe(true);
    expect(outcome.out).not.toContain("taking over");
  });

  test("verify refuses a run whose lease vanished; release without one is a no-op", () => {
    rmSync(leaseFile(repo));
    expect(lease("verify", "session-n", repo).code).toBe(3);
    expect(lease("release", "session-n", repo).code).toBe(0);
    expect(lease("release", "", repo).code).toBe(0);
    expect(lease("claim", "session-c", repo).code).toBe(0);
  });

  test("an unknown operation is a usage error (exit 2)", () => {
    expect(lease("hold", "session-c", repo).code).toBe(2);
  });
});

describe("mbx target heal", () => {
  test("recreates a pruned mbx target directory, and only that", () => {
    const mbx = join(work, "Caches/mbx/targets/v1/abc");
    const wt = join(work, "heal");
    mkdirSync(wt);
    symlinkSync(mbx, join(wt, "target"));
    healMbxTarget(wt);
    expect(existsSync(mbx)).toBe(true);
    expect(lstatSync(join(wt, "target")).isSymbolicLink()).toBe(true);
    // A second call is a no-op once the directory exists.
    healMbxTarget(wt);
    expect(existsSync(mbx)).toBe(true);

    const other = join(work, "not-mbx/missing");
    rmSync(join(wt, "target"));
    symlinkSync(other, join(wt, "target"));
    healMbxTarget(wt);
    expect(existsSync(other)).toBe(false);

    rmSync(join(wt, "target"));
    mkdirSync(join(wt, "target"));
    healMbxTarget(wt);
    expect(lstatSync(join(wt, "target")).isDirectory()).toBe(true);
  });

  test("a failed repair does not skip later targets or recreate paths outside mbx", () => {
    const wt = join(work, "partial");
    const cache = join(wt, "mbx/targets");
    mkdirSync(cache, { recursive: true });
    writeFileSync(join(cache, "blocked"), "");
    symlinkSync("mbx/targets/blocked/child", join(wt, "target"));
    mkdirSync(join(wt, "clients/phux-web"), { recursive: true });
    mkdirSync(join(wt, "clients/rune"));
    symlinkSync("../../mbx/targets/../../outside", join(wt, "clients/phux-web/target"));
    symlinkSync("../../mbx/targets/rune", join(wt, "clients/rune/target"));
    expect(healMbxTarget(wt)).toBe(false);
    expect(existsSync(join(wt, "outside"))).toBe(false);
    expect(existsSync(join(cache, "rune"))).toBe(true);
  });

  test("one claim heals pruned targets in the root and independent Cargo workspaces", () => {
    const targets = ["", "clients/phux-web", "clients/rune", "plugins/nvim"].map((dir, i) => {
      const root = join(sibling, dir);
      mkdirSync(root, { recursive: true });
      const mbx = join(work, `Caches/mbx/targets/v1/claimed-${i}`);
      const link = join(root, "target");
      symlinkSync(mbx, link);
      return { mbx, link };
    });
    expect(lease("claim", "", sibling).code).toBe(0);
    for (const { mbx, link } of targets) {
      expect(existsSync(mbx)).toBe(true);
      rmSync(link);
    }
  });
});

describe("just wiring", () => {
  const just = (
    args: string[],
    owner: string,
    extra: Record<string, string> = {},
    dir = repo,
  ): Outcome => {
    const result = Bun.spawnSync(
      ["just", "--justfile", join(ROOT, "justfile"), "--working-directory", dir, ...args],
      { env: envAs(owner, extra), stdout: "pipe", stderr: "pipe" },
    );
    return { code: result.exitCode ?? 1, out: result.stdout.toString() + result.stderr.toString() };
  };
  const recipes = (): Record<string, unknown> =>
    table(
      table(JSON.parse(capture(["just", "--dump", "--dump-format", "json"], { cwd: ROOT })))[
        "recipes"
      ],
    );
  const dependsOn = (recipe: string, name: string, args?: string[]): boolean =>
    (table(recipes()[recipe])["dependencies"] as unknown[]).some((dependency) => {
      const value = table(dependency);
      return (
        value["recipe"] === name &&
        (args === undefined || JSON.stringify(value["arguments"]) === JSON.stringify(args))
      );
    });

  // Every recipe that builds, tests or formats the tree (core-check reaches
  // it through crate-check). A new one belongs here and on worktree-claim.
  test.each([
    "check",
    "rune-lint",
    "rune-test",
    "ui-test",
    "rust-lint",
    "gc",
    "build",
    "build-all",
    "build-release",
    "install-dev",
    "rebuild",
    "fmt",
    "lint",
    "crate-check",
    "integration-check",
    "native-smoke",
    "test",
    "test-report",
    "test-archive",
    "test-cargo",
    "e2e",
    "stress",
    "e2e-repro",
    "examples-smoke",
    "plugin-demo",
    "timings",
  ])("just %s claims the worktree first", (recipe) => {
    expect(dependsOn(recipe, "worktree-claim")).toBe(true);
  });

  test.each(["test", "e2e", "examples-smoke"])("just %s verifies HEAD after the run", (recipe) => {
    expect(dependsOn(recipe, "worktree-verify", [recipe])).toBe(true);
  });

  test("the real recipe refuses a foreign session with exit 3 and passes the holder", () => {
    const refused = just(["worktree-claim"], "session-y");
    expect(refused.code).toBe(3);
    expect(refused.out).toContain("REFUSING");
    expect(just(["worktree-claim"], "session-c").code).toBe(0);
  });

  test("the real recipe refuses an agent session in the primary checkout with exit 3", () => {
    const refused = just(["worktree-claim"], "session-y", {}, primary);
    expect(refused.code).toBe(3);
    expect(refused.out).toContain("REFUSING: this is the primary checkout");
    expect(just(["worktree-claim"], "", {}, primary).code).toBe(0);
  });

  test("just gc forwards Cargo arguments literally", () => {
    const bin = join(work, "bin");
    mkdirSync(bin, { recursive: true });
    writeFileSync(join(bin, "cargo"), '#!/bin/sh\nprintf \'%s\\n\' "$@" > "$GC_ARGS_FILE"\n');
    chmodSync(join(bin, "cargo"), 0o755);
    const extra = {
      PATH: `${bin}:${process.env["PATH"] ?? ""}`,
      GC_ARGS_FILE: join(work, "gc-args"),
    };
    const args = [
      "gc",
      "test",
      "--target-dir",
      "target with spaces",
      "--",
      "filter; echo injected",
    ];
    just(args, "session-c", extra);
    expect(readFileSync(join(work, "gc-args"), "utf8")).toBe(
      args.map((arg) => `${arg}\n`).join(""),
    );
    just(["gc"], "session-c", extra);
    expect(readFileSync(join(work, "gc-args"), "utf8")).toBe("gc\n");
  });
});
