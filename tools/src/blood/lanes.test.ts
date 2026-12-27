import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { greens, isQuick, lanes, only, PARTIAL } from "./lanes.ts";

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
  expect(chosen(["clients/phux-web/src/main.ts"])).toBe("browser engine");
  expect(chosen([".github/workflows/blood-browser.yml"])).toBe("browser engine");
  expect(chosen([".github/workflows/blood-client.yml"])).toBe("client engine");
  expect(chosen(["clients/rune/src/main.rs"])).toBe("rune engine");
  expect(chosen(["crates/phux-protocol/src/lib.rs"])).toBe("pool client browser rune e2e engine");
  // New colours alone do not compile the old app, unless something else of it changed.
  const colours = [
    "crates/phux-design/tokens/src/themes.json",
    "blood/desktop/settings/catalog.blood",
  ];
  expect(chosen(colours)).toBe("pool client desktop browser e2e engine");
  expect(chosen([...colours, "clients/rune/src/main.rs"])).toContain("rune");
  expect(chosen(["crates/phux-design/src/solve.rs"])).toContain("rune");
  // The desktop app does not compile the server.
  expect(chosen(["crates/phux-server/src/lib.rs"])).toBe("pool client browser e2e engine");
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
  const all = "pool pool_x86 client desktop windows browser rune e2e engine";
  // The counts do not hold back a push.
  expect(chosen(undefined)).toBe(all.replace("rune", "rune counts"));
  expect(chosen(["blood/engine/grid/grid.blood"])).toBe(all.replace(" windows", ""));
  expect(chosen([".config/blood-toolchain.json"])).toBe(all);
  expect(chosen(["nobody/knows.this"])).toBe("pool client browser rune e2e engine");
  // Another processor passes structs differently.
  expect(chosen(["crates/phux-vt/src/lib.rs"])).toContain("pool_x86");
});

test("a change of one test runs that test", () => {
  const one = lanes(["crates/phux/tests/far_links.rs"], false);
  expect(one).toMatchObject({ pool: true, pool_x86: false, client: false, unit_mode: "narrow" });
  expect(one.unit_targets).toContain("phux:far_links");
  // It starts none of phux's programs.
  expect(one.e2e).toBe(false);
  expect(lanes(["crates/phux/tests/upload_e2e.rs"], false).e2e).toBe(true);
  // The client is judged by this one.
  expect(lanes(["crates/phux/tests/terminal_e2e.rs"], false).client).toBe(true);
});

test("a change of the pool's own jobs runs all of the pool", () => {
  const pool = ".github/workflows/blood-pool.yml";
  for (const paths of [[pool], [pool, "crates/phux/tests/far_links.rs"]]) {
    expect(chosen(paths)).toBe("pool pool_x86 client e2e engine");
    expect(lanes(paths, false)).toMatchObject({ unit_mode: "workspace", unit_targets: "" });
  }
});

test("the client's jobs get their programs without the whole workspace", () => {
  const one = lanes(["blood/client/src/app.blood"], false);
  expect(one.unit_mode).toBe("narrow");
  expect(one.unit_targets).toContain("phux:terminal_e2e");
});

test("what only main tried is tried for the files that it reads", () => {
  const rest = (...paths: string[]): string => lanes(paths, false).rest;
  expect(lanes(undefined, false).rest).toBe("ffi integrations native");
  expect(rest("blood/client/src/app.blood", "docs/install.md")).toBe("");
  expect(rest("integrations/pi/package.json")).toContain("integrations");
  expect(rest("plugins/nvim/tests/attached.py")).toContain("native");
  expect(rest("rust-toolchain.toml")).toContain("native");
  expect(rest("crates/phux-client-ffi/src/lib.rs")).toBe("ffi");
  expect(rest("crates/phux-mcp/src/lib.rs")).toBe("");
  // Whoever changes the list tries all of it.
  expect(rest(".github/workflows/blood-rest.yml")).toBe("ffi integrations native");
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
  const workflow = readFileSync(repoPath(".github/workflows/blood.yml"), "utf8");
  expect(workflow).toContain(
    `run-name: \${{ inputs.only && format('${PARTIAL}{0}', inputs.only) || '' }}`,
  );
});

test("a pushed commit is green when the run of its push is, whatever the clock's run came to", () => {
  const [x, y] = ["a".repeat(40), "b".repeat(40)];
  const run = (event: string, conclusion: string, headSha = x): object => ({
    event,
    conclusion,
    headSha,
    displayTitle: "blood",
  });
  const clock = run("workflow_dispatch", "success");
  for (const pushed of ["cancelled", "failure", ""]) {
    expect(greens([clock, run("push", pushed)])).toEqual([]);
  }
  expect(greens([run("workflow_dispatch", "failure"), run("push", "success")])).toEqual([x]);
  // A lane's branch, and what `roll` commits, have no run of a push.
  expect(greens([clock, run("push", "failure", y)])).toEqual([x]);
  expect(greens([{ ...clock, displayTitle: "only client" }])).toEqual([]);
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
