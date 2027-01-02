// The Mac's files that a channel gives out are the ones that took over the servers people have.
import { expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runsFrom } from "../blood/runs-from.ts";
import { ROOT } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import { job, run, steps, workflow } from "./workflows.ts";

const MAC = "aarch64-apple-darwin";

test("whoever publishes asks for what was tried before anything is signed", () => {
  for (const build of ["build-cli.yml", "build-rust.yml"]) {
    const upgrade = job(workflow(build), "mac-upgrade");
    expect(upgrade["if"]).toBe("inputs.sign");
    expect(upgrade["continue-on-error"]).toBeUndefined();
    expect(JSON.stringify(upgrade)).not.toContain("secrets");
    const all = steps(upgrade);
    const tries = all.findIndex((step) => run(step).includes("upgrade-published.sh"));
    const leaves = all.findIndex(
      (step) => table(step["with"] ?? {})["name"] === "cli-tried-${{ env.TARGET }}",
    );
    expect(tries).toBeGreaterThan(-1);
    expect(leaves).toBeGreaterThan(tries);
    expect(all[leaves]?.["if"]).toBeUndefined();
    // Marked as downloaded, and Apple knows each program. Without a signature it is red, and never left out.
    const marked = all.findIndex((step) => run(step).includes("as-downloaded.sh packed"));
    expect(marked).toBeGreaterThan(tries);
    expect(leaves).toBeGreaterThan(marked);
    expect(all[marked]?.["if"]).toBeUndefined();
    expect(all[marked]?.["continue-on-error"]).toBeUndefined();
  }
  for (const [file, name, id] of [
    ["blood-publish.yml", "publish", "next.$GITHUB_SHA"],
    ["release.yml", "cli", "$TAG"],
  ] as const) {
    const signs = steps(job(workflow(file), name))
      .map(run)
      .find((text) => /(sign|stage)-release\.sh/.test(text));
    expect([file, signs?.split("\n")[0]]).toEqual([
      file,
      `bash packaging/tried-first.sh "${id}" dist`,
    ]);
  }
});

test("nothing is published without the sums of what was tried, or with others", () => {
  const dist = mkdtempSync(join(tmpdir(), "tried-"));
  const script = join(ROOT, "packaging/tried-first.sh");
  const asks = () => spawnSync("bash", [script, "v1.2.3", dist], { encoding: "utf8" });
  const names = ["phux", "phux-server"].map((name) => `${name}-v1.2.3-${MAC}.tar.gz`);
  try {
    for (const name of names) writeFileSync(join(dist, name), name);
    expect(asks().stdout).toContain("nobody has tried");
    const sums = spawnSync("shasum", ["-a", "256", ...names], { cwd: dist, encoding: "utf8" });
    writeFileSync(join(dist, `tried-${MAC}.sha256`), sums.stdout);
    expect(asks().status).toBe(0);
    for (const name of names) {
      writeFileSync(join(dist, name), "another");
      expect(asks().stdout).toContain("is not the one that was tried");
      writeFileSync(join(dist, name), name);
    }
  } finally {
    rmSync(dist, { recursive: true });
  }
});

test("a server that still runs the program of before counts as no upgrade", async () => {
  const folder = mkdtempSync(join(tmpdir(), "runs-"));
  const program = join(folder, "phux");
  copyFileSync(process.execPath, program);
  const server = Bun.spawn([program, "-e", "setInterval(() => {}, 1000)"], {
    env: { ...process.env, BUN_BE_BUN: "1" },
  });
  try {
    // Right after the start it is still a copy of this process, until the program takes its place.
    for (let tries = 0; ; tries++) {
      try {
        await runsFrom(server.pid, program);
        break;
      } catch (why) {
        if (tries === 200) throw why;
        await Bun.sleep(10);
      }
    }
    copyFileSync(process.execPath, `${program}.next`);
    renameSync(`${program}.next`, program);
    await expect(runsFrom(server.pid, program)).rejects.toThrow(`not ${program}`);
  } finally {
    server.kill();
    await server.exited;
    rmSync(folder, { recursive: true });
  }
});
