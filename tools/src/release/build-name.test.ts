import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { belong, name } from "./build-name.ts";

const MARK = "phux says which build it is here";
const program = (): Buffer =>
  Buffer.concat([Buffer.from(`before${MARK}`), Buffer.alloc(24 * 1024), Buffer.from("after")]);
const sha = (digit: string): string => digit.repeat(40);

test("a later name takes the whole place of an earlier one", () => {
  const phux = program();
  name(phux, "blood", sha("a"), [sha("b"), sha("c")]);
  name(phux, "next", sha("d"), [sha("e")]);
  const said = phux.toString("latin1");
  expect(said.slice(6 + MARK.length).split("\0")[0]).toBe(`next\n${sha("d")}\n${sha("e")}\n`);
  expect(said).not.toContain(sha("b"));
  expect(phux.length).toBe(program().length);
  expect(said.endsWith("after")).toBe(true);
});

test("phux is named beside the edge in it, which keeps its own name", () => {
  const edge = program();
  name(edge, "next", sha("e"), []);
  const place = Buffer.alloc(24);
  place.writeBigUInt64LE(BigInt(edge.length), 8);
  place.writeBigUInt64LE(BigInt(edge.length), 16);
  const carried = Buffer.concat([Buffer.from("phux carries its own edge here:\n"), place, edge]);
  for (const all of [
    [carried, program()],
    [program(), carried],
  ]) {
    const phux = Buffer.concat(all);
    name(phux, "blood", sha("a"), []);
    expect(phux.includes(edge)).toBe(true);
    expect(phux.includes(`${MARK}blood\n${sha("a")}\n`)).toBe(true);
  }
});

test("512 commits fit, and what is no name is refused", () => {
  name(program(), "blood", sha("a"), Array<string>(512).fill(sha("b")));
  expect(() => name(program(), "stable", sha("a"), [])).toThrow("stable");
  expect(() => name(program(), "blood", "HEAD", [])).toThrow("not a commit");
  expect(() => name(Buffer.from("phux"), "blood", sha("a"), [])).toThrow("no one place");
  const twice = Buffer.concat([program(), program()]);
  expect(() => name(twice, "blood", sha("a"), [])).toThrow("no one place");
  expect(() => name(program().subarray(0, 900), "blood", sha("a"), [])).toThrow("cut short");
});

test("a program in Blood says whose it is", () => {
  const mark = "phux is handed out by packaging:";
  const phux = Buffer.from(`before${mark}0after`);
  belong(phux, "release");
  expect(phux.toString()).toBe(`before${mark}1after`);
  belong(phux, "developer");
  expect(phux.toString()).toBe(`before${mark}2after`);
  expect(() => belong(Buffer.from("phux"), "release")).toThrow("no one place");
  expect(() => belong(Buffer.concat([phux, phux]), "release")).toThrow("no one place");
  const blood = readFileSync(join(ROOT, "blood/config/place/build.blood"), "utf8");
  expect(blood).toContain(`b"${mark}"`);
});

test("phux lays it out so", () => {
  const rust = readFileSync(join(ROOT, "crates/phux-config-core/src/build_name.rs"), "utf8");
  expect(rust).toContain(`b"${MARK}"`);
  expect(rust).toContain("const ROOM: usize = 24 * 1024;");
});
