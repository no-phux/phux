import { afterAll, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { put, take } from "./carried.ts";

const root = mkdtempSync(join(tmpdir(), "phux-carried-test."));
const phux = join(root, "phux");
const file = join(root, "phux-edge");
afterAll(() => {
  rmSync(root, { recursive: true, force: true });
});

const numbers = (...all: number[]): Buffer =>
  Buffer.concat(
    all.map((each) => {
      const bytes = Buffer.alloc(8);
      bytes.writeBigUInt64LE(BigInt(each));
      return bytes;
    }),
  );
const mark = "phux carries its own edge here:\n";
const program = (length: number, room: number): Buffer =>
  Buffer.concat([
    Buffer.from(`before${mark}`),
    numbers(1, length, room),
    Buffer.from("old\0\0\0\0after"),
  ]);

test("an edge goes in where the old one was, and comes out as it went in", () => {
  writeFileSync(phux, program(3, 7), { mode: 0o755 });
  take(phux, file);
  expect(readFileSync(file, "utf8")).toBe("old");
  writeFileSync(file, "signed");
  put(phux, file);
  const after = readFileSync(phux);
  expect(after.length).toBe(program(3, 7).length);
  expect(after.subarray(-12).toString()).toBe("signed\0after");
  expect(after.subarray(0, 38).toString()).toBe(`before${mark}`);
  // Another edge has another id, which the file that phux writes is named by.
  expect(after.subarray(38, 46)).not.toEqual(numbers(1));
  expect(statSync(phux).mode & 0o777).toBe(0o755);
  writeFileSync(file, "");
  take(phux, file);
  expect(readFileSync(file, "utf8")).toBe("signed");
});

test("a program without exactly one whole place is left alone", () => {
  writeFileSync(file, "new");
  const twice = Buffer.concat([program(3, 7), program(3, 7)]);
  for (const bad of [Buffer.from("phux"), twice, program(8, 7), program(3, 70)]) {
    writeFileSync(phux, bad);
    expect(() => put(phux, file)).toThrow();
    expect(readFileSync(phux).equals(bad)).toBe(true);
  }
  writeFileSync(phux, program(3, 7));
  writeFileSync(file, "too long");
  expect(() => put(phux, file)).toThrow("room for 7");
  expect(readFileSync(phux).equals(program(3, 7))).toBe(true);
});

test("it comes into a place that is empty until then", () => {
  writeFileSync(phux, program(0, 7));
  expect(() => take(phux, file)).toThrow("phux carries no edge");
  writeFileSync(file, "signed");
  put(phux, file);
  take(phux, file);
  expect(readFileSync(file, "utf8")).toBe("signed");
});
