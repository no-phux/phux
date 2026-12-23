import { expect, test } from "bun:test";
import { checkedItems, disagreements, parseItems, report } from "./parity.ts";
import type { Probe } from "./probe.ts";
import { PROBES } from "./run.ts";

const probe = (...covers: string[]): Probe => ({ covers, run: async () => undefined });

test("the list has everything the Rust UI does, once, and nothing else", () => {
  expect(checkedItems(PROBES).ranked.size).toBeGreaterThan(100);
});

test("an item in one place only is named", () => {
  const items = parseItems('[daily]\naction = ["split-pane", "gone"]\n');
  const found = new Set(["action:split-pane", "action:new"]);
  expect(disagreements(items, found, { split: probe("action:other") })).toEqual([
    "blood/parity/items.toml lacks action:new",
    "action:gone is in no source",
    "probe split covers action:other",
  ]);
  expect(() => parseItems('[daily]\na = ["b"]\n[weekly]\na = ["b"]\n')).toThrow("twice");
});

test("an item works only when every probe for it passed", () => {
  const items = parseItems('[daily]\naction = ["one", "two", "three"]\n');
  const probes = { a: probe("action:one", "action:two"), b: probe("action:two") };
  const text = report(items, probes, { a: null, b: "why" });
  expect(text).toContain("| daily | 1 | 2 | 1 |");
  expect(text).toContain("**daily, failing a probe:** `action:two` (b).");
  expect(text).toContain("**daily, no probe yet:** `action:three`.");
  // A probe that never ran is not one that passed.
  expect(report(items, probes, {})).toContain("| daily | 0 | 3 | 1 |");
});

test("a reason for having no probe leaves the item missing", () => {
  const items = parseItems('[daily]\naction = ["one"]\n[unprobed]\n"action:one" = "of a cause"\n');
  const text = report(items, {}, {});
  expect(text).toContain("| daily | 0 | 1 | 1 |");
  expect(text).toContain("`action:one` has none because of a cause.");
  expect(disagreements(items, new Set(["action:one"]), { a: probe("action:one") })).toEqual([
    "action:one is unprobed, yet probe a covers it",
  ]);
});
