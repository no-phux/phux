import { expect, test } from "bun:test";
import { appleLegs } from "./runner-labels.ts";

test("indexed matrix labels count only the selected runner across shards", () => {
  const target = [
    { runners: ["ubuntu-24.04", "macos-26"] },
    { runners: ["xcode-27", "ubuntu-24.04"] },
  ];
  const strategy = { matrix: { target, shard: [1, 2] } };
  const legs = (runner: string) =>
    appleLegs("test", { "runs-on": runner, strategy }).map((leg) => leg.runsOn);
  expect(legs("${{ matrix.target.runners[0] }}")).toEqual(["xcode-27", "xcode-27"]);
  expect(legs("${{ matrix.target['runners'][ 1 ] }}")).toEqual(["macos-26", "macos-26"]);
  expect(legs("${{ matrix.target.runners[2] }}")).toEqual([]);
});
