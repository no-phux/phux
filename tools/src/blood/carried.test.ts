import { afterAll, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { put, take } from "./carried.ts";

const root = mkdtempSync(join(tmpdir(), "phux-carried-test."));
const phux = join(root, "phux");
const file = join(root, "client");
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
const mark = "phux carries its Blood UI here:\n";
const program = (length: number, room: number, sign = mark): Buffer =>
  Buffer.concat([
    Buffer.from(`before${sign}`),
    numbers(1, length, room),
    Buffer.from("old\0\0\0\0after"),
  ]);

test("a client goes in where the old one was, and comes out as it went in", () => {
  writeFileSync(phux, program(3, 7), { mode: 0o755 });
  take("client", phux, file);
  expect(readFileSync(file, "utf8")).toBe("old");
  writeFileSync(file, "signed");
  put("client", phux, file);
  const after = readFileSync(phux);
  expect(after.length).toBe(program(3, 7).length);
  expect(after.subarray(-12).toString()).toBe("signed\0after");
  expect(after.subarray(0, 38).toString()).toBe(`before${mark}`);
  // Another client has another id, which the file that phux writes is named by.
  expect(after.subarray(38, 46)).not.toEqual(numbers(1));
  expect(statSync(phux).mode & 0o777).toBe(0o755);
  writeFileSync(file, "");
  take("client", phux, file);
  expect(readFileSync(file, "utf8")).toBe("signed");
});

test("a program without exactly one whole place is left alone", () => {
  writeFileSync(file, "new");
  const twice = Buffer.concat([program(3, 7), program(3, 7)]);
  for (const bad of [Buffer.from("phux"), twice, program(8, 7), program(3, 70)]) {
    writeFileSync(phux, bad);
    expect(() => put("client", phux, file)).toThrow();
    expect(readFileSync(phux).equals(bad)).toBe(true);
  }
  writeFileSync(phux, program(3, 7));
  writeFileSync(file, "too long");
  expect(() => put("client", phux, file)).toThrow("room for 7");
  writeFileSync(file, "new");
  expect(() => put("client", phux, file, 5)).toThrow("room for 2");
  expect(readFileSync(phux).equals(program(3, 7))).toBe(true);
});

test("it comes into a place that is empty until then", () => {
  writeFileSync(phux, program(0, 7, "phux carries its own edge here:\n"));
  expect(() => take("edge", phux, file)).toThrow("phux carries no edge");
  writeFileSync(file, "signed");
  put("edge", phux, file);
  writeFileSync(file, "");
  take("edge", phux, file);
  expect(readFileSync(file, "utf8")).toBe("signed");
  expect(statSync(file).mode & 0o777).toBe(0o755);
});

test("the client and the page have each their own place", () => {
  const page = program(3, 7, "phux carries its web page here:\n");
  writeFileSync(phux, Buffer.concat([program(3, 7), page]));
  writeFileSync(file, "newer");
  put("page", phux, file);
  take("page", phux, file);
  expect(readFileSync(file, "utf8")).toBe("newer");
  take("client", phux, file);
  expect(readFileSync(file, "utf8")).toBe("old");
});
