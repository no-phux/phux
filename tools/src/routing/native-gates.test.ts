// Exercise the actual admission/gate expressions, not a parallel policy model.
import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { capture } from "../lib/process.ts";
import { repoPath } from "../lib/repo.ts";
import { str, table, type Table } from "../lib/value.ts";
import {
  action,
  concurrencyGroup,
  evaluate as evaluateIn,
  job,
  jobs,
  needs,
  run,
  steps,
  uses,
  workflow,
  workflowNames,
  withInput,
} from "../policy/workflows.ts";
import { Classifier } from "./classify.ts";
import { runeMacosPlan } from "./rune-macos.ts";
import { LANES } from "./plan.ts";

/** The expression context: an unqualified run with auto-release on, overridable per case. */
function context(github: Table, extra: Table): Table {
  return {
    github,
    inputs: { qualify: false },
    vars: { RUNE_AUTO_RELEASE: "true" },
    cancelled: () => false,
    ...extra,
  };
}

const evaluate = (value: unknown, github: Table, extra: Table = {}): unknown =>
  evaluateIn(value, context(github, extra));

const group = (file: string, github: Table, extra: Table = {}): string =>
  concurrencyGroup(workflow(file), context(github, extra));

const push: Table = {
  event_name: "push",
  actor: "maintainer",
  repository: "no-phux/phux",
  ref: "refs/heads/main",
  ref_name: "main",
  sha: "a".repeat(40),
  event: {},
};

test("throwaway qualification CLIs skip interactive dev optimization", () => {
  expect(job(workflow("ci.yml"), "native")["env"]).toMatchObject({
    CARGO_PROFILE_DEV_OPT_LEVEL: "0",
  });
  const rune = workflow("rune-build.yml");
  expect(rune["env"]).toMatchObject({
    CARGO_INCREMENTAL: "0",
    CARGO_PROFILE_DEV_DEBUG: "0",
    CARGO_PROFILE_DEV_OPT_LEVEL: "0",
  });
  for (const name of [
    "linux-x86_64",
    "linux-aarch64",
    "macos",
    "ios-native",
    "ios-qualify",
    "ios-device",
  ]) {
    expect(job(rune, name)["env"]).toBeUndefined();
  }
});

test("desktop qualification reuses only the current checkout's simulator server", () => {
  const host = steps(action("rune-host"));
  const launch = host.find((step) => str(step["name"])?.startsWith("Launch the packaged app"));
  const select = run(launch ?? {}).split('archive="$(find')[0];
  const dir = mkdtempSync(repoPath("tools/.tmp-server-"));
  try {
    writeFileSync(join(dir, "phux"), "#!/bin/sh\nexit 0\n", { mode: 0o644 });
    const choose = (fixture: string) =>
      Bun.spawnSync(["bash", "-c", `cargo() { echo build; }\n${select}\necho "$phux"`], {
        cwd: repoPath("."),
        env: { ...process.env, FIXTURE: fixture },
        stdout: "pipe",
      })
        .stdout.toString()
        .trim();
    const local = `build\n${repoPath("target/debug/phux")}`;
    expect(choose("")).toBe(local);
    expect(choose(dir)).toBe(local);
    writeFileSync(join(dir, "phux.commit"), "stale\n");
    expect(choose(dir)).toBe(local);
    writeFileSync(join(dir, "phux.commit"), Bun.spawnSync(["git", "rev-parse", "HEAD"]).stdout);
    expect(choose(dir)).toBe(join(dir, "phux"));
    expect(Bun.spawnSync([join(dir, "phux")]).exitCode).toBe(0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("macOS tests the final archive's TMD through the ignored library adapter before upload", () => {
  const host = steps(action("rune-host"));
  const launch = host.find((step) => str(step["name"])?.startsWith("Launch the packaged app"));
  expect(launch?.["if"]).toBe("inputs.qualify == 'true'");
  const script = run(launch ?? {});
  expect(script.startsWith("set -euo pipefail\n")).toBe(true);
  expect(script.indexOf("cargo xtask qualify")).toBeLessThan(
    script.indexOf('if [[ "$(uname -s)" == Darwin ]]'),
  );
  for (const command of [
    'evidence="$RUNNER_TEMP/qualification/tmd-adapter"',
    'unpack="$RUNNER_TEMP/tmd-adapter-unpacked"',
    'ditto -x -k "$archive" "$unpack"',
    `app="$(find "$unpack" -maxdepth 1 -name 'Phux*.app' -print -quit)"`,
    'export TMD_TEST_BIN="$app/Contents/MacOS/tmd"',
    '--package phux-rune --lib --all-features "$filter"',
    '-- --ignored --exact --nocapture 2>&1 | tee "$evidence/adapter.log"',
    'grep -Fq "test $filter ... ok"',
    "test result: ok\\. 1 passed; 0 failed;",
    '"$evidence/context.log"',
    '"$evidence/tmd-VERSION.txt"',
    '"$evidence/sha256.txt"',
  ]) {
    expect(script).toContain(command);
  }
  expect(script).not.toContain("--release");
  expect(script).not.toContain("cargo xtask bundle-tmd");
  expect(host.indexOf(launch ?? {})).toBeLessThan(
    host.findIndex((step) => uses(step).startsWith("actions/upload-artifact@")),
  );
});

test("the adapter output guards reject zero tests and preserve Cargo failures in the log", () => {
  const script = run(
    steps(action("rune-host")).find((step) =>
      str(step["name"])?.startsWith("Launch the packaged app"),
    ) ?? {},
  );
  const guard = [
    script.split("\n")[0],
    script.slice(script.indexOf("filter=document_viewer"), script.lastIndexOf("\nfi")),
  ].join("\n");
  const directory = mkdtempSync(repoPath("tools/.tmp-tmd-adapter-"));
  const bin = join(directory, "bin");
  const filter = "document_viewer::tests::pinned_tmd_renders_markdown_through_the_actual_adapter";
  const passed = `test ${filter} ... ok\ntest result: ok. 1 passed; 0 failed;`;
  try {
    mkdirSync(bin);
    // Synthetic Cargo output only: never build Rust or launch a packaged app.
    writeFileSync(
      join(bin, "cargo"),
      '#!/bin/sh\nprintf "%s\\n" "$TMD_FAKE_OUTPUT"\nprintf "fixture stderr\\n" >&2\nexit "$TMD_FAKE_STATUS"\n',
      { mode: 0o755 },
    );
    for (const [output, status, expected] of [
      [passed, "0", 0],
      ["test result: ok. 0 passed; 0 failed;", "0", 1],
      [`test ${filter} ... ok\ntest result: ok. 0 passed; 0 failed;`, "0", 1],
      [passed.replace("1 passed", "2 passed"), "0", 1],
      [passed.replace("0 failed", "1 failed"), "0", 1],
      ["test another_test ... ok\ntest result: ok. 1 passed; 0 failed;", "0", 1],
      [passed, "7", 7],
      ["test result: FAILED. 0 passed; 1 failed;", "101", 101],
    ] as const) {
      const result = Bun.spawnSync(["bash", "-c", guard], {
        cwd: repoPath("."),
        env: {
          ...process.env,
          PATH: `${bin}:${process.env["PATH"] ?? ""}`,
          evidence: directory,
          TMD_FAKE_OUTPUT: output,
          TMD_FAKE_STATUS: status,
        },
        stdout: "pipe",
        stderr: "pipe",
      });
      expect([output, result.exitCode]).toEqual([output, expected]);
      const log = readFileSync(join(directory, "adapter.log"), "utf8");
      expect(log).toContain(output);
      expect(log).toContain("fixture stderr");
    }
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test.each(["ci.yml", "rune-macos.yml"])(
  "%s cannot replace pending native A with docs-only B",
  (file) => {
    const classifier = new Classifier();
    const a = runeMacosPlan(
      classifier.classify(["clients/rune/xtask/src/ios/build/tailnet/mod.rs"]),
      "push",
    );
    const b = runeMacosPlan(classifier.classify(["docs/install.md"]), "push");
    const newer = { ...push, sha: "b".repeat(40) };
    const admitted = new Map([
      [group(file, push), a],
      [group(file, newer), b],
    ]);
    expect(admitted.size).toBe(2);
    expect(admitted.get(group(file, push))).toMatchObject({ macos: true, ios: true });
    expect(admitted.get(group(file, newer))).toMatchObject({ macos: false, ios: false });
    expect(evaluate(table(workflow(file)["concurrency"])["cancel-in-progress"], push)).toBe(false);
  },
);

test("ci keys preserve repository and full-ref boundaries", () => {
  const file = "ci.yml";
  const dispatch = {
    ...push,
    event_name: "workflow_dispatch",
    ref: "refs/heads/foo-bar",
    ref_name: "foo-bar",
  };
  const pr = {
    ...push,
    event_name: "pull_request",
    head_ref: "foo-bar",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
  };
  // ci deliberately shares one ref group with pull request updates/dispatches.
  expect(group(file, pr)).toBe(group(file, dispatch));
  expect(group(file, pr)).not.toBe(group(file, { ...dispatch, ref: "refs/tags/foo-bar" }));
  const fork = {
    ...pr,
    head_ref: "bar",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux-foo" } } } },
  };
  expect(group(file, fork)).not.toBe(group(file, dispatch));
});

test("only rune-macos.yml publishes a check named rune-macos", () => {
  // GitHub uses a job's name, or its id when name is absent. A skipped caller
  // with either set to rune-macos posts that exact check and can mask the
  // real one. An unevaluated ${{ }} name is not a substitute for a real name.
  const found: string[] = [];
  for (const file of workflowNames()) {
    for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
      const display = str(lane["name"]);
      const published = display === undefined || display.includes("${{") ? id : display;
      const exact = published === "rune-macos" || id === "rune-macos" || display === "rune-macos";
      if (!exact) continue;
      if (file === "rune-macos.yml" && id === "rune-macos" && display === "rune-macos") continue;
      found.push(`${file} ${id} → ${display ?? id}`);
    }
  }
  expect(found).toEqual([]);
  for (const id of ["linux-x86_64", "linux-aarch64"] as const) {
    const name = str(job(workflow("rune-build.yml"), id)["name"]);
    expect(name?.includes("matrix.")).toBe(false);
    expect(name).toBe(id);
  }
});

test("the existing required ci check depends on real Apple qualification on the queue", () => {
  const ci = workflow("ci.yml");
  const apple = job(ci, "queue-apple");
  expect(str(apple["name"])).toBe("queue-apple");
  expect(uses(apple)).toBe("./.github/workflows/rune-macos.yml");
  // Only a release bot's PR waits on the macOS pool; main pushes qualify Apple.
  expect(str(apple["if"])).toContain("github.event_name == 'merge_group'");
  expect(str(apple["if"])).toContain("needs.plan.outputs.release_qualify == 'true'");
  expect(withInput(apple, "qualify")).toBe(true);
  expect(needs(job(ci, "ci"))).toContain("queue-apple");
  const mac = workflow("rune-macos.yml");
  expect(table(mac["on"])["workflow_call"]).toBeDefined();
  // Only ci calls the queue leg: no second standalone native queue build.
  expect(table(mac["on"])["merge_group"]).toBeUndefined();
  expect(table(mac["on"])["schedule"]).toEqual([{ cron: "47 11 * * *" }]);
  expect(table(mac["on"])["workflow_dispatch"]).toBeDefined();
});

test("only a release PR admits Apple, and the required child's concurrency stays apart from the cheap check", () => {
  const pr = {
    ...push,
    event_name: "pull_request",
    head_ref: "topic",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
  };
  const apple = job(workflow("ci.yml"), "queue-apple");
  for (const [release, rune, want] of [
    ["true", "true", true],
    ["false", "true", false],
    ["", "true", false],
    ["true", "false", false],
  ] as const) {
    expect(
      evaluate(apple["if"], pr, {
        needs: { plan: { outputs: { release_qualify: release, rune } } },
      }),
    ).toBe(want);
  }
  const mac = workflow("rune-macos.yml");
  const selected = { needs: { plan: { outputs: { macos: "true" } } } };
  expect(evaluate(job(mac, "build")["if"], pr, selected)).toBe(false);
  const required = { ...selected, inputs: { qualify: true } };
  expect(evaluate(job(mac, "build")["if"], pr, required)).toBe(true);
  expect(group("rune-macos.yml", pr, required)).not.toBe(group("rune-macos.yml", pr));
  expect(group("rune-macos.yml", pr, required)).not.toBe(group("ci.yml", pr));
  const prefixedFork = {
    ...pr,
    event: { pull_request: { head: { repo: { full_name: "required-no-phux/phux" } } } },
  };
  expect(group("rune-macos.yml", pr, required)).not.toBe(group("rune-macos.yml", prefixedFork));
  const requiredGroup = group("rune-macos.yml", pr, required);
  expect(requiredGroup).toContain("required:no-phux/phux:refs/heads/topic");
  expect(group("rune-macos.yml", prefixedFork)).toContain(
    "standalone:required-no-phux/phux:refs/heads/topic",
  );
  const forkDispatch = {
    ...pr,
    event_name: "workflow_dispatch",
    repository: "required-no-phux/phux",
    ref: "refs/heads/topic",
  };
  // The dispatch namespace keeps the same repository/ref suffix but never
  // shares a group with the fork's standalone pull request.
  expect(group("rune-macos.yml", forkDispatch)).toBe(
    "rune-macos-dispatch:required-no-phux/phux:refs/heads/topic",
  );
  expect(group("rune-macos.yml", prefixedFork)).toBe(
    "rune-macos-standalone:required-no-phux/phux:refs/heads/topic",
  );
  expect(group("rune-macos.yml", forkDispatch)).not.toBe(group("rune-macos.yml", prefixedFork));
  expect(requiredGroup).not.toBe(group("rune-macos.yml", forkDispatch));
});

test("Apple qualification grants no signing, release or provisioning authority", () => {
  const ci = workflow("ci.yml");
  const mac = workflow("rune-macos.yml");
  expect(ci["permissions"]).toEqual({ actions: "read", contents: "read" });
  expect(mac["permissions"]).toEqual({ actions: "read", contents: "read" });
  for (const caller of [job(ci, "queue-apple"), job(mac, "build")]) {
    expect(caller["secrets"]).toBeUndefined();
    expect(caller["permissions"]).toBeUndefined();
  }
  const fork = {
    ...push,
    event_name: "pull_request",
    ref: "refs/pull/42/merge",
    event: { pull_request: { head: { repo: { full_name: "fork/phux" } } } },
  };
  const signing = steps(action("rune-host")).filter((step) =>
    run(step).includes("sign-macos-desktop.sh"),
  );
  expect(signing).toHaveLength(2);
  for (const step of signing) {
    expect(
      evaluate(step["if"], fork, {
        inputs: { qualify: "true" },
        runner: { os: "macOS" },
        startsWith: (value: string, prefix: string) => value.startsWith(prefix),
      }),
    ).toBe(false);
  }
  const ios = ["ios-native", "ios-qualify", "ios-device"]
    .map((id) =>
      steps(job(workflow("rune-build.yml"), id))
        .map(run)
        .join("\n"),
    )
    .join("\n");
  expect(ios).not.toContain("package_ota.py");
  expect(ios).not.toContain("secrets.");
  expect(ios).not.toContain("--provision");
});

test("ci rejects a failed or cancelled native queue dependency", () => {
  const script = run(
    steps(job(workflow("ci.yml"), "ci")).find((step) =>
      run(step).includes("tools/main.ts ci-aggregate"),
    ) ?? {},
  );
  expect(needs(job(workflow("ci.yml"), "ci"))).toContain("queue-apple");
  for (const state of ["success", "failure", "cancelled", "skipped"]) {
    const proc = Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
      cwd: repoPath("."),
      env: {
        ...process.env,
        EVENT_NAME: "merge_group",
        RESULTS: JSON.stringify({
          ...Object.fromEntries(
            needs(job(workflow("ci.yml"), "ci")).map((id) => [id, { result: "skipped" }]),
          ),
          plan: {
            result: "success",
            outputs: Object.fromEntries(
              [...LANES, "rune_qualify", "release_qualify"].map((key) => [key, "false"]),
            ),
          },
          native: { result: "success" },
          icount: { result: "success" },
          "queue-apple": { result: state },
        }),
      },
      stdout: "ignore",
      stderr: "ignore",
    });
    expect([state, proc.exitCode]).toEqual([state, state === "success" ? 0 : 1]);
  }
});

test("the native aggregate cannot waive a selected build as skipped", () => {
  const script = run(steps(job(workflow("rune-macos.yml"), "rune-macos"))[0] ?? {});
  for (const [selected, state, exit] of [
    ["true", "success", 0],
    ["true", "skipped", 1],
    ["true", "failure", 1],
    ["true", "cancelled", 1],
    ["false", "skipped", 0],
  ] as const) {
    const proc = Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
      env: {
        ...process.env,
        RESULTS: JSON.stringify({
          plan: { result: "success", outputs: { macos: selected } },
          build: { result: state },
        }),
      },
      stdout: "ignore",
      stderr: "ignore",
    });
    expect([selected, state, proc.exitCode]).toEqual([selected, state, exit]);
  }
});

test("native completion reconciles drafts without running release-please a second time", () => {
  const release = workflow("release.yml");
  expect(table(table(release["on"])["workflow_run"])["workflows"]).toEqual(["ci", "rune-macos"]);
  const completed = {
    ...push,
    event_name: "workflow_run",
    event: {
      workflow_run: {
        name: "rune-macos",
        event: "push",
        head_branch: "main",
        conclusion: "success",
        head_repository: { full_name: "no-phux/phux" },
      },
    },
  };
  expect(evaluate(job(release, "plan")["if"], completed)).toBe(true);
  expect(evaluate(job(release, "release-please")["if"], completed)).toBe(false);
  const auto = workflow("rune-auto-release.yml");
  expect(table(table(auto["on"])["workflow_run"])["workflows"]).toEqual(["ci", "rune-macos"]);
  expect(evaluate(job(auto, "step")["if"], completed)).toBe(true);
  const ciCompleted = {
    ...completed,
    event: {
      workflow_run: {
        ...table(table(completed.event).workflow_run),
        name: "ci",
      },
    },
  };
  expect(evaluate(job(release, "release-please")["if"], ciCompleted)).toBe(true);
  for (const changed of [
    { event: "pull_request" },
    { head_branch: "topic" },
    { name: "unrelated" },
    { head_repository: { full_name: "fork/phux" } },
  ]) {
    const event = table(completed.event);
    const untrusted = {
      ...completed,
      event: {
        workflow_run: { ...table(event.workflow_run), ...changed },
      },
    };
    expect(evaluate(job(release, "plan")["if"], untrusted)).toBe(false);
    expect(evaluate(job(release, "release-please")["if"], untrusted)).toBe(false);
    expect(evaluate(job(auto, "step")["if"], untrusted)).toBe(false);
  }
  // Both tag consumers use the same fail-closed gate.
  expect(
    steps(job(workflow("rune-client.yml"), "preflight"))
      .map(run)
      .join("\n"),
  ).toContain("ci-green");
  expect(capture(["git", "show", "HEAD:clients/rune/xtask/src/release/train.rs"])).toContain(
    '"ci-green"',
  );
});
