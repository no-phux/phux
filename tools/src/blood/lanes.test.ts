import { APART_OF_TESTS } from "./same-rust.ts";
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { isQuick, lanes, only, stale } from "./lanes.ts";
import { PARTIAL } from "./past-runs.ts";
import { NOTHING, without, type Proof } from "./proof.ts";
import { readSuites } from "./suites.ts";

const chosen = (paths: string[] | undefined, released = false): string =>
  Object.entries(lanes(paths, released))
    .flatMap(([name, value]) => (value === true ? [name] : []))
    .join(" ");

test("a change runs only the jobs that it can break", () => {
  expect(chosen(["blood/client/src/app.blood"])).toBe("client desktop engine");
  expect(chosen(["blood/dev/bench.blood"])).toBe("client desktop engine");
  expect(chosen(["blood/desktop/app/app.blood"])).toBe("desktop engine");
  expect(chosen(["tools/src/blood/live.ts", "docs/install.md"])).toBe("client engine");
  expect(chosen(["docs/install.md"])).toBe("");
  expect(chosen([".github/workflows/blood-client.yml"])).toBe("client engine");
  expect(chosen(["clients/rune/src/main.rs"])).toBe("rune engine");
  expect(chosen(["crates/phux-protocol/src/lib.rs"])).toBe("pool client judge rune e2e engine");
  // The iPhone app takes its colours as files, which a change of them writes again.
  expect(chosen(["clients/rune/ios/Assets/AccentColor.colorset/Contents.json"])).toContain("rune");
  // The desktop app does not compile the server.
  expect(chosen(["crates/phux-server/src/lib.rs"])).toBe("pool client judge e2e engine");
});

test("Blood's window tests run for another Blood and a changed patch, and for nothing else of the app", () => {
  expect(chosen([".config/blood-toolchain.json"])).toContain("windows");
  expect(chosen(["blood/desktop/patches/0001-a.patch"])).toBe("desktop windows engine");
  expect(chosen(["blood/desktop/main.blood"])).toBe("desktop engine");
});

test("a round of the desktop app alone waits neither for phux's programs nor for the rest", () => {
  const app = ["blood/desktop/app/app.blood", "blood/desktop/main.blood", "docs/install.md"];
  expect(lanes(app, true)).toMatchObject({ pool: false, pool_x86: false, e2e: false, rest: "" });
});

test("a candidate's tests on x86_64 can be asked for alone, with phux's programs", () => {
  const one = only(lanes(undefined, false), ["pool_x86"]);
  expect(one).toMatchObject({ pool: false, pool_x86: true, e2e: true, rest: "" });
  expect(one).toMatchObject({ client: false, desktop: false, unit_mode: "workspace" });
});

test("the engine, an unknown path and no known base run everything", () => {
  const all = "pool pool_x86 client judge desktop windows rune e2e engine";
  // The counts do not hold back a push.
  expect(chosen(undefined)).toBe(all.replace("rune", "rune counts"));
  expect(chosen(["blood/engine/grid/grid.blood"])).toBe(all.replace(" windows", ""));
  expect(chosen([".config/blood-toolchain.json"])).toBe(all);
  expect(chosen(["nobody/knows.this"])).toBe("pool client judge rune e2e engine");
  // Another processor passes structs differently.
  expect(chosen(["crates/phux-vt/src/lib.rs"])).toContain("pool_x86");
});

test("a push to main leaves to ci.yml what that tries of it", () => {
  const beside = (paths: string[] | undefined) => lanes(paths, false, true);
  expect(beside(["clients/rune/src/main.rs", "plugins/nvim/src/main.rs"])).toMatchObject({
    rune: false,
    rest: "",
  });
  const protocol = ["crates/phux-protocol/src/lib.rs"];
  expect(beside(protocol)).toEqual({ ...lanes(protocol, false), rune: false });
  // ci.yml does not try the phone client on a new engine, and no other job starts from blood-rest.yml.
  expect(beside(["blood/engine/grid/grid.blood"]).rune).toBe(true);
  expect(beside([".github/workflows/blood-rest.yml"]).rest).toBe("integrations server-mac");
  expect(beside(undefined)).toMatchObject({
    rune: true,
    rest: "integrations server-mac",
    counts: false,
  });
});

test("a change of one test runs that test", () => {
  const one = lanes(["crates/phux/tests/far_links.rs"], false);
  expect(one).toMatchObject({ pool: true, pool_x86: false, client: false, unit_mode: "narrow" });
  expect(one.unit_targets).toContain("phux:far_links");
  // It starts none of phux's programs.
  expect(one.e2e).toBe(false);
  expect(lanes(["crates/phux/tests/upload_e2e.rs"], false).e2e).toBe(true);
  // The client is judged by these.
  for (const name of ["terminal_e2e", "server"])
    expect(lanes([`crates/phux/tests/${name}.rs`], false).client).toBe(true);
});

test("the jobs in a file of their own run when it changes", () => {
  const by = (name: string) => lanes([`.github/workflows/blood-${name}.yml`], false);
  expect(by("terminal")).toMatchObject({ client: true, pool: false, rune: false });
  expect(by("rune")).toMatchObject({ rune: true, client: false, pool: false });
  expect(by("judge")).toMatchObject({ judge: true, client: false, pool: false });
});

test("a change of the pool's own jobs runs all of the pool", () => {
  const pool = ".github/workflows/blood-pool.yml";
  for (const paths of [[pool], [pool, "crates/phux/tests/far_links.rs"]]) {
    expect(chosen(paths)).toBe("pool pool_x86 client judge e2e engine");
    expect(lanes(paths, false)).toMatchObject({ unit_mode: "workspace", unit_targets: "" });
  }
});

test("the server and the command line in Blood are judged for what they are made of and judged by", () => {
  const whole = { judge: true, unit_mode: "workspace", unit_targets: "" };
  for (const path of [
    "blood/server/loop.blood",
    "blood/cli/main.blood",
    "blood/words/words.blood",
    "crates/phux-edge/src/lib.rs",
    "crates/phux-pairing/src/main.rs",
    "crates/phux-protocol/src/lib.rs",
    "crates/phux/tests/server/page.rs",
    "crates/phux/tests/git_e2e.rs",
    "tools/src/blood/server-judge-edge.toml",
    "tools/src/blood/cli-judge.toml",
    ".github/workflows/blood-judge.yml",
  ])
    expect([path, lanes([path], false)]).toMatchObject([path, whole]);
  for (const path of ["blood/desktop/main.blood", "blood/client/src/app.blood", "docs/install.md"])
    expect([path, lanes([path], false).judge]).toEqual([path, false]);
  // Alone, they have all of phux's tests and start nothing else.
  const one = only(lanes(undefined, false), ["judge"]);
  expect(one).toMatchObject({ ...whole, pool: false, client: false, rest: "", e2e: false });
});

/** The packages of phux in Blood. What the workspace also names are packages of others. */
function workspaceMembers(): string[] {
  const text = readFileSync(repoPath("blood/workspace.blood"), "utf8");
  const members = text.match(/members: \[[^\]]*\]/)?.[0].match(/"[a-z/]+"/g) ?? [];
  return members.map((member) => member.slice(1, -1));
}

// Of these jobs only the pool, the phone apps and `native` ask for Rust. What the judges and the client have of it is
// the archive of the same Rust (same-rust.ts).
test("a change in phux's Blood alone compiles no Rust", () => {
  const members = workspaceMembers();
  // The Rust links the engine for as long as it is there.
  const own = members.filter((one) => !one.startsWith("engine"));
  for (const name of own) {
    const path = `blood/${name}/any.blood`;
    const one = lanes([path], false);
    expect([name, one]).toMatchObject([name, { pool: false, pool_x86: false, rune: false }]);
    expect(["", "server-mac"]).toContain(one.rest);
    expect(APART_OF_TESTS.test(path)).toBe(true);
  }
});

test("no package of phux in Blood is left out", () => {
  const members = workspaceMembers();
  expect(members.length).toBeGreaterThan(20);
  for (const name of members) {
    const { client, judge } = lanes([`blood/${name}/any.blood`], false);
    // The terminal client is tried by jobs of its own, which need no more than a narrow archive.
    expect([name, client, judge]).toEqual([name, true, name !== "client" && name !== "tui"]);
  }
});

test("the client's jobs get their programs without the whole workspace", () => {
  const one = lanes(["blood/client/src/app.blood"], false);
  expect(one.unit_mode).toBe("narrow");
  const has = one.unit_targets.split(",");
  for (const test of readSuites().judges) expect(has).toContain(`phux:${test.split("::")[0]}:`);
});

test("what only main tried is tried for the files that it reads", () => {
  const rest = (...paths: string[]): string => lanes(paths, false).rest;
  expect(lanes(undefined, false).rest).toBe("integrations native server-mac");
  expect(rest("blood/client/src/app.blood", "docs/install.md")).toBe("");
  expect(rest("integrations/pi/package.json")).toContain("integrations");
  expect(rest("plugins/nvim/tests/attached.py")).toContain("native");
  expect(rest("rust-toolchain.toml")).toContain("native");
  expect(rest("crates/phux-mcp/src/lib.rs")).toBe("");
  // Whoever changes the list tries all of it.
  expect(rest(".github/workflows/blood-rest.yml")).toBe("integrations native server-mac");
  expect(rest("blood/store/file.blood")).toBe("server-mac");
  expect(only(lanes(undefined, false), ["server-mac"])).toMatchObject({
    client: false,
    engine: true,
    rest: "server-mac",
  });
  const jobs = readFileSync(repoPath(".github/workflows/blood-rest.yml"), "utf8");
  for (const part of lanes(undefined, false).rest.split(" ")) {
    expect(jobs).toContain(`if: contains(inputs.parts, '${part}')`);
  }
});

test("a person can ask for one job, and such a run is no proof of the others", () => {
  const one = only(lanes(undefined, false), ["desktop"]);
  expect(one).toMatchObject({ desktop: true, client: false, pool: false, pool_x86: false });
  expect(one).toMatchObject({ rune: false, counts: false, engine: true, unit_mode: "narrow" });
  expect(one).toMatchObject({ rest: "", e2e: false });
  // With `changed`, of what a change needs: here all but the Mac.
  const server = lanes(["blood/server/run.blood"], false);
  expect(server.rest).toBe("server-mac");
  const names = ["changed", "pool", "judge", "integrations", "native"];
  expect(only(server, names)).toMatchObject({ judge: true, pool: server.pool, rest: "" });
  const workflow = readFileSync(repoPath(".github/workflows/blood.yml"), "utf8");
  expect(workflow).toContain(
    `run-name: \${{ inputs.only && format('${PARTIAL}{0}', inputs.only) || '' }}`,
  );
});

test("the app alone is out before the whole list is over, unless a push came to a red end", () => {
  const [base, later] = ["a".repeat(40), "b".repeat(40)];
  const run = (headSha: string, conclusion: string, event = "push"): object => ({
    event,
    conclusion,
    headSha,
  });
  const green = run(base, "success");
  const app = ["blood/desktop/app/app.blood", "blood/desktop/README.md", "docs/install.md"];
  expect(isQuick(app, [green], base)).toBe(true);
  const beside = ["crates/phux-design/src/generated/tokens.rs", "clients/rune/src/ui/tokens.rs"];
  expect(isQuick([...app, ...beside], [green], base)).toBe(true);
  // The list of the push before may still run.
  expect(isQuick(app, [run(later, ""), green], base)).toBe(true);
  expect(isQuick(app, [run(later, "failure"), green], base)).toBe(false);
  expect(isQuick(app, [run(later, "cancelled"), green], base)).toBe(false);
  // The clock tries more than a push does.
  expect(isQuick(app, [run(later, "failure", "workflow_dispatch"), green], base)).toBe(true);
  expect(isQuick(app, [green, run(later, "failure")], base)).toBe(true);
  for (const other of [
    "blood/client/src/app.blood",
    "blood/desktop/patches/0001-a.patch",
    "packaging/blood-desktop/build.sh",
    "tools/src/blood/desk.ts",
    "crates/phux-design/src/solve.rs",
    "crates/phux-server/src/lib.rs",
    ".github/workflows/blood.yml",
  ])
    expect(isQuick([...app, other], [green], base)).toBe(false);
});

test("a release needs the engine whatever changed", () => {
  expect(chosen(["docs/install.md"], true)).toBe("engine");
});

test("what changed since a proof reruns every lane it can affect, and any doubt reruns all of them", () => {
  const commit = "a".repeat(40);
  const proof: Proof = { run: "7", sha: commit, needs: {}, engines: {} };
  const [tree, headTree] = ["b".repeat(40), "c".repeat(40)];
  const same = stale(proof, headTree, {
    below: () => false,
    treeOf: () => headTree,
    diff: () => {
      throw new Error("must not diff the same tree");
    },
  });
  expect(same).toEqual(NOTHING);
  const changed = stale(proof, headTree, {
    below: () => true,
    treeOf: () => tree,
    diff: () => ["crates/phux-window/src/linux/keys.rs"],
  });
  expect(changed).toMatchObject({
    pool: true,
    client: true,
    desktop: false,
    windows: false,
    rune: false,
    rest: "",
    e2e: true,
    engine: true,
  });
  const all = (value: ReturnType<typeof stale>): boolean =>
    value.pool &&
    value.pool_x86 &&
    value.client &&
    value.desktop &&
    value.windows &&
    value.rune &&
    value.counts &&
    value.rest === "integrations native server-mac" &&
    value.e2e &&
    value.engine;
  for (const lookup of [
    // Not an ancestor of HEAD, even with a real diff.
    {
      below: () => false,
      treeOf: () => tree,
      diff: () => ["crates/phux-window/src/linux/keys.rs"],
    },
    // Below HEAD, but no file difference is still no proof that a lane is unchanged.
    { below: () => true, treeOf: () => tree, diff: () => [] },
    // The commit is not available, so what changed is unknown.
    {
      below: () => true,
      treeOf: () => {
        throw new Error("unknown commit");
      },
      diff: () => [],
    },
    // Not even a commit.
    { below: () => true, treeOf: () => tree, diff: () => ["crates/phux/src/lib.rs"], sha: "short" },
  ]) {
    const { sha, ...rest } = lookup;
    expect(all(stale({ ...proof, ...(sha === undefined ? {} : { sha }) }, headTree, rest))).toBe(
      true,
    );
  }
});

// The real failed run 52176891840 failed only `lint`. Follow-up e4e94a9 changed one doc comment in
// crates/phux-window/src/linux/keys.rs and reran every lane instead of reusing the unaffected ones.
test("the real failed lint run reuses its unaffected lanes for the doc-comment follow-up", () => {
  const failed = "5f6f7d0d894849f9d3d4044b2555159e4d667bfa";
  const changedSinceFailed = ["crates/phux-window/src/linux/keys.rs"];
  const needed = {
    ...lanes(undefined, false),
    windows: false,
    counts: false,
    rest: "integrations native server-mac",
  };
  expect(needed).toMatchObject({
    pool: true,
    pool_x86: true,
    client: true,
    desktop: true,
    windows: false,
    rune: true,
    rest: "integrations native server-mac",
    counts: false,
    e2e: true,
    engine: true,
  });
  const green = { result: "success" };
  const failedProof: Proof = {
    run: "52176891840",
    sha: failed,
    needs: {
      plan: {
        ...green,
        outputs: {
          unit_mode: "workspace",
          unit_targets: "",
          e2e: "true",
          rest: "integrations native server-mac",
        },
      },
      engine: green,
      lint: { result: "failure" },
      tests: green,
      "tests-x86": green,
      client: green,
      terminal: green,
      "app-tests": green,
      desktop: green,
      windows: { result: "skipped" },
      rune: green,
      rest: green,
      counts: { result: "skipped" },
    },
    engines: {},
  };
  const since = lanes(changedSinceFailed, false);
  expect(since).toMatchObject({
    pool: true,
    pool_x86: false,
    client: true,
    desktop: false,
    windows: false,
    rune: false,
    rest: "",
    counts: false,
    e2e: true,
    engine: true,
  });
  const left = without(needed, [failedProof], () => since, true);
  expect(left).toMatchObject({
    pool: true,
    pool_x86: false,
    client: true,
    desktop: false,
    windows: false,
    rune: false,
    rest: "",
    counts: false,
    engine: true,
    e2e: true,
    unit_mode: "workspace",
    unit_targets: "",
  });
});
