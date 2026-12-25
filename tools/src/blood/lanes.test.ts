import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { lanes, only, PARTIAL } from "./lanes.ts";

const chosen = (paths: string[] | undefined, isBlood = false, released = false): string =>
  Object.entries(lanes(paths, isBlood, released))
    .flatMap(([name, value]) => (value === true ? [name] : []))
    .join(" ");

test("a change runs only the jobs that it can break", () => {
  expect(chosen(["blood/client/src/app.blood"])).toBe("client desktop engine");
  expect(chosen(["blood/desktop/app/app.blood"])).toBe("desktop engine");
  expect(chosen(["tools/src/blood/live.ts", "docs/install.md"])).toBe("client engine");
  expect(chosen(["docs/install.md"])).toBe("");
  expect(chosen(["clients/phux-web/src/main.ts"])).toBe("browser engine");
  expect(chosen(["clients/rune/src/main.rs"])).toBe("rune engine");
  expect(chosen(["crates/phux-protocol/src/lib.rs"])).toBe("pool client browser rune engine");
  // The desktop app does not compile the server.
  expect(chosen(["crates/phux-server/src/lib.rs"])).toBe("pool client browser engine");
});

test("Blood's window tests run for another Blood and a changed patch, and for nothing else of the app", () => {
  expect(chosen([".config/blood-toolchain.json"])).toContain("windows");
  expect(chosen(["blood/desktop/patches/0001-a.patch"])).toBe("desktop windows engine");
  expect(chosen(["blood/desktop/main.blood"])).toBe("desktop engine");
});

test("the engine, an unknown path and no known base run everything", () => {
  const all = "pool pool_x86 client desktop windows browser rune engine";
  expect(chosen(undefined)).toBe(all);
  expect(chosen(["blood/ghostty/src/screen.blood"])).toBe(all.replace(" windows", ""));
  expect(chosen([".config/blood-toolchain.json"])).toBe(all);
  expect(chosen(["crates/phux-protocol/src/lib.rs"], true)).toBe(
    all.replace(" desktop windows", ""),
  );
  expect(chosen(["nobody/knows.this"], true)).toBe(all.replace(" desktop windows", ""));
});

test("a change of one test runs that test", () => {
  const one = lanes(["crates/phux/tests/far_links.rs"], true, false);
  expect(one).toMatchObject({ pool: true, pool_x86: false, client: false, unit_mode: "narrow" });
  expect(one.unit_targets).toContain("phux:far_links");
  // The client is judged by this one.
  expect(lanes(["crates/phux/tests/terminal_e2e.rs"], false, false).client).toBe(true);
});

test("the client's jobs get their programs without the whole workspace", () => {
  const one = lanes(["blood/client/src/app.blood"], true, false);
  expect(one.unit_mode).toBe("narrow");
  expect(one.unit_targets).toContain("phux:terminal_e2e");
});

test("a person can ask for one job, and such a run is no proof of the others", () => {
  const one = only(lanes(undefined, false, false), ["desktop"]);
  expect(one).toMatchObject({ desktop: true, client: false, pool: false, pool_x86: false });
  expect(one).toMatchObject({ rune: false, engine: true, unit_mode: "narrow" });
  const workflow = readFileSync(repoPath(".github/workflows/blood.yml"), "utf8");
  expect(workflow).toContain(
    `run-name: \${{ inputs.only && format('${PARTIAL}{0}', inputs.only) || '' }}`,
  );
});

test("a release needs the engine whatever changed", () => {
  expect(chosen(["docs/install.md"], true, true)).toBe("engine");
});
