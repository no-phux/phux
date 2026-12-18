import { expect, test } from "bun:test";
import { TARGETS } from "./manifest.ts";
import { contains, feedRow, mobileRows } from "./status.ts";

const sha = "a".repeat(40);
const other = "b".repeat(40);
const entry = { version: "0.4.1", protocol: "1.0", sha };

test("desktop and CLI manifests are distinct and malformed feeds are not releases", () => {
  const digest = "a".repeat(64);
  const targets = Object.fromEntries(
    TARGETS.map((target) => [target, { sha256: digest, size: 1 }]),
  );
  const rune = { ...entry, schema: 1, targets };
  const phux = { ...entry, artifacts: targets };
  const next = { schema_version: 1, channel: "next", products: { phux } };
  expect(feedRow("rune", rune)).toEqual({ name: "Rune desktop", ...entry });
  expect(feedRow("next", next)).toEqual({ name: "CLI/server next", ...entry });
  expect(() => feedRow("stable", next)).toThrow();
  expect(() => feedRow("rune", { ...rune, sha: "short" })).toThrow();
  expect(() => feedRow("rune", { ...rune, schema: 2 })).toThrow();
  expect(() => feedRow("rune", { ...rune, version: "01.2.3" })).toThrow();
  expect(() =>
    feedRow("rune", {
      ...rune,
      targets: { ...targets, [TARGETS[0]]: { sha256: digest, size: 0 } },
    }),
  ).toThrow();
  expect(() => feedRow("next", { ...next, products: { phux: entry } })).toThrow();
  expect(() =>
    feedRow("next", { ...next, products: { phux: { ...phux, version: "1.2.3-alpha.1" } } }),
  ).toThrow();
  expect(() => feedRow("lts", { channel: "lts" })).toThrow();
});

test("containment is directional and missing or shallow history is not a no", () => {
  expect(contains(sha, other, () => sha)).toBe("yes");
  expect(contains(sha, other, ([command]) => (command === "merge-base" ? other : "false"))).toBe(
    "no",
  );
  expect(contains(sha, other, ([command]) => (command === "merge-base" ? other : "true"))).toBe(
    "unknown",
  );
  expect(
    contains(sha, other, () => {
      throw new Error("no object");
    }),
  ).toBe("unknown");
});

test("mobile reads the two different source pins at the released tag", () => {
  const rows = mobileRows((args) => {
    if (args[0] === "release") return "v0.4.138\n";
    expect(args[1]).toEndWith("?ref=v0.4.138");
    return args[1]?.includes("IOS_PHUX_REV") ? sha : other;
  });
  expect(rows.map((row) => row.sha)).toEqual([sha, other]);
  expect(() => mobileRows(() => "main")).toThrow();
});
