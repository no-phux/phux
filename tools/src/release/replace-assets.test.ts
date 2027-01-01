import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { ProcessError } from "../lib/process.ts";
import { repoPath } from "../lib/repo.ts";
import type { Table } from "../lib/value.ts";
import { workflowNames } from "../policy/workflows.ts";
import { assetNamed, replaceAssets, type Assets } from "./replace-assets.ts";

const PATHS = ["/tmp/x/blood.json", "/tmp/x/blood.json.minisig"];
const NAMES = ["blood.json", "blood.json.minisig"];

/** A release that holds `old` files, and refuses the calls that `refuse` says, before or after doing them. */
function github(
  refuse: (call: number) => "no" | "before" | "after",
  stderr = "HTTP 500",
  same = false,
) {
  let assets: Table[] = NAMES.map((name, id) => ({ id, name, bytes: "old" }));
  let calls = 0;
  let next = 10;
  const unseen: string[] = [];
  const change = (run: () => void) => {
    const answer = refuse(calls++);
    if (answer !== "before") run();
    for (const name of NAMES) if (!assetNamed(assets, name)) unseen.push(name);
    if (answer !== "no") throw new ProcessError(["gh"], stderr);
  };
  const named = (name: string) => assets.filter((each) => each["name"] === name);
  const api: Assets = {
    list: () => assets.map((each) => ({ ...each })),
    same: () => same,
    upload: (_path, name) =>
      change(() => {
        assets = [
          ...assets.filter((each) => each["name"] !== name),
          { id: next++, name, bytes: "new" },
        ];
      }),
    rename: (id, name) =>
      change(() => {
        if (named(name).some((each) => each["id"] !== id)) throw new Error(`two of ${name}`);
        for (const each of assets) if (each["id"] === id) each["name"] = name;
      }),
    remove: (id) =>
      change(() => {
        assets = assets.filter((each) => each["id"] !== id);
      }),
    pause: () => undefined,
  };
  const has = (): Table =>
    Object.fromEntries(
      assets.map((each): [string, unknown] => [String(each["name"]), each["bytes"]]),
    );
  return { api, has, calls: () => calls, unseen };
}

const both = (bytes: string) => Object.fromEntries(NAMES.map((name) => [name, bytes]));

test("the new files take the names of the old ones, and nothing else is left", () => {
  const there = github(() => "no");
  replaceAssets(there.api, PATHS);
  expect(there.has()).toEqual(both("new"));
});

test("a call that GitHub refuses once, done or not, is asked again", () => {
  const calls = (() => {
    const there = github(() => "no");
    replaceAssets(there.api, PATHS);
    return there.calls();
  })();
  expect(calls).toBe(8);
  for (const how of ["before", "after"] as const) {
    for (let bad = 0; bad < calls; bad += 1) {
      const there = github((call) => (call === bad ? how : "no"));
      replaceAssets(there.api, PATHS);
      expect([how, bad, there.has(), there.unseen]).toEqual([how, bad, both("new"), []]);
    }
  }
});

test("an answer that broke off is asked again too", () => {
  // Run 53192029239: the name was perhaps changed, and the app was not published.
  for (const how of ["before", "after"] as const) {
    const there = github((call) => (call === 3 ? how : "no"), "unexpected end of JSON input");
    replaceAssets(there.api, PATHS);
    expect([how, there.has(), there.unseen]).toEqual([how, both("new"), []]);
  }
});

test("when GitHub refuses for good, the old file or the new one is still there, and the next try mends it", () => {
  for (let from = 0; from < 8; from += 1) {
    let down = true;
    const there = github((call) => (down && call >= from ? "before" : "no"));
    expect(() => replaceAssets(there.api, PATHS)).toThrow("HTTP 500");
    expect(there.unseen).toEqual([]);
    down = false;
    replaceAssets(there.api, PATHS);
    expect([from, there.has()]).toEqual([from, both("new")]);
  }
});

test("another error is not asked again", () => {
  const there = github(() => "before", "HTTP 403");
  expect(() => replaceAssets(there.api, PATHS)).toThrow("HTTP 403");
  expect(there.calls()).toBe(1);
});

test("a file that is out already is left alone", () => {
  const there = github(() => "no", "", true);
  replaceAssets(there.api, PATHS);
  expect([there.calls(), there.has()]).toEqual([0, both("old")]);
});

// A public release's file is gone between the two halves of `gh release upload --clobber`.
test("gh itself uploads only to a draft", () => {
  const found = workflowNames().filter((name) =>
    /^[^#\n]*gh release upload/m.test(readFileSync(repoPath(`.github/workflows/${name}`), "utf8")),
  );
  expect(found).toEqual(["agent-integration-release.yml", "release.yml"]);
});
