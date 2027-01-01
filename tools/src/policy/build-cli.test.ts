// How a published phux is put together (.github/workflows/build-cli.yml).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { strings, table, type Table } from "../lib/value.ts";
import { job, jobs, run, steps, withInput, workflow } from "./workflows.ts";

const needsOf = (lane: Table): string[] =>
  typeof lane["needs"] === "string" ? [lane["needs"]] : strings(lane["needs"]);
const read = (path: string): string => readFileSync(repoPath(path), "utf8");

test("a numbered release takes no edge, page or compiled test of another run", () => {
  // build-rust.yml takes the page that a Linux job of its own run made, and compiles all else.
  const rust = Object.values(jobs(workflow("build-rust.yml"))).flatMap(steps);
  expect(rust.length).toBeGreaterThan(0);
  for (const step of rust) {
    expect(run(step)).not.toMatch(/blood-same-rust|blood-ready|blood-edge/);
    expect(run(step)).not.toMatch(/gh run download (?!"\$GITHUB_RUN_ID" )/);
    for (const other of ["run-id", "kept-run"]) expect(withInput(step, other)).toBeUndefined();
  }
  const build = jobs(workflow("build-cli.yml"));
  expect(table(job(workflow("build-cli.yml"), "edge")["with"])["channel"]).toBe(
    "${{ inputs.channel }}",
  );
  const all = [build, jobs(workflow("build-edge.yml"))].flatMap((each) =>
    Object.values(each).flatMap(steps),
  );
  for (const step of all) {
    expect(run(step)).not.toMatch(/blood-same-rust|blood-ready|gh run download/);
    // Without one of these a download is of this run.
    for (const other of ["run-id", "kept-run"]) expect(withInput(step, other)).toBeUndefined();
  }
  // edge-build.test.ts has what `stable` means to them.
  const edge = all.filter((step) => /blood-edge (?:plan|take)/.test(run(step)));
  expect(edge.length).toBe(3);
  for (const step of edge) expect(run(step)).toMatch(/blood-edge (?:plan|take) .*"\$CHANNEL"$/m);
});

test("phux gets its edge and its page, then its name, and Apple's signature after all that changes it", () => {
  const build = workflow("build-cli.yml");
  for (const name of ["build", "mac"]) {
    const all = steps(job(build, name));
    const at = (what: string, from = 0): number => {
      const found = all.findIndex((step, n) => n >= from && run(step).includes(what));
      expect([name, what, found >= 0]).toEqual([name, what, true]);
      return found;
    };
    const order = [
      at("blood-edge take"),
      at('build-name "$RUNNER_TEMP/phux-edge"'),
      at("blood-carried put page"),
      at("build-name target/release/phux"),
      at("build-release target"),
    ];
    if (name === "mac") {
      const last = order.at(-1) ?? 0;
      const taken = at("blood-carried take edge", last);
      const signed = at('--binaries "$RUNNER_TEMP/phux-edge"', taken);
      const back = at("blood-carried put edge", signed);
      const phux = at("--binaries target/release/phux", back);
      order.push(taken, signed, back, phux, at("cmp ", phux));
      // Nothing after the signature writes to it.
      for (const step of all.slice(phux + 1))
        expect(run(step)).not.toMatch(/blood-carried put|build-name|build-release target|--sign -/);
    }
    // No archive is packed of a phux without an edge, or of one that asks for a newer system.
    order.push(at("check-binary-portability.sh"), at("pack-release.sh"), at("blood-packed"));
    const packing = order.slice(-3);
    expect(packing).toEqual(packing.toSorted((a, b) => a - b));
    const making = order.slice(0, -3);
    expect(making).toEqual(making.toSorted((a, b) => a - b));
    for (const what of ["edge", "page"])
      expect(run(all[packing[0] ?? -1] ?? {})).toContain(`blood-carried take ${what}`);
  }
});

test("no secret comes to where the edge is compiled", () => {
  expect(read(".github/workflows/build-edge.yml")).not.toMatch(/secrets[.:]/);
  expect(job(workflow("build-cli.yml"), "edge")["secrets"]).toBeUndefined();
});

// One that this run compiled or took does: the packer asks it, and an attach is tried with it.
test("a published phux never runs in a job that has Apple's keys", () => {
  const build = workflow("build-cli.yml");
  const upgrades = Object.entries(jobs(build)).flatMap(([name, lane]) =>
    steps(lane)
      .filter((step) => run(step).includes("upgrade-published.sh"))
      .map((step) => [name, step["if"]]),
  );
  const condition =
    "env.TARGET != 'aarch64-unknown-linux-gnu' && " +
    "(!inputs.sign || runner.os != 'macOS' || env.KEYLESS) && hashFiles('tools/src/blood/upgrades.ts') != ''";
  expect(upgrades).toEqual(["build", "mac", "mac-upgrade"].map((name) => [name, condition]));
  // Neither the file, a step nor another job says that it has no keys.
  expect(read(".github/workflows/build-cli.yml").match(/KEYLESS\b/g)).toHaveLength(2);
  const upgrade = job(build, "mac-upgrade");
  expect(table(upgrade["env"])["KEYLESS"]).toBe("true");
  expect(JSON.stringify(upgrade)).not.toContain("secrets");
  // What people get waits for it, by the whole call.
  expect(needsOf(upgrade)).toEqual(["mac"]);
  expect(upgrade["if"]).toBe("inputs.sign && !inputs.built");
  expect(upgrade["continue-on-error"]).toBeUndefined();
});
