// Every shipped build links phux's Blood engine, or says why it cannot (blood/engine/README.md).
import { Glob } from "bun";
import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";
import { readFileSync } from "node:fs";
import { repoPath, ROOT } from "../lib/repo.ts";
import { str, strings, table, type Table } from "../lib/value.ts";
import { action, job, jobs, run, steps, uses, workflow, workflowNames } from "./workflows.ts";

const ENGINE = "./.github/actions/blood-engine";
/** The jobs of blood.yml that say whether a commit is good. */
const JUDGES = [
  "engine",
  "tests",
  "tests-x86",
  "client",
  "terminal",
  "app-tests",
  "desktop",
  "windows",
  "rune",
  "rest",
];
/** Those that go on after phux and its app are out. What is red there opens the issue. */
const AFTER = ["rune", "rest", "desktop"];
const needsOf = (lane: Table): string[] =>
  typeof lane["needs"] === "string" ? [lane["needs"]] : strings(lane["needs"]);
const read = (path: string): string => readFileSync(repoPath(path), "utf8");

test("the Linux and iOS jobs have the engine before they compile the app", () => {
  const build = workflow("rune-build.yml");
  for (const [name, body] of [
    ["rune-host", steps(action("rune-host"))],
    ["ios-native", steps(job(build, "ios-native"))],
    ["ios-device", steps(job(build, "ios-device"))],
  ] as const) {
    const engine = body.findIndex((step) => uses(step) === ENGINE);
    // The Linux dependency step compiles only the xtask, which has no engine.
    const compiles = body.findIndex((step) =>
      /cargo (clippy|check|test|xtask|build --locked -p phux)/.test(run(step)),
    );
    expect([name, engine >= 0, engine < compiles]).toEqual([name, true, true]);
    expect([name, body[engine]?.["if"]]).toEqual([name, undefined]);
    expect([name, body[engine]?.["continue-on-error"]]).toEqual([name, undefined]);
  }
});

test("every caller of the phone build may find an earlier run's compiler", () => {
  const granted = { actions: "read", contents: "read" };
  expect(workflow("rune-build.yml")["permissions"]).toEqual(granted);
  const callers = workflowNames().flatMap((file) =>
    Object.values(jobs(workflow(file)))
      .filter((lane) => lane["uses"] === "./.github/workflows/rune-build.yml")
      .map((lane) => [file, lane["permissions"] ?? workflow(file)["permissions"]] as const),
  );
  expect(callers.length).toBeGreaterThan(0);
  for (const [file, permissions] of callers) {
    expect([file, str(table(permissions)["actions"])]).toEqual([file, "read"]);
  }
});

test("phone transports do not pull in the desktop renderer", () => {
  for (const dir of ["android", "ios/bridge"]) {
    const manifest = read(`clients/rune/${dir}/Cargo.toml`);
    expect(manifest).toContain("phux-client-runtime =");
    expect(manifest).not.toMatch(/^(phux-rune|rune|wgpu|libghostty-vt-sys)\s*=/m);
  }
});

test("the Android kit's web module is built with the clang of the one that ships", () => {
  const clang = (body: Table[]): string[] =>
    body.flatMap((step) => run(step).match(/^.*\b(?:clang-\d+ lld-\d+|BLOOD_CC=).*$/gm) ?? []);
  const ships = clang(steps(action("blood-engine")));
  expect(ships.length).toBe(2);
  const kit = steps(job(workflow("rune-android.yml"), "android"));
  expect(clang(kit)).toEqual(ships);
  // A step sees only what an earlier one set.
  const at = (part: string): number => kit.findIndex((step) => run(step).includes(part));
  expect(at("BLOOD_CC=")).toBeLessThan(at("cargo xtask android build"));
});

test("Blood's newest commit holds nothing back, and moves the pin only when all of it passed", () => {
  const blood = workflow("blood.yml");
  const bloods = workflow("blood-tip.yml");
  const tip = job(bloods, "tip");
  // All that tries the tip leaves the run green.
  for (const [id, lane] of Object.entries(jobs(bloods)).filter(([, lane]) => !("uses" in lane))) {
    expect([id, lane["continue-on-error"]]).toEqual([id, true]);
  }
  // Every other job counts, and none but one waits for the tip.
  for (const [id, lane] of Object.entries(jobs(blood))) {
    expect([id, lane["continue-on-error"]]).toEqual([id, undefined]);
    expect([id, needsOf(lane).includes("tip")]).toEqual([id, ["roll", "report"].includes(id)]);
  }
  const rolls = needsOf(job(blood, "roll"));
  expect(JUDGES.filter((id) => !rolls.includes(id))).toEqual([]);
  expect(str(job(blood, "roll")["if"])).toContain("needs.tip.outputs.compilers == 'true'");
  const both = readFileSync(repoPath(".github/workflows/blood-tip.yml"), "utf8");
  for (const system of ["linux", "macos"]) {
    expect(both).toContain(`jobs.compilers.outputs.${system} == 'true'`);
  }
  // A failure is hidden from `needs`, so the commit has to come from the last step.
  expect(table(tip["outputs"])["tip"]).toBe("${{ steps.passed.outputs.commit }}");
  const body = steps(tip);
  expect(body.at(-1)?.["id"]).toBe("passed");
  expect(body.at(-1)?.["if"]).toBeUndefined();
  expect(str(job(blood, "roll")["if"])).toContain("needs.tip.outputs.tip != ''");
  // The desktop app changes Blood's window kit, and no other lane sees that a new one no longer fits.
  for (const part of ["desk-patches", "desk build", "desk test"]) {
    expect(body.some((step) => (str(step["run"]) ?? "").includes(part))).toBe(true);
  }
  // A job that ran out of time would turn the run red, so the steps give up first.
  const limits = body.map((step) => Number(step["timeout-minutes"] ?? 0));
  expect(limits.reduce((sum, each) => sum + each, 0)).toBeLessThan(Number(tip["timeout-minutes"]));
});

test("a failure of any job on main opens an issue, and a report that fails turns nothing red", () => {
  const report = job(workflow("blood-report.yml"), "issue");
  expect(report["continue-on-error"]).toBe(true);
  const all = jobs(workflow("blood.yml"));
  const others = Object.keys(all).filter((id) => id !== "report");
  expect(needsOf(job(workflow("blood.yml"), "report")).toSorted()).toEqual(others.toSorted());
});

test("next is built beside the tests and published after those that judge it", () => {
  const blood = workflow("blood.yml");
  const publish = job(blood, "publish");
  const waits = needsOf(publish);
  // The app has a publish of its own, which waits for its tests.
  const judges = JUDGES.filter((id) => !["app-tests", "windows", ...AFTER].includes(id));
  expect([...judges, "cli", "cli-mac"].filter((id) => !waits.includes(id))).toEqual([]);
  // The issue names those that come later.
  const about = str(table(job(blood, "report")["with"])["about"]) ?? "";
  for (const name of ["rune", "rest", "scripts"]) expect(about).toContain(name);
  // A job that the change did not need is skipped, one that failed or was stopped holds it back.
  expect(publish["if"]).toContain(
    "!failure() && !cancelled() && !contains(needs.*.result, 'cancelled') && github.ref == 'refs/heads/main'",
  );
  expect(needsOf(job(blood, "cli"))).toEqual(["plan", "engine"]);
  // A Mac builds its own engine, and is what everybody waits for.
  expect(needsOf(job(blood, "cli-mac"))).toEqual(["plan"]);
  // They wait in turn, and none cancels another's publish.
  expect(table(publish["concurrency"])["group"]).toBe("next-next");
  expect(table(publish["concurrency"])["queue"]).toBe("max");
  // Nothing on main is stopped halfway.
  expect(table(blood["concurrency"])["cancel-in-progress"]).toBe(
    "${{ github.ref != 'refs/heads/main' }}",
  );
});

test("a landing takes what a candidate built, on main alone, and does everything else itself", () => {
  const blood = workflow("blood.yml");
  const plan = steps(job(blood, "plan"));
  const taking = plan.filter((step) => step["id"] === "built");
  expect(taking.map((step) => [step["uses"], step["if"]])).toEqual([
    [
      "./.github/actions/blood-built",
      "steps.release.outputs.phux == 'true' && github.ref == 'refs/heads/main' && vars.BLOOD_BUILT != 'off'",
    ],
  ]);
  expect(table(job(blood, "plan")["outputs"])["built"]).toBe("${{ steps.built.outputs.run }}");
  expect(job(blood, "cli")["if"]).toBe(
    "needs.plan.outputs.release == 'true' && needs.plan.outputs.built == ''",
  );
  expect(job(blood, "cli-mac")["if"]).toBe("needs.plan.outputs.release == 'true'");
  for (const id of ["cli-mac", "desk"]) {
    expect([id, table(job(blood, id)["with"])["built"]]).toEqual([
      id,
      "${{ needs.plan.outputs.built != '' }}",
    ]);
  }
  // The run counts only once every file of it is here.
  const taken = action("blood-built");
  expect(table(table(taken["outputs"])["run"])["value"]).toBe("${{ steps.all.outputs.run }}");
  expect(steps(taken).at(-1)?.["id"]).toBe("all");
  // The proof leaves nothing out.
  expect(JSON.stringify(jobs(workflow("desk-proof.yml")))).not.toContain("inputs.built");
});

test("a run writes down what it proved even when another job failed, and from every judge", () => {
  const passed = job(workflow("blood.yml"), "passed");
  // Nothing waits for the counts or the lint, but each judge's result is recorded for the next run.
  expect(needsOf(passed).toSorted()).toEqual(["plan", "counts", "lint", ...JUDGES].toSorted());
  const condition = str(passed["if"]) ?? "";
  expect(condition).toContain("!cancelled()");
  expect(condition).toContain("needs.plan.result == 'success'");
  expect(condition).toContain("needs.plan.outputs.engine == 'true'");
  expect(condition).not.toContain("!failure()");
  const engines = str(table(passed["with"])["engines"]) ?? "";
  expect(engines).toContain("needs.engine.result == 'success'");
  expect(engines).toContain("!contains(needs.*.result, 'failure')");
  expect(engines).toContain("!contains(needs.*.result, 'cancelled')");
  // The failed run still uploads its proof, without downloading engines it may not publish.
  const writer = job(workflow("blood-passed.yml"), "write");
  const download = steps(writer).find((step) =>
    uses(step)?.startsWith("actions/download-artifact@"),
  );
  expect(download?.["if"]).toBe("inputs.engines");
  for (const [id, lane] of Object.entries(jobs(workflow("blood.yml")))) {
    expect([id, needsOf(lane).includes("passed")]).toEqual([id, id === "report"]);
  }
  // A failed run's partial record is not publication: the gates that publish and roll still pass
  // only when every job they need succeeded.
  for (const id of ["publish", "publish-quick", "roll"]) {
    const gate = str(job(workflow("blood.yml"), id)["if"]) ?? "";
    expect(gate).toContain("!failure() && !cancelled()");
  }
});

test("phux and the desktop app go out together or not at all, and the app is tried with the phux of its run", () => {
  const blood = workflow("blood.yml");
  const app = ["app-tests", "desktop", "windows", "desk", "desk-proof", "desk-quick"];
  for (const [id, lane] of Object.entries(jobs(blood))) {
    const waits = needsOf(lane).some((each) => app.includes(each));
    // `roll` moves the compiler for all of them, and `report` tells of any that failed.
    // `passed` writes down what there was, and nothing waits for it.
    const may = /^(desk-(proof|quick)|publish|publish-quick|roll|report|passed)$/.test(id);
    expect([id, waits]).toEqual([id, may]);
  }
  expect(needsOf(job(blood, "desk"))).toEqual(["plan"]);
  const publish = job(blood, "publish");
  for (const each of [
    "tests",
    "client",
    "app-tests",
    "desktop",
    "windows",
    "cli-mac",
    "desk-proof",
  ])
    expect(needsOf(publish)).toContain(each);
  expect(publish["with"]).toEqual({
    phux: "${{ needs.plan.outputs.release == 'true' }}",
    app: "${{ needs.plan.outputs.desk == 'true' && vars.BLOOD_DESKTOP == 'on' }}",
    built: "${{ needs.plan.outputs.built }}",
  });
  // The quick way is for a push of the app alone, never beside the other, and after its tests all the same.
  const quick = job(blood, "publish-quick");
  expect(needsOf(quick)).toEqual(["plan", "engine", "app-tests", "desk", "desk-quick"]);
  for (const way of [publish, quick]) {
    expect(way["uses"]).toBe("./.github/workflows/blood-publish.yml");
  }
  expect(quick["with"]).toEqual({ app: true });
  // Else an app would go out alone while a phux that changed before it was held back.
  const outputs = table(job(blood, "plan")["outputs"]);
  expect(outputs["quick"]).toContain("&& steps.release.outputs.phux != 'true'");
  expect(str(publish["if"])).toContain("needs.plan.outputs.quick != 'true'");
  // Each has a proof of its own, and only one of the two proofs runs.
  expect(str(quick["if"])).toContain("needs.desk-quick.result == 'success'");
  expect(str(publish["if"])).toContain("needs.desk-proof.result == 'success'");
  const early = job(blood, "desk-quick");
  expect(needsOf(early)).toEqual(["plan", "desk"]);
  expect(early["if"]).toBe("needs.plan.outputs.quick == 'true'");
  const proof = job(blood, "desk-proof");
  expect(needsOf(proof)).toEqual(["plan", "desk", "cli", "cli-mac"]);
  expect(proof["if"]).toBe(
    "${{ !failure() && !cancelled() && needs.desk.result == 'success' && needs.plan.outputs.quick != 'true' }}",
  );
  expect(table(early["with"])).toEqual({ ...table(proof["with"]), phux: false });
  expect(table(proof["with"])["phux"]).toBe("${{ needs.plan.outputs.release == 'true' }}");
  for (const way of [publish, quick]) {
    for (const part of ["!failure()", "== 'refs/heads/main'"])
      expect(str(way["if"])).toContain(part);
    expect(way["concurrency"]).toEqual(publish["concurrency"]);
  }
});

/** Whether `publish` starts after these outputs of `plan` and these green jobs, when nothing failed. */
function publishes(plan: Record<string, string>, green: string[]): boolean {
  const gate = str(job(workflow("blood.yml"), "publish")["if"]) ?? "";
  const asked = gate
    .replace(/^\$\{\{|\}\}$/g, "")
    .replace(/!(failure|cancelled)\(\)|!contains\([^)]*\)|github\.ref == '[^']*'/g, "true")
    .replace(/needs\.plan\.outputs\.(\w+)/g, (_, name: string) => JSON.stringify(plan[name] ?? ""))
    .replace(/needs\.([\w-]+)\.result/g, (_, id: string) =>
      JSON.stringify(green.includes(id) ? "success" : "skipped"),
    );
  expect(asked).toMatch(/^(?:"\w*"|'\w*'|true|[\s()&|]|[!=]=)+$/);
  return runInNewContext(asked) === true;
}

test("what has changed of phux and the app goes out whole, and never a half of it", () => {
  const [phux, app] = [
    ["cli", "cli-mac"],
    ["desk", "desk-proof"],
  ];
  const both = { release: "true", desk: "true" };
  expect(publishes(both, [...phux, ...app])).toBe(true);
  for (const missing of [...phux, ...app])
    expect([
      missing,
      publishes(
        both,
        [...phux, ...app].filter((id) => id !== missing),
      ),
    ]).toEqual([missing, false]);
  expect(publishes({ release: "true", desk: "false" }, phux)).toBe(true);
  expect(publishes({ release: "false", desk: "true" }, app)).toBe(true);
  // ci.yml's program for Linux takes the place of `cli`.
  expect(publishes({ ...both, built: "7" }, ["cli-mac", ...app])).toBe(true);
  // Nothing to give out, and an app that goes the quick way.
  expect(publishes({ release: "false", desk: "false" }, [])).toBe(false);
  expect(publishes({ release: "false", desk: "true", quick: "true" }, app)).toBe(false);
});

test("a job that was cancelled or ran out of time holds back whoever publishes", () => {
  const blood = workflow("blood.yml");
  // These have to have succeeded, so nothing below them can be missed.
  const must = (id: string, gate: string): boolean =>
    gate.includes(`needs.${id}.result == 'success'`);
  for (const id of ["publish", "publish-quick", "roll"]) {
    const gate = str(job(blood, id)["if"]) ?? "";
    expect(gate).toContain("!failure() && !cancelled() && !contains(needs.*.result, 'cancelled')");
    // What waits for a cancelled job is skipped, as is what nobody wants. So each job below is asked itself.
    const direct = needsOf(job(blood, id));
    const below = direct
      .filter((each) => !must(each, gate))
      .flatMap((each) => needsOf(job(blood, each)));
    expect([id, below.filter((each) => !direct.includes(each))]).toEqual([id, []]);
  }
});

test("a phux with the same Rust is taken in the place of compiling, and all else is done to it again", () => {
  const build = workflow("build-cli.yml");
  for (const name of ["build", "mac"]) {
    const all = steps(job(build, name));
    const at = (what: string): number => {
      const found = all.flatMap((step, n) => (run(step).includes(what) ? [n] : []));
      expect([name, what, found.length > 0]).toEqual([name, what, true]);
      return found[0] ?? -1;
    };
    const taking = at("blood-same-rust take");
    expect(all[taking]?.["if"]).toBe(
      "inputs.channel != 'stable' && !inputs.built && hashFiles('tools/src/blood/same-rust.ts') != ''",
    );
    const compiling = at("build-release-binaries.sh");
    expect(all[compiling]?.["if"]).toBe("${{ !inputs.built && !env.SAME_RUST }}");
    // It is kept as it was compiled: before Apple's signature, and only when it was compiled here.
    const kept = all[at("blood-same-rust keep")];
    expect(kept?.["if"]).toBe("steps.same.outcome == 'success' && steps.same.outputs.run == ''");
    const after = ["check-binary-portability.sh", "pack-release.sh", "blood-packed"];
    if (name === "mac") after.unshift("blood-carried take", "sign-macos-desktop.sh --binaries");
    const order = [taking, compiling, at("blood-same-rust keep"), ...after.map(at)];
    expect(order).toEqual(order.toSorted((a, b) => a - b));
    // Nothing that comes after asks where phux is from.
    for (const step of all.slice(at(after[0] ?? ""))) {
      expect(JSON.stringify(step)).not.toMatch(/SAME_RUST|steps\.same/);
    }
  }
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
    "(inputs.channel != 'stable' || env.KEYLESS) && env.TARGET != 'aarch64-unknown-linux-gnu' && " +
    "(!inputs.sign || runner.os != 'macOS' || env.KEYLESS) && hashFiles('tools/src/blood/upgrades.ts') != ''";
  expect(upgrades).toEqual(["build", "mac", "mac-upgrade"].map((name) => [name, condition]));
  // Neither the file, a step nor another job says that it has no keys.
  expect(read(".github/workflows/build-cli.yml").match(/KEYLESS\b/g)).toHaveLength(3);
  const upgrade = job(build, "mac-upgrade");
  expect(table(upgrade["env"])["KEYLESS"]).toBe("true");
  expect(JSON.stringify(upgrade)).not.toContain("secrets");
  // What people get waits for it, by the whole call.
  expect(needsOf(upgrade)).toEqual(["mac"]);
  expect(upgrade["if"]).toBe("inputs.sign");
  expect(upgrade["continue-on-error"]).toBeUndefined();
});

test("only main signs and publishes", () => {
  const blood = workflow("blood.yml");
  expect(str(job(blood, "publish")["if"])).toContain("github.ref == 'refs/heads/main'");
  for (const id of ["cli-mac", "desk"]) {
    const secrets = Object.entries(table(job(blood, id)["secrets"]));
    expect(secrets.length).toBe(5);
    for (const [name, value] of secrets) {
      expect(value).toBe(`\${{ github.ref == 'refs/heads/main' && secrets.${name} || '' }}`);
    }
    expect(table(job(blood, id)["with"])["sign"]).toBe("${{ github.ref == 'refs/heads/main' }}");
  }
  // The clock does no more than start blood.yml on main, from whichever branch.
  const next = workflow("next.yml");
  expect(Object.keys(jobs(next))).toEqual(["clock", "blood"]);
  expect(next["permissions"]).toEqual({ actions: "read" });
  expect(steps(job(next, "blood")).map(run)).toEqual(["gh workflow run blood.yml --ref main"]);
  // The switch may go off while the app is built.
  expect(table(job(blood, "publish")["with"])["app"]).toContain("vars.BLOOD_DESKTOP == 'on'");
  expect(job(blood, "publish-quick")["if"]).toContain("vars.BLOOD_DESKTOP == 'on'");
  // Nothing for Linux is signed by Apple, and what tries the app has no secrets.
  expect(job(blood, "cli")["secrets"]).toBeUndefined();
  expect(job(blood, "desk-proof")["secrets"]).toBeUndefined();
  // A release that somebody downloads is always signed.
  expect(table(job(workflow("release.yml"), "cli-build")["with"])["sign"]).toBeUndefined();
});

test("the app's own tests start no phux, so a new setting never waits for a published one", () => {
  const given = steps(job(workflow("blood-desktop.yml"), "app")).filter((step) =>
    /phux/.test(`${run(step)} ${JSON.stringify(step["with"] ?? "")}`),
  );
  expect(given.length).toBeGreaterThan(1);
  for (const step of given) {
    expect([step["name"] ?? step["uses"], step["if"]]).toEqual([
      expect.anything(),
      expect.stringContaining("inputs.part != 'tests'"),
    ]);
  }
  const files = [...new Glob("blood/{client,desktop}/**/*_tests.blood").scanSync(ROOT)];
  expect(files.length).toBeGreaterThan(50);
  const starts = /\b(?:sh|command)\("(?:[^"]*[;&|(] *)?phux\b/;
  expect('let said = sh("cd /x; phux config check")?').toMatch(starts);
  expect(files.filter((path) => starts.test(read(path)))).toEqual([]);
});
