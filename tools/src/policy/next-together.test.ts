// What the channel next gives out: phux and its desktop app in one write, or neither (docs/releasing.md).
import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";
import { str } from "../lib/value.ts";
import { job, workflow } from "./workflows.ts";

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
    ["cli", "cli-mac", "back"],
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
  expect(publishes({ ...both, built: "7" }, ["cli-mac", "back", ...app])).toBe(true);
  // A change that the judge is for waits for it.
  expect(publishes({ ...both, judge: "true" }, [...phux, ...app])).toBe(false);
  expect(publishes({ ...both, judge: "true" }, ["judge", ...phux, ...app])).toBe(true);
  // Nothing to give out, and an app that goes the quick way.
  expect(publishes({ release: "false", desk: "false" }, [])).toBe(false);
  expect(publishes({ release: "false", desk: "true", quick: "true" }, app)).toBe(false);
});
