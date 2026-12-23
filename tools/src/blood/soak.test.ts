import { expect, test } from "bun:test";
import { report, slope, type Row } from "./soak.ts";

test("growth is what a client gained in an hour of the last half", () => {
  expect(
    slope([
      [0, 5],
      [1, 7],
      [2, 9],
    ]),
  ).toBeCloseTo(2);
  const rows: Row[] = [];
  for (let minute = 1; minute <= 120; minute++) {
    const hours = minute / 60;
    const rest = { client: "blood", life: 1, rss: 0, files: 9, threads: 4 };
    // It fills its history in the first hour and then gains a MiB in each.
    const own = (Math.min(hours, 1) * 50 + hours) * 1024;
    rows.push({ ...rest, hours, own, idle: 0, busy: 0.1, echo: 1, lost: 0 });
  }
  expect(report(rows).at(-1)).toContain("own 1.00 MiB · files 0.00");
});
