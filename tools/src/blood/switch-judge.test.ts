import { expect, test } from "bun:test";
import { leftBehind } from "./suites.ts";
import { countsBelow } from "./switch-count.ts";
import { added, countVerdict, type Count } from "./switch-judge.ts";

const part = (at: string, green: Count["green"], red: Count["red"] = {}): Count => ({
  parts: [at],
  green,
  idle: [],
  left: [],
  red,
  ever: Object.keys(green),
});

const may = new Map([
  ["b::y", "until mail is there"],
  ["b::z", "missions"],
]);

test("a red test is an error only if it was green once", () => {
  const first = part("1/2", { "a::x": [], "a::old": ["the Rust phux, on purpose"] });
  const second = part("2/2", {}, { "b::y": ["asks for mail"], "b::z": ["asks for mission board"] });
  const fresh = countVerdict(added([first, second], []), new Set(), may);
  expect(fresh.code).toBe(0);
  expect(fresh.lines).toContain("| green, Blood alone | **1** |");
  expect(fresh.lines).toContain("| green, with Rust or an old phux in the test on purpose | 1 |");
  expect(fresh.lines).toContain("| green together | 2 of 4 |");
  expect(fresh.lines).toContain("| red, and only missions are missing | 1 |");

  // Before the change for good, all but missions has to be there.
  expect(countVerdict(added([first, second], []), undefined, may).code).toBe(1);
  const rest = part("2/2", {}, { "b::z": ["asks for mission board"] });
  expect(
    countVerdict(added([first, rest], []), undefined, new Map([["b::z", "missions"]])).code,
  ).toBe(0);

  const before = new Set(["a::x", "b::y", "c::renamed"]);
  const all = added([first, second], before);
  const fell = countVerdict(all, before, may);
  expect(fell.code).toBe(1);
  expect(fell.lines.join("\n")).toContain("**Was green once and is red now: 1**\n\n- `b::y`");
  expect(fell.lines.join("\n")).toContain(
    "**Was green once and did not run: 1**\n\n- `c::renamed`",
  );
  // The next run still knows of the one that fell, and not of the one that is gone.
  expect(all.ever).toEqual(["a::old", "a::x", "b::y"]);
});

test("what is red has to be just what the list names", () => {
  const of = (green: readonly string[], red: readonly string[]) => {
    const none = (tests: readonly string[]) => Object.fromEntries(tests.map((test) => [test, []]));
    const all = added([part("1/1", none(green), none(red))], []);
    const { code, lines } = countVerdict(all, new Set(), may);
    return [code, lines.filter((line) => line.includes("the list"))];
  };
  expect(of(["a::x"], ["b::y", "b::z"])).toEqual([0, []]);
  expect(of([], ["a::x", "b::y", "b::z"])).toEqual([1, ["**Red, and not in the list: 1**"]]);
  expect(of(["b::y"], ["b::z"])[0]).toBe(1);
  expect(of([], ["b::y", "b::renamed"])).toEqual([
    1,
    [
      "**Red, and not in the list: 1**",
      "**In the list of those that are red, and did not run: 1**",
    ],
  ]);
});

test("a part without a count is an error, and programs that stayed are named", () => {
  const one = { ...part("2/3", { "a::x": [] }), left: ["a::x"] };
  const { code, lines } = countVerdict(added([one], []), new Set(), may);
  expect(code).toBe(1);
  expect(lines).toContain("**No count came from 1/3, 3/3.**");
  expect(lines.join("\n")).toContain("**Green, and left a program behind: 1**\n\n- `a::x`");
});

test("a test of the server that runs no phux did not run", () => {
  const inside = "server::terminal_browser::a_program_in_a_block";
  const of = (idle: readonly string[]) => {
    const green = Object.fromEntries(idle.map((test) => [test, []]));
    return countVerdict(added([{ ...part("1/1", green), idle }], []), new Set(), new Map());
  };
  expect(of(["mcp::parity::each_verb", inside]).code).toBe(0);
  const { code, lines } = of(["server::way_back::pages", inside]);
  expect(code).toBe(1);
  expect(lines).toContain("- `server::way_back::pages`");
});

test("whoever leaves a program behind is read from nextest's lines", () => {
  const text = `
        PASS [   0.1s] (1/4) phux::server a::quiet
        LEAK [   0.1s] (2/4) phux::server a::leaves
 FAIL + LEAK [   0.3s] (3/4) phux::server a::fails
        FAIL [   0.3s] (4/4) phux::server a::only_fails
`;
  expect(leftBehind(text)).toEqual(["server::a::leaves", "server::a::fails"]);
});

test("the counts of earlier commits are taken, the newest first", () => {
  const kept = (id: number, sha: string, expired = false) => ({
    id,
    expired,
    workflow_run: { id: id * 10, head_sha: sha },
  });
  const artifacts = [kept(1, "old"), kept(3, "new"), kept(2, "beside"), kept(4, "new", true)];
  const from = { json: () => ({ artifacts }), bytes: () => new Uint8Array() };
  expect(countsBelow("o/r", from, (sha) => sha !== "beside")).toEqual([30, 10]);
});
