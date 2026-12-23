import { expect, test } from "bun:test";
import { overLimits, summary, type Measure } from "./echo.ts";

const round = (echo: number[], frames = 60, typing = 80): Measure => ({
  echo,
  frames,
  kilobytes: 0,
  busy: 0,
  typing,
});

test("a letter may take half as long again as in the Rust client", () => {
  expect(
    overLimits({ idle: { rust: [round([1, 1, 1])], blood: [round([1.5, 1.5, 1.5])] } }),
  ).toEqual([]);
  expect(
    overLimits({ idle: { rust: [round([1, 1, 1])], blood: [round([1.6, 1.6, 1.6])] } }),
  ).toEqual(["idle: echo p50 ms 1.60, Rust 1.00"]);
});

test("one bad round does not decide", () => {
  const good = round([1, 1, 1]);
  expect(
    overLimits({ idle: { rust: [good, good, good], blood: [good, round([9, 9, 9], 200), good] } }),
  ).toEqual([]);
});

test("a flood is held to the Rust client's frames, and a few frames are none", () => {
  const rust = [round([], 60, 100)];
  expect(overLimits({ flood: { rust, blood: [round([], 120, 100)] } })).toEqual([
    "flood: frames/s unattended 120.00, Rust 60.00",
  ]);
  expect(overLimits({ quiet: { rust: [round([], 0, 0)], blood: [round([], 1, 1)] } })).toEqual([]);
  expect(summary({ flood: { rust, blood: rust } })).toEqual([
    "flood · frames/s 60 / 60 · while typing 100 / 100",
  ]);
});
