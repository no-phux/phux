import { afterAll, beforeAll, expect, test } from "bun:test";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { sha256 } from "./blood.ts";
import { oldPhux, parseOldPhux, type OldPhux } from "./old-phux.ts";

const HOST = "x86_64-unknown-linux-gnu";
const NAME = `phux-v1.2.3-${HOST}`;
const path = process.env["PATH"] ?? "";
let scratch = "";
let pin: OldPhux;

beforeAll(() => {
  scratch = mkdtempSync(join(tmpdir(), "old-phux-"));
  mkdirSync(join(scratch, NAME));
  mkdirSync(join(scratch, "bin"));
  writeFileSync(join(scratch, NAME, "phux"), "#!/bin/sh\necho old\n");
  chmodSync(join(scratch, NAME, "phux"), 0o755);
  const archive = join(scratch, `${NAME}.tar.gz`);
  Bun.spawnSync(["tar", "-czf", archive, "-C", scratch, NAME]);
  // The gh that is found first: it gives what this test packed, and counts.
  writeFileSync(
    join(scratch, "bin/gh"),
    `#!/bin/sh\necho . >> "${scratch}/calls"\nwhile [ "$1" != -D ]; do shift; done\ncp "${archive}" "$2"\n`,
  );
  chmodSync(join(scratch, "bin/gh"), 0o755);
  process.env["PATH"] = `${join(scratch, "bin")}:${path}`;
  const sums = { archive: sha256(archive), phux: sha256(join(scratch, NAME, "phux")) };
  pin = { version: "1.2.3", archives: { [HOST]: sums } };
});

afterAll(() => {
  process.env["PATH"] = path;
  rmSync(scratch, { recursive: true, force: true });
});

test("the program is downloaded once and is ready to run", () => {
  const cache = join(scratch, "once");
  const program = oldPhux(pin, cache, HOST);
  expect(program).toBe(join(cache, `phux/old/1.2.3-${HOST}/phux`));
  expect(Bun.spawnSync([program]).stdout.toString()).toBe("old\n");
  expect(oldPhux(pin, cache, HOST)).toBe(program);
  expect(readFileSync(join(scratch, "calls"), "utf8")).toBe(".\n");
});

test("another archive, another program and an unknown machine are refused", () => {
  const sums = pin.archives[HOST];
  if (sums === undefined) throw new Error("no pin");
  const other = "0".repeat(64);
  const wrong = (changed: object): OldPhux => ({
    ...pin,
    archives: { [HOST]: { ...sums, ...changed } },
  });
  const cache = join(scratch, "wrong");
  expect(() => oldPhux(wrong({ archive: other }), cache, HOST)).toThrow("checksum mismatch");
  expect(() => oldPhux(wrong({ phux: other }), cache, HOST)).toThrow("not the pinned one");
  oldPhux(pin, cache, HOST);
  expect(() => oldPhux(wrong({ phux: other }), cache, HOST)).toThrow("is not the pinned phux");
  expect(() => oldPhux(pin, cache, "x86_64-apple-darwin")).toThrow("was not released for");
});

test("the pin in the tree is whole", () => {
  const { archives } = parseOldPhux(readFileSync(repoPath(".config/old-phux.json"), "utf8"));
  expect(Object.keys(archives)).toHaveLength(3);
});
