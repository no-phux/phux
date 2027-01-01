// Every shipped build links phux's Blood engine, or says why it cannot (blood/engine/README.md).
import { Glob } from "bun";
import { expect, test } from "bun:test";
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
  "judge",
  "app-tests",
  "desktop",
  "windows",
  "rune",
  "rest",
];
/** Those that go on after phux and its app are out. What is red there opens the issue. */
const AFTER = ["rune", "rest", "desktop", "judge"];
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

test("the server in Blood says the version of the workspace, and a release moves both", () => {
  const SERVER = "blood/server/host.blood";
  const workspace = /^\[workspace\.package\]\nversion = "([^"]+)"/m.exec(read("Cargo.toml"))?.[1];
  const said = /^pub const VERSION: str = "([^"]+)" \/\/ x-release-please-version$/m;
  expect(workspace).toBeDefined();
  expect(said.exec(read(SERVER))?.[1]).toBe(workspace);
  const config = table(JSON.parse(read("release-please-config.json")));
  const root = table(table(config["packages"])["."]);
  expect(root["extra-files"]).toContainEqual({ type: "generic", path: SERVER });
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

test("the blood channel is built beside the tests and published after those that judge it", () => {
  const blood = workflow("blood.yml");
  const publish = job(blood, "publish");
  const waits = needsOf(publish);
  // The app has a publish of its own, which waits for its tests.
  const judges = JUDGES.filter((id) => !["app-tests", "windows", ...AFTER].includes(id));
  expect([...judges, "cli", "cli-mac"].filter((id) => !waits.includes(id))).toEqual([]);
  // The issue names those that come later.
  const about = str(table(job(blood, "report")["with"])["about"]) ?? "";
  for (const name of ["rune", "rest", "judge", "scripts"]) expect(about).toContain(name);
  // A job that the change did not need is skipped, one that failed or was stopped holds it back.
  expect(publish["if"]).toBe(
    "${{ !failure() && !cancelled() && !contains(needs.*.result, 'cancelled') && github.ref == 'refs/heads/main' && (needs.cli.result == 'success' || needs.plan.outputs.built != '') && needs.cli-mac.result == 'success' }}",
  );
  expect(needsOf(job(blood, "cli"))).toEqual(["plan", "engine"]);
  // A Mac builds its own engine, and is what everybody waits for.
  expect(needsOf(job(blood, "cli-mac"))).toEqual(["plan"]);
  // next.yml publishes the same channel.
  expect(table(publish["concurrency"])["group"]).toBe("next-blood");
  // They wait in turn, and none cancels another's publish.
  for (const owner of [publish, workflow("next.yml")]) {
    expect(table(owner["concurrency"])["queue"]).toBe("max");
  }
  // A push waits for no other run before that.
  expect(table(blood["concurrency"])["group"]).toBe(
    "blood-${{ github.ref }}-${{ github.event_name == 'push' && github.sha || '' }}",
  );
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
  for (const id of ["publish", "publish-desk", "publish-quick", "roll"]) {
    const gate = str(job(workflow("blood.yml"), id)["if"]) ?? "";
    expect(gate).toContain("!failure() && !cancelled()");
  }
});

test("the desktop app never holds the client up, and is tried with the phux of its run", () => {
  const blood = workflow("blood.yml");
  const app = [
    "app-tests",
    "desktop",
    "windows",
    "desk",
    "desk-proof",
    "desk-quick",
    "publish-desk",
  ];
  for (const [id, lane] of Object.entries(jobs(blood))) {
    const waits = needsOf(lane).some((each) => app.includes(each));
    // `roll` moves the compiler for all of them, and `report` tells of any that failed.
    // `passed` writes down what there was, and nothing waits for it.
    const may = /^(desk-(proof|quick)|publish-(desk|quick)|roll|report|passed)$/.test(id);
    expect([id, waits]).toEqual([id, may]);
  }
  expect(needsOf(job(blood, "desk"))).toEqual(["plan"]);
  const publish = job(blood, "publish-desk");
  expect(needsOf(publish)).toEqual(
    "plan engine client app-tests windows desk desk-proof".split(" "),
  );
  // The quick way is for a push of the app alone, never beside the other, and after its tests all the same.
  const quick = job(blood, "publish-quick");
  expect(needsOf(quick)).toEqual(["plan", "engine", "app-tests", "desk", "desk-quick"]);
  for (const way of [publish, quick]) {
    expect(way["uses"]).toBe("./.github/workflows/blood-publish.yml");
    expect(way["with"]).toEqual({ what: "app" });
  }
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
    for (const part of ["!failure()", "== 'refs/heads/main'", "vars.BLOOD_DESKTOP == 'on'"])
      expect(str(way["if"])).toContain(part);
    expect(way["concurrency"]).toEqual(job(blood, "publish")["concurrency"]);
  }
});

test("a job that was cancelled or ran out of time holds back whoever publishes", () => {
  const blood = workflow("blood.yml");
  // These have to have succeeded, so nothing below them can be missed.
  const must = (id: string, gate: string): boolean =>
    gate.includes(`needs.${id}.result == 'success'`);
  for (const id of ["publish", "publish-desk", "publish-quick", "roll"]) {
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
  // Everything in next.yml waits for its clock, which a branch does not get past.
  const next = workflow("next.yml");
  expect(str(job(next, "clock")["if"])).toBe("github.ref == 'refs/heads/main'");
  for (const id of ["blood", "plan"]) {
    expect(needsOf(job(next, id))).toEqual(["clock"]);
    expect(job(next, id)["if"]).toContain("needs.clock.outputs.go == 'true'");
  }
  for (const id of ["cli", "publish", "desk", "desk-proof", "publish-desk"]) {
    expect(needsOf(job(next, id))).toContain("plan");
  }
  // The switch may go off while the app is built.
  for (const file of [blood, next]) {
    expect(job(file, "publish-desk")["if"]).toContain("vars.BLOOD_DESKTOP == 'on'");
  }
  // Nothing for Linux is signed by Apple, and what tries the app has no secrets.
  expect(job(blood, "cli")["secrets"]).toBeUndefined();
  expect(job(blood, "desk-proof")["secrets"]).toBeUndefined();
  // A release that somebody downloads is always signed.
  for (const [file, id] of [
    ["next.yml", "cli"],
    ["release.yml", "cli-build"],
  ] as const) {
    expect(table(job(workflow(file), id)["with"])["sign"]).toBeUndefined();
  }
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
