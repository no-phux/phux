import { afterAll, beforeAll, expect, test } from "bun:test";
import {
  chmodSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { sha256 } from "./blood.ts";
import {
  oldPhux,
  PIN,
  readPin,
  RELEASED_PIN,
  TYPING_PIN,
  typingCommit,
  type OldPhux,
} from "./old-phux.ts";

const HOST = "x86_64-unknown-linux-gnu";
const NAME = `phux-v1.2.3-${HOST}`;
const path = process.env["PATH"] ?? "";
let scratch = "";
let pin: OldPhux;

beforeAll(() => {
  scratch = mkdtempSync(join(tmpdir(), "old-phux-"));
  mkdirSync(join(scratch, NAME));
  mkdirSync(join(scratch, "bin"));
  for (const [name, says] of [
    ["phux", "old"],
    ["phux-mcp", "tools"],
  ] as const) {
    writeFileSync(join(scratch, NAME, name), `#!/bin/sh\necho ${says}\n`);
    chmodSync(join(scratch, NAME, name), 0o755);
  }
  const archive = join(scratch, `${NAME}.tar.gz`);
  Bun.spawnSync(["tar", "-czf", archive, "-C", scratch, NAME]);
  // The gh that is found first: it gives what this test packed, and counts.
  writeFileSync(
    join(scratch, "bin/gh"),
    `#!/bin/sh\necho . >> "${scratch}/calls"\nwhile [ "$1" != -D ]; do shift; done\ncp "${archive}" "$2"\n`,
  );
  chmodSync(join(scratch, "bin/gh"), 0o755);
  process.env["PATH"] = `${join(scratch, "bin")}:${path}`;
  const sums = {
    archive: sha256(archive),
    phux: sha256(join(scratch, NAME, "phux")),
    "phux-mcp": sha256(join(scratch, NAME, "phux-mcp")),
  };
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
  // As a folder from before the tools were asked for.
  rmSync(`${program}-mcp`);
  oldPhux(pin, cache, HOST);
  expect(Bun.spawnSync([`${program}-mcp`]).stdout.toString()).toBe("tools\n");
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
  expect(() => oldPhux(wrong({ phux: other }), cache, HOST)).toThrow("is not the pinned one");
  expect(() => oldPhux(pin, cache, "x86_64-apple-darwin")).toThrow("was not released for");
});

test.each(["next", "blood"])("a build of %s comes from that channel", (channel) => {
  const version = `${channel}.${"a".repeat(40)}`;
  const name = `phux-${version}-${HOST}`;
  cpSync(join(scratch, NAME), join(scratch, name), { recursive: true });
  const archive = join(scratch, `${NAME}.tar.gz`);
  Bun.spawnSync(["tar", "-czf", archive, "-C", scratch, name]);
  const sums = pin.archives[HOST];
  if (sums === undefined) throw new Error("no pin");
  const archives = { [HOST]: { ...sums, archive: sha256(archive) } };
  writeFileSync(
    join(scratch, "bin/gh"),
    `#!/bin/sh\n[ "$1 $2 $3" = "release download ${channel}" ] || exit 1\nwhile [ "$1" != -D ]; do shift; done\ncp "${archive}" "$2/${name}.tar.gz"\n`,
  );
  const program = oldPhux({ version, archives }, join(scratch, channel), HOST);
  expect(Bun.spawnSync([program]).stdout.toString()).toBe("old\n");
});

test("the build that a letter is timed against is kept by its commit, whatever its channel", () => {
  const commit = "b".repeat(40);
  for (const channel of ["next", "blood"]) {
    expect(typingCommit({ ...pin, version: `${channel}.${commit}` })).toBe(commit);
  }
});

test("the pins in the tree are whole", () => {
  for (const pin of [PIN, RELEASED_PIN]) expect(Object.keys(readPin(pin).archives)).toHaveLength(3);
  expect(Object.keys(readPin(TYPING_PIN).archives)).toEqual([HOST]);
  expect(typingCommit()).toMatch(/^[0-9a-f]{40}$/);
});

test("phux in Blood names the release that the way back is tried with", () => {
  const says = readFileSync(join(ROOT, "blood/cli/say/refusal.blood"), "utf8");
  expect(says).toContain(`LAST_IN_RUST: str = "v${readPin(RELEASED_PIN).version}"`);
});

/** From here on `phux update` and the install script keep the group out of a Mac's releases, or there is no way back. */
const WAY_BACK_SINCE = "2.0.5";

test("phux in Blood takes over from people only when the last release in Rust lets them go back", () => {
  const guard = readFileSync(join(ROOT, "blood/config/place/guard.blood"), "utf8");
  const answer = /fn may_take_over\([^]*?\n\n/.exec(guard)?.[0];
  if (answer === undefined) throw new Error("guard.blood has no may_take_over");
  const nobody = answer.includes("match kind { .Release => false, .Local | .Dev => false }");
  const { version } = readPin(RELEASED_PIN);
  expect(nobody || Bun.semver.order(version, WAY_BACK_SINCE) >= 0).toBe(true);
});
