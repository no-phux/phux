// Whatever a channel gives out next has taken over from what people have there now.
import { expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { CHANNELS } from "../release/manifest.ts";
import { job, run, steps, workflow } from "./workflows.ts";

const UPGRADES = 'bash packaging/upgrade-published.sh target/release/phux "$CHANNEL" stable';

const has = (file: string, id: string, text: string): boolean =>
  steps(job(workflow(file), id)).some((step) => run(step).includes(text));

test("each channel is upgraded from what is out before it gives out another build", () => {
  // build-cli.yml makes what next gives out, and release-install.yml tries a numbered release.
  const moving = ["build", "mac", "mac-upgrade"].every((id) => has("build-cli.yml", id, UPGRADES));
  const numbered = has("release-install.yml", "install", "blood-desktop/stable-update.sh dist");
  const proved: Record<(typeof CHANNELS)[number], boolean> = {
    stable: numbered,
    next: moving,
    // One release of stable, which builds nothing: lts.yml promotes it.
    lts: numbered,
  };
  for (const channel of CHANNELS) expect([channel, proved[channel]]).toEqual([channel, true]);
});

test("what is out is of an earlier commit, on either side of a merge, and never of this one", () => {
  const dir = mkdtempSync(join(tmpdir(), "upgrade-"));
  const git = (...args: string[]): string => {
    const who = [
      "-c",
      "user.name=t",
      "-c",
      "user.email=t@example.com",
      "-c",
      "commit.gpgsign=false",
    ];
    const done = spawnSync("git", [...who, ...args], {
      cwd: dir,
      encoding: "utf8",
    });
    if (done.status !== 0) throw new Error(done.stderr);
    return done.stdout.trim();
  };
  const program = (path: string, text: string): void => {
    mkdirSync(join(dir, path, ".."), { recursive: true });
    writeFileSync(join(dir, path), `#!/bin/sh\n${text}\n`);
    chmodSync(join(dir, path), 0o755);
  };
  const commit = (name: string): string => {
    git("commit", "-q", "--allow-empty", "-m", name);
    return git("rev-parse", "HEAD");
  };
  // Whether it goes on to the upgrades from a build of `sha`.
  const from = (sha: string): boolean => {
    program("packaging/published-phux.sh", `mkdir -p "$2/bin" && cp out "$2/bin/phux"`);
    program("out", `echo "phux 2.2.2+next.${sha.slice(0, 7)}"`);
    rmSync(join(dir, ".people-next"), { recursive: true, force: true });
    const env = {
      ...process.env,
      PATH: `${join(dir, "bin")}:${process.env["PATH"] ?? ""}`,
    };
    const script = ["packaging/upgrade-published.sh", "./own", "next"];
    const done = spawnSync("bash", script, { cwd: dir, encoding: "utf8", env });
    const tried = done.stdout.includes("upgrades 2.0");
    if (!tried) expect(done.stdout).toContain("is out, and not of an earlier commit");
    expect(done.status).toBe(tried ? 0 : 1);
    return tried;
  };
  try {
    git("init", "-q", "-b", "main");
    program("own", `echo "phux 2.2.2+next.own"`);
    program("bin/bun", `echo "upgrades $3"`);
    program(".github/again.sh", "exit 0");
    mkdirSync(join(dir, "packaging"));
    copyFileSync(
      join(ROOT, "packaging/upgrade-published.sh"),
      join(dir, "packaging/upgrade-published.sh"),
    );
    const base = commit("base");
    git("switch", "-q", "-c", "side");
    const side = commit("side");
    git("switch", "-q", "main");
    const main = commit("main");
    git("switch", "-q", "side");
    expect(from(main)).toBe(false);
    git("merge", "-q", "--no-ff", "-m", "merge", "main");
    expect([base, side, main].map(from)).toEqual([true, true, true]);
    expect(from(git("rev-parse", "HEAD"))).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
