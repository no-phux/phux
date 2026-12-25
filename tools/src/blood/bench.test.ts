import { expect, test } from "bun:test";
import { costs, tooDear } from "./bench.ts";

const printed = (name: string, ns: number, allocs: number): string =>
  JSON.stringify({
    ok: true,
    benchmarks: [{ name, stats: { median_ns_per_iter: ns, allocs_per_iter: allocs } }],
  });

test("the cost of a benchmark is its median and what it allocates", () => {
  expect(costs(printed("a.draw", 1200.4, 17))).toEqual({ "a.draw": { ns: 1200, allocs: 17 } });
  expect(() => costs('{"ok":true,"benchmarks":[]}')).toThrow("ran nothing");
  expect(() => costs('{"benchmarks":[{"name":"a","stats":{}}]}')).toThrow("no time");
});

test("a slow machine passes, and more allocations do not", () => {
  const was = { draw: 100 };
  expect(tooDear(was, { draw: { ns: 1e9, allocs: 118 } })).toEqual([]);
  expect(tooDear(was, { draw: { ns: 1, allocs: 119 } })).toHaveLength(1);
});

test("what is new must be recorded, and what is recorded must run", () => {
  expect(tooDear({ old: 1 }, { fresh: { ns: 1, allocs: 1 } })).toEqual([
    "fresh is not recorded; run blood-bench with --save",
    "old is recorded and did not run",
  ]);
});
