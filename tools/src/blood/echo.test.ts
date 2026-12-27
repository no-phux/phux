import { expect, test } from "bun:test";
import { type Round, verdict } from "./echo.ts";

const slower = (room: number, ...rounds: Round[]): boolean => verdict(rounds, room).slower;

test("a phux is slower only outside of its room and of what the other differs from itself", () => {
  expect(slower(1, [10, 10, 11], [10, 10, 11], [10, 10, 11])).toBe(false);
  expect(slower(1, [10, 10, 11.1], [10, 10, 11.1], [10, 10, 11.1])).toBe(true);
  expect(slower(1, [10, 14, 15], [10, 14, 15], [10, 10, 12])).toBe(false);
});

test("nothing measured is no pass", () => {
  expect(slower(1, [Number.NaN, Number.NaN, Number.NaN])).toBe(true);
});

test("one bad round neither is a slowdown nor hides one", () => {
  expect(slower(1, [10, 40, 27], [10, 10, 12], [10, 10, 12])).toBe(true);
  expect(slower(1, [10, 10, 40], [10, 10, 10], [30, 30, 30])).toBe(false);
});
