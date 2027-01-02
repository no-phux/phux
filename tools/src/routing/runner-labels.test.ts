import { expect, test } from "bun:test";
import { appleLegs } from "./runner-labels.ts";

test("includes update original shards in order and append unmatched jobs independently", () => {
  const matrix = {
    shard: [1, 2, 3],
    exclude: [{ shard: 3 }],
    include: [
      { runner: "macos-26" },
      { shard: 2, runner: "ubuntu-24.04" },
      { shard: 3, runner: "xcode-27" },
      { shard: 3, runner: "macos-26" },
    ],
  };
  const legs = (runner: string) => appleLegs("build", { "runs-on": runner, strategy: { matrix } });
  expect(legs("macos-26")).toHaveLength(4);
  expect(legs("${{ matrix.runner }}").map((leg) => leg.runsOn)).toEqual([
    "macos-26",
    "xcode-27",
    "macos-26",
  ]);
  expect(legs("ubuntu-24.04")).toEqual([]);
});

test("unresolved runner expressions cannot silently drop Apple shards", () => {
  const strategy = { matrix: { apple: [true, false], shard: [1, 2] } };
  for (const runner of [
    "${{ matrix.apple && 'macos-26' || 'ubuntu-24.04' }}",
    "${{ format('{0}-26', matrix.os) }}",
    "${{ inputs.platform }}-${{ matrix.shard }}",
  ]) {
    expect(() => appleLegs("build", { "runs-on": runner, strategy })).toThrow(
      "Review Apple budget for dynamic runner",
    );
  }
});

test("matrix values cannot hide dynamic runner labels from the Apple budget", () => {
  const dynamic = "${{ inputs.platform }}";
  const strategy = { matrix: { include: [{ os: dynamic, labels: ["self-hosted", dynamic] }] } };
  const legs = (runner: string) => appleLegs("build", { "runs-on": runner, strategy });
  for (const runner of ["${{ matrix.os }}", "${{ matrix.os }}-26", "${{ matrix.labels }}"]) {
    expect(() => legs(runner)).toThrow("Review Apple budget for dynamic runner");
  }
  expect(legs("ubuntu-24.04")).toEqual([]);
  expect(legs("macos-26")).toHaveLength(1);
});

test("looking inside dynamic matrix values still requires runner review", () => {
  const target = ["${{ fromJSON(needs.plan.outputs.target) }}"];
  const strategy = { matrix: { target, shard: [1, 2] } };
  const legs = (runner: string) => appleLegs("build", { "runs-on": runner, strategy });
  for (const runner of ["${{ matrix.target.os }}", "${{ matrix.target[0] }}-26"]) {
    expect(() => legs(runner)).toThrow("Review Apple budget for dynamic runner");
  }
  expect(legs("macos-26")).toHaveLength(2);
  expect(legs("ubuntu-24.04")).toEqual([]);
});

test("spaces between matrix path tokens preserve Apple shards and quoted keys", () => {
  const target = [{ "build os": ["macos-26"] }, { "build os": ["ubuntu-24.04"] }];
  const strategy = { matrix: { target, shard: [1, 2] } };
  const legs = appleLegs("build", {
    "runs-on": "${{ matrix . target [ 'build os' ] [ 0 ] }}",
    strategy,
  });
  expect(legs.map((leg) => leg.runsOn)).toEqual(["macos-26", "macos-26"]);
});

test("composed runner labels count Apple shards with their resolved versions", () => {
  const strategy = { matrix: { os: ["macos", "ubuntu"], version: [26, 27], shard: [1, 2] } };
  const legs = (runner: string) =>
    appleLegs("build", { "runs-on": runner, strategy }).map((leg) => leg.runsOn);
  expect(legs("${{ matrix.os }}-26")).toEqual(Array<string>(4).fill("macos-26"));
  expect(legs("${{ matrix.os }}-${{ matrix.version }}")).toEqual([
    "macos-26",
    "macos-26",
    "macos-27",
    "macos-27",
  ]);
  expect(legs("ubuntu-${{ matrix.version }}")).toEqual([]);
});

test("Actions context and property names ignore case when selecting Apple runners", () => {
  const Target = [{ buildOS: "macOS-26" }, { buildOS: "ubuntu-24.04" }];
  const strategy = { matrix: { Target, shard: [1, 2] } };
  const legs = (runner: string) =>
    appleLegs("build", { "runs-on": runner, strategy }).map((leg) => leg.runsOn);
  expect(legs("${{ matrix.target['BUILDOS'] }}")).toEqual(["macOS-26", "macOS-26"]);
  expect(legs("${{ Matrix.Target.buildOS }}")).toEqual(["macOS-26", "macOS-26"]);
  expect(legs("${{ matrix.target.os }}")).toEqual([]);
});

test("indexed matrix labels count only the selected runner across shards", () => {
  const target = [
    { runners: ["ubuntu-24.04", "macos-26"] },
    { runners: ["xcode-27", "ubuntu-24.04"] },
  ];
  const strategy = { matrix: { target, shard: [1, 2] } };
  const legs = (runner: string) =>
    appleLegs("test", { "runs-on": runner, strategy }).map((leg) => leg.runsOn);
  expect(legs("${{ matrix.target.runners[0] }}")).toEqual(["xcode-27", "xcode-27"]);
  expect(legs("${{ matrix.target.runners['0'] }}")).toEqual(["xcode-27", "xcode-27"]);
  expect(legs("${{ matrix.target.runners['missing'] }}")).toEqual([]);
  expect(legs("${{ matrix.target['runners'][ 1 ] }}")).toEqual(["macos-26", "macos-26"]);
  expect(legs("${{ matrix.target.runners[2] }}")).toEqual([]);
  expect(legs("${{ matrix.target.runners }}")).toEqual([
    "macos-26",
    "macos-26",
    "xcode-27",
    "xcode-27",
  ]);
});

test("numeric indices look up string keys on matrix objects", () => {
  const strategy = { matrix: { target: [{ "1": "macos-26" }, { "1": "ubuntu-24.04" }] } };
  const legs = appleLegs("build", { "runs-on": "${{ matrix.target[1] }}", strategy });
  expect(legs.map((leg) => leg.runsOn)).toEqual(["macos-26"]);
});
