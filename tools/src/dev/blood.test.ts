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
  runWith,
  unfinished,
} from "./blood.ts";

const COMMIT = "a".repeat(40);
const pin = (over: object = {}): string =>
  JSON.stringify({
    commit: COMMIT,
    bootstrap: {
      version: "0.0.19",
      archives: Object.fromEntries(
        ["linux-arm64", "linux-x86_64", "macos-arm64"].map((host) => [host, "b".repeat(64)]),
      ),
    },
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
      "blood/engine/package.blood",
      "blood/engine/c/package.blood",
      "blood/terminal/package.blood",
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
      code: ran.exitCode ?? 1,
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

const artifact = (over: object, run: object = {}): object => ({
  name: "blood-x",
  expired: false,
  workflow_run: { id: 7, repository_id: 1, head_repository_id: 1, ...run },
  ...over,
});

test("a compiler is taken only from a run of our own that still has it", () => {
  const of = (...artifacts: object[]): string | undefined => runWith("blood-x", { artifacts });
  const fork = artifact({}, { id: 6, head_repository_id: 2 });
  expect(of(fork, artifact({}))).toBe("7");
  const no = [fork, artifact({ expired: true }), artifact({ name: "blood-xy" })];
  expect(of(...no, artifact({ workflow_run: { id: 6 } }))).toBeUndefined();
  expect(runWith("blood-x", { message: "Not Found" })).toBeUndefined();
});

/** A `gh` for which one run of the blood workflow, with the commit PINNED, is not over yet. */
function busy(pinned: string, artifacts: string): string {
  const own = { id: 1 };
  const run = { id: 7, status: "queued", head_sha: "b", head_repository: own, repository: own };
  return `case "$*" in
  *workflows/blood.yml*) echo '${JSON.stringify({ workflow_runs: [run] })}' ;;
  *blood-toolchain.json*) echo '${pinned}' ;;
  *artifacts*) ${artifacts} ;;
  *) for to; do :; done; tar -cf "$to/toolchain.tar" -C "$(dirname "$0")/../kept" . ;;
esac`;
}

test("only runs of our own branches that are not over can still bring a compiler", () => {
  const own = { id: 1 };
  const run = { id: 7, status: "queued", head_sha: "b", head_repository: own, repository: own };
  const others = [
    { status: "completed" },
    { head_repository: { id: 2 } },
    { head_repository: null },
  ];
  const answer = [...others.map((other) => ({ ...run, id: 8, ...other })), run];
  expect(unfinished({ workflow_runs: answer })).toEqual([{ id: "7", sha: "b" }]);
  expect(unfinished({ message: "Not Found" })).toEqual([]);
});

test("a compiler that a run of our CI is making is waited for, but not for ever", () => {
  const none = `echo '{"artifacts":[]}'`;
  const later = `name="\${2#*name=}"; seen="$(dirname "$0")/seen"
    if [ -e "$seen" ]; then
      echo '${JSON.stringify({ artifacts: [artifact({ name: "NAME" })] })}' | sed "s/NAME/\${name%%&*}/"
    else touch "$seen"; ${none}; fi`;
  const came = install(busy(pin(), later));
  expect(came).toMatchObject({ code: 0, out: "/to/blood-aaaaaaaaaa\n" });
  expect(came.err).toContain("run 7 is building blood-aaaaaaaaaa");
  const waits = [install(busy(pin(), none)), install(busy(pin({ commit: "c".repeat(40) }), none))];
  expect(waits.map(({ err }) => err.includes("run 7 is building"))).toEqual([true, false]);
  for (const { err } of waits) expect(err).toContain("PHUX_BUILD_BLOOD=1");
  // In CI the job that makes the compiler would wait for itself.
  const inCi = install(busy(pin(), none), { CI: "true" });
  expect(inCi.err).toContain("has to build it");
  expect(inCi.err).not.toContain("run 7");
});

test("in CI a compiler of any branch is not taken here", () => {
  expect(install()).toMatchObject({ code: 0, out: "/to/blood-aaaaaaaaaa\n" });
  expect(install(undefined, { CI: "true" }).err).toContain("has to build it");
});

/** Runs `install-blood` with a `gh` that has the compiler of COMMIT, or one that RUNS instead. */
function install(
  gh?: string,
  build: Record<string, string> = {},
): { code: number; out: string; err: string } {
  const root = mkdtempSync(join(tmpdir(), "install-blood-"));
  try {
    for (const name of ["bin", "kept/blood-aaaaaaaaaa"]) {
      mkdirSync(join(root, name), { recursive: true });
    }
    const program = (path: string, text: string): void => {
      writeFileSync(join(root, path), `#!/bin/sh\n${text}\n`, { mode: 0o755 });
    };
    program("kept/blood-aaaaaaaaaa/blood", "echo blood");
    const answer = JSON.stringify({ artifacts: [artifact({ name: "NAME" })] });
    const has = `case "$1" in
  api) name="\${2#*name=}"; echo '${answer}' | sed "s/NAME/\${name%%&*}/" ;;
  run) for to; do :; done; tar -cf "$to/toolchain.tar" -C "${root}/kept" . ;;
esac`;
    program("bin/gh", gh ?? has);
    program("bin/curl", "echo 'has to build it' >&2; exit 1");
    const module = JSON.stringify(join(import.meta.dir, "blood.ts"));
    const script = `const { compiler } = await import(${module});
      console.log(compiler(${JSON.stringify(join(root, "to"))}, ${pin()}, { seconds: 0.01, limit: 0.03 }));`;
    const ran = Bun.spawnSync([process.execPath, "-e", script], {
      env: {
        ...process.env,
        CI: "",
        PHUX_BUILD_BLOOD: "",
        ...build,
        PATH: `${join(root, "bin")}:${process.env["PATH"]}`,
      },
      stdout: "pipe",
      stderr: "pipe",
    });
    const out = ran.stdout.toString().replace(root, "");
    return { code: ran.exitCode ?? 1, out, err: ran.stderr.toString() };
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("a compiler that our CI built is not built again", () => {
  expect(install()).toMatchObject({ code: 0, out: "/to/blood-aaaaaaaaaa\n" });
});

test("when gh has none or cannot say, only CI and who asks for it build a compiler", () => {
  for (const gh of ["echo '{\"artifacts\":[]}'", "exit 4", "exit 127"]) {
    for (const build of [{ CI: "true" }, { PHUX_BUILD_BLOOD: "1" }]) {
      expect(install(gh, build).err).toContain("has to build it");
    }
    const refused = install(gh);
    expect(refused.code).not.toBe(0);
    expect(refused.err).toContain("PHUX_BUILD_BLOOD=1");
    expect(refused.err).not.toContain("has to build it");
  }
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
  for (const file of ["engine/package.blood", "engine/c/package.blood", "package.lock"]) {
    const text = readFileSync(join(ROOT, "blood", file), "utf8");
    expect(new Set(text.match(/\b[0-9a-f]{40}\b/g))).toEqual(new Set([commit]));
  }
});

test("an engine's name changes with its target and nothing else in the same tree", () => {
  const host = engineName(ROOT, undefined);
  expect(host).toMatch(/^engine-host-[0-9a-f]{16}$/);
  expect(engineName(ROOT, undefined)).toBe(host);
  expect(engineName(ROOT, "ios-arm64")).toMatch(/^engine-ios-arm64-[0-9a-f]{16}$/);
});
