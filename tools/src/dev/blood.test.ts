import { expect, test } from "bun:test";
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
import {
  bloodVersion,
  engineName,
  newestGreen,
  parseBloodPin,
  place,
  readBloodPin,
} from "./blood.ts";

const COMMIT = "a".repeat(40);
const pin = (over: object = {}): string =>
  JSON.stringify({
    commit: COMMIT,
    bootstrap: { version: "0.0.19", archives: { "linux-x86_64": "b".repeat(64) } },
    ...over,
  });

test("the checked-in pin is valid and covers every CI host", () => {
  expect(Object.keys(readBloodPin().bootstrap.archives).toSorted()).toEqual([
    "linux-arm64",
    "linux-x86_64",
    "macos-arm64",
  ]);
});

test("a pin needs a full commit and full digests", () => {
  expect(parseBloodPin(pin()).commit).toBe(COMMIT);
  expect(() => parseBloodPin(pin({ commit: "dev" }))).toThrow("full commit id");
  expect(() =>
    parseBloodPin(pin({ bootstrap: { version: "0.0.19", archives: { x: "short" } } })),
  ).toThrow("bad digest");
});

test("the newest passing run names the commit", () => {
  expect(newestGreen([{ headSha: COMMIT }, { headSha: "c".repeat(40) }])).toBe(COMMIT);
  expect(() => newestGreen([])).toThrow("no passing");
});

const VERSION = `pub const BLOOD_VERSION_MAJOR: u16 = 0u16
pub const BLOOD_VERSION_MINOR: u16 = 0u16
pub const BLOOD_VERSION_PATCH: u16 = 21u16
pub const BLOOD_VERSION_BUILD: u16 = 0u16
`;

test("a compiler's version is read from its source", () => {
  expect(bloodVersion(VERSION)).toBe("0.0.21");
  expect(() => bloodVersion("pub const BLOOD_VERSION_MAJOR: u16 = 0u16")).toThrow("no MINOR");
});

const DIGEST = "d".repeat(64);
const RELEASE = JSON.stringify({
  assets: ["linux-arm64", "linux-x86_64", "macos-arm64"].map((host) => ({
    name: `blood-0.0.21-${host}.tar.gz`,
    digest: `sha256:${DIGEST}`,
  })),
});

/** Runs `roll-blood` on a copy of the pin, with a `gh` that knows one green commit and TAGS. */
function roll(tags: string): { code: number; out: string; err: string; files: string } {
  const root = mkdtempSync(join(tmpdir(), "roll-blood-"));
  try {
    const files = [
      ".config/blood-toolchain.json",
      "blood/client/package.blood",
      "blood/ghostty/package.blood",
    ];
    for (const file of files) cpSync(join(ROOT, file), join(root, file));
    mkdirSync(join(root, "bin"));
    writeFileSync(join(root, "version"), VERSION);
    const gh = `#!/bin/sh
case "$*" in
  "run list "*) echo '[{"headSha":"${COMMIT}"}]' ;;
  *version.blood?ref=${COMMIT}) cat "${root}/version" ;;
  *matching-refs/tags/v0.0.21) ${tags} ;;
  *releases/tags/v0.0.21) echo '${RELEASE}' ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
`;
    writeFileSync(join(root, "bin/gh"), gh);
    chmodSync(join(root, "bin/gh"), 0o755);
    const module = JSON.stringify(join(import.meta.dir, "blood.ts"));
    const script = `const { rollBlood } = await import(${module}); rollBlood(${JSON.stringify(root)});`;
    const ran = Bun.spawnSync([process.execPath, "-e", script], {
      env: { ...process.env, PATH: `${join(root, "bin")}:${process.env["PATH"]}` },
      stdout: "pipe",
      stderr: "pipe",
    });
    return {
      code: ran.exitCode,
      out: ran.stdout.toString(),
      err: ran.stderr.toString(),
      files: files.map((file) => readFileSync(join(root, file), "utf8")).join(""),
    };
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("the pin moves to a commit whose release is published", () => {
  const moved = roll(`echo '[{"ref":"refs/tags/v0.0.21"}]'`);
  expect(moved).toMatchObject({ code: 0, out: `${COMMIT}\n` });
  expect(new Set(moved.files.match(/\b[0-9a-f]{40}\b/g))).toEqual(new Set([COMMIT]));
  // The release that builds it moves along.
  expect(moved.files).toContain('"version": "0.0.21"');
  expect(new Set(moved.files.match(/\b[0-9a-f]{64}\b/g))).toEqual(new Set([DIGEST]));
});

test("the pin waits for a release that is not published, and says so", () => {
  // Another tag may start with the same name.
  for (const tags of ["echo '[]'", `echo '[{"ref":"refs/tags/v0.0.21-rc.1"}]'`]) {
    const waited = roll(tags);
    expect(waited).toMatchObject({ code: 0, out: "" });
    expect(waited.err).toContain("0.0.21, which is not published yet");
    expect(waited.files).not.toContain(COMMIT);
  }
});

test("an answer GitHub did not give is a failure, not a missing release", () => {
  const failed = roll("echo 'HTTP 502' >&2; exit 1");
  expect(failed.code).not.toBe(0);
  expect(failed.err).toContain("could not list Blood's tags: HTTP 502");
  expect(failed.files).not.toContain(COMMIT);
});

test("of two jobs that build the same, the second takes what the first one put there", () => {
  const base = mkdtempSync(join(tmpdir(), "place-"));
  try {
    const dest = join(base, "blood-aaaaaaaaaa");
    const built = ["first", "second"].map((name) => {
      const stage = join(base, name);
      mkdirSync(stage);
      writeFileSync(join(stage, "blood"), name);
      return stage;
    });
    for (const stage of built) place(stage, dest, "blood");
    expect(readFileSync(join(dest, "blood"), "utf8")).toBe("first");
    // Something else in the way is not a compiler.
    expect(() => {
      place(join(base, "second"), dest, "std-store");
    }).toThrow("ENOTEMPTY");
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("the engine and its lock come from the compiler's commit", () => {
  const { commit } = readBloodPin();
  for (const file of ["package.blood", "package.lock"]) {
    const text = readFileSync(join(ROOT, "blood/ghostty", file), "utf8");
    expect(new Set(text.match(/\b[0-9a-f]{40}\b/g))).toEqual(new Set([commit]));
  }
});

test("an engine's name changes with its target and nothing else in the same tree", () => {
  const host = engineName(ROOT, undefined);
  expect(host).toMatch(/^engine-host-[0-9a-f]{16}$/);
  expect(engineName(ROOT, undefined)).toBe(host);
  expect(engineName(ROOT, "ios-arm64")).toMatch(/^engine-ios-arm64-[0-9a-f]{16}$/);
});
