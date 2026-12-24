import { expect, test } from "bun:test";
import { each } from "./repeat.ts";

test("a leak is what every repeat adds, not what is filled once", () => {
  const counts = (own: (turns: number) => number) =>
    Array.from({ length: 20 }, (_, i) => ({ turns: i * 100, own: own(i * 100) }));
  // One KiB in four repeats.
  expect(each(counts((turns) => 2000 + turns / 4))).toBeCloseTo(256);
  expect(each(counts((turns) => Math.min(2000 + turns * 9, 6000)))).toBeCloseTo(0);
});
