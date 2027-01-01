import { expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  bareItems,
  declaredAt,
  findingsOf,
  hookFile,
  isOurs,
  judge,
  looksAtLinks,
  readCounts,
  written,
} from "./lint.ts";
import { withLock } from "./lock.ts";

const FILE = "blood/desktop/make/kept.blood";
const finding = (rule: string, line = 1, file = FILE) => ({ file, line, rule, text: "" });

test("our Blood is that of our packages, without manifests, stores and patches", () => {
  expect(isOurs(FILE)).toBe(true);
  expect(isOurs("blood/engine/abi.blood")).toBe(true);
  expect(isOurs("blood/dev/bench.blood")).toBe(true);
  expect(isOurs("blood/model/views.blood")).toBe(true);
  expect(isOurs("plugins/claude-talk/session.blood")).toBe(true);
  expect(isOurs("blood/client/package.blood")).toBe(false);
  expect(isOurs("blood/client/.blood/x.blood")).toBe(false);
  expect(isOurs("blood/phone/loop.blood")).toBe(true);
  expect(isOurs("blood/desktop/workspace/workspace.blood")).toBe(false);
  expect(isOurs("blood/bench/x.blood")).toBe(false);
});

test("an item without pub or priv is found, whatever stands before it", () => {
  const source = [
    "@derive(Eq, Copy) struct A {",
    "    fn inner",
    "pub fn b() {",
    "@inline priv fn c() {",
    "@inline",
    "fn A.d(self: A) {",
    'test "fn e" {',
    "extern fn f()",
    "impl Show for A {",
  ];
  const found = bareItems(FILE, source.join("\n"));
  expect(found.map(({ line }) => line)).toEqual([1, 6, 8]);
  expect(found[1]?.text).toStartWith("`A.d` is neither");
});

test("a stat has to say whether it means the link or what that leads to", () => {
  const source = [
    "Fs.stat(path)",
    "Fs.lstat(path)",
    "Fs.stat_follow_os(path)",
    "x.Fs.stat(p)?.len",
  ];
  const found = looksAtLinks(FILE, source.join("\n"));
  expect(found.map(({ line }) => line)).toEqual([1, 4]);
});

test("a finding on a whole item gets the place where the item is declared", () => {
  const source =
    'namespace desk.make\n\n@derive(Copy) pub struct Kept {\n}\ntest "it. \\"stays\\"" {\n';
  expect(declaredAt(source, "desk.make.Kept")).toBe(3);
  expect(declaredAt(source, 'desk.make.it. "stays"')).toBe(5);
  expect(declaredAt(source, "desk.Kept")).toBeUndefined();
  const report = {
    findings: [
      { rule: "unmarked_copy", def_name: "desk.make.Kept", message: "m", suggestion: "s" },
      { rule: "r", def_name: "x", message: "m", span: { file: "desktop/a.blood", line: 7 } },
    ],
  };
  expect(findingsOf(JSON.stringify(report), "blood", new Map([[FILE, source]]))).toEqual([
    { file: FILE, line: 3, rule: "unmarked_copy", text: "desk.make.Kept: m | fix: s" },
    { file: "blood/desktop/a.blood", line: 7, rule: "r", text: "m" },
  ]);
});

test("code that does not compile is a failure, not a file without findings", () => {
  expect(() => findingsOf('{"ok":false,"message":"no such name"}', "blood", new Map())).toThrow(
    "no such name",
  );
  expect(() => findingsOf("killed", "blood", new Map())).toThrow("no JSON");
});

test("known findings pass until there is one more, and their count only goes down", () => {
  const known = { [FILE]: { a: 2, b: 1 }, other: { a: 1 } };
  const fewer = judge(known, [FILE], [finding("a")]);
  expect(fewer).toEqual({ over: [], known: { [FILE]: { a: 1 }, other: { a: 1 } } });
  const more = judge(known, [FILE], [finding("a", 1), finding("a", 2), finding("a", 3)]);
  expect(more.over).toHaveLength(3);
  expect(more.known[FILE]).toEqual({ a: 2 });
  expect(judge({}, [FILE], [finding("c")]).over).toHaveLength(1);
});

test("known counts are written with a line for each file", () => {
  expect(written({ b: { r: 1 }, a: { r: 2, s: 1 } })).toBe(
    '{\n  "a": {"r":2,"s":1},\n  "b": {"r":1}\n}\n',
  );
});

test("a merge conflict in the known counts leaves the lower ones", () => {
  const ours = '<<<<<<< HEAD\n  "a": {"r":2,"s":1},\n=======\n';
  const theirs = '  "a": {"r":3},\n  "b": {"r":1}\n>>>>>>> origin/main\n';
  expect(readCounts(`{\n${ours}${theirs}}\n`)).toEqual({ a: { r: 2 }, b: { r: 1 } });
  expect(readCounts(written({ a: { r: 2 } }))).toEqual({ a: { r: 2 } });
});

test("a hook names the file it wrote, and anything else names none", () => {
  expect(hookFile('{"tool_input":{"file_path":"/a.blood"}}')).toBe("/a.blood");
  expect(hookFile('{"tool_input":{}}')).toBeUndefined();
  expect(hookFile("null")).toBeUndefined();
  expect(hookFile("")).toBeUndefined();
});

test("a lock is held by one, given back, and taken from a process that has ended", () => {
  const directory = mkdtempSync(join(tmpdir(), "lock-"));
  try {
    const file = join(directory, "lock");
    const busy = withLock(file, () => {
      expect(() => withLock(file, () => 1, 0)).toThrow("still builds here");
      return 2;
    });
    expect(busy).toBe(2);
    const ended = Bun.spawnSync(["true"]);
    writeFileSync(file, String(ended.pid));
    expect(withLock(file, () => 3, 0)).toBe(3);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
