// Exercise fresh-PATH behavior and compiler download integrity without
// network: `doctor`, `setup-rust` and `install-zig` run from a fixture copy
// of the repository (tools plus the pin files) on a PATH holding only the
// tools a case gives it, and clients/phux-web/scripts/build-vt-wasm.sh runs
// against a fixture compiler. The cases run in order and share the fixture,
// the way a contributor's machine accumulates tools.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { CURL, FIXTURE_ZIG } from "./setup-fixture.ts";
import { pins } from "./toolchain.ts";

// Each case spawns git, just or the command itself; a loaded runner is slow.
setDefaultTimeout(60_000);

const { rustChannel: RUST_CHANNEL, zigVersion: ZIG_VERSION } = pins();
const BUN_VERSION =
  /^bun = "([^"]*)"/m.exec(readFileSync(join(ROOT, "mise.toml"), "utf8"))?.[1] ?? "";
const BINDGEN =
  /^wasm-bindgen = "=([^"]*)"/m.exec(
    readFileSync(join(ROOT, "clients/phux-web/Cargo.toml"), "utf8"),
  )?.[1] ?? "";
const BASH = Bun.which("bash") ?? "/bin/bash";

let scratch = "";
let repo = "";
let bin = "";
/** What the shell test exported: every later run sees it. */
const exported: Record<string, string> = {};

function script(path: string, body: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, body);
  chmodSync(path, 0o755);
}

function stub(name: string, body: string): void {
  rmSync(join(bin, name), { force: true });
  script(join(bin, name), `#!/bin/sh\n${body}\n`);
}

function link(name: string): void {
  const target = Bun.which(name);
  if (target === null) throw new Error(`fixture needs ${name} on PATH`);
  rmSync(join(bin, name), { force: true });
  symlinkSync(target, join(bin, name));
}

interface Outcome {
  code: number;
  out: string;
}

function run(argv: string[], env: Record<string, string> = {}, cwd = scratch): Outcome {
  const result = Bun.spawnSync(argv, {
    cwd,
    env: {
      PATH: bin,
      HOME: scratch,
      TMPDIR: process.env["TMPDIR"] ?? tmpdir(),
      ...exported,
      ...env,
    },
    stdout: "pipe",
    stderr: "pipe",
  });
  return { code: result.exitCode ?? 1, out: result.stdout.toString() + result.stderr.toString() };
}

const tool = (...args: string[]): string[] => [
  process.execPath,
  join(repo, "tools/main.ts"),
  ...args,
];

function expectPass(argv: string[], env: Record<string, string> = {}): string {
  const outcome = run(argv, env);
  if (outcome.code !== 0) throw new Error(`unexpected failure: ${argv.join(" ")}\n${outcome.out}`);
  return outcome.out;
}

function expectFail(expected: string, argv: string[], env: Record<string, string> = {}): string {
  const outcome = run(argv, env);
  if (outcome.code === 0) throw new Error(`unexpected success: ${argv.join(" ")}\n${outcome.out}`);
  if (!outcome.out.includes(expected)) {
    throw new Error(`expected ${JSON.stringify(expected)} from ${argv.join(" ")}\n${outcome.out}`);
  }
  return outcome.out;
}

function lines(path: string): string {
  return existsSync(path) ? readFileSync(path, "utf8") : "";
}

beforeAll(() => {
  scratch = realpathSync(mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "phux-setup-test.")));
  repo = join(scratch, "repo");
  bin = join(scratch, "bin");
  mkdirSync(join(repo, "tools"), { recursive: true });
  mkdirSync(join(repo, ".config"), { recursive: true });
  mkdirSync(bin);
  cpSync(join(ROOT, "tools/main.ts"), join(repo, "tools/main.ts"));
  cpSync(join(ROOT, "tools/src"), join(repo, "tools/src"), { recursive: true });
  for (const file of ["rust-toolchain.toml", "mise.toml", ".config/zig-toolchain.json"]) {
    copyFileSync(join(ROOT, file), join(repo, file));
  }
  for (const name of [
    "dirname",
    "basename",
    "sed",
    "head",
    "awk",
    "git",
    "grep",
    "find",
    "sort",
    "mkdir",
    "mktemp",
    "rm",
    "mv",
    "tar",
    "uname",
    "tr",
    "chmod",
  ]) {
    link(name);
  }
  link(Bun.which("sha256sum") === null ? "shasum" : "sha256sum");
});

afterAll(() => {
  rmSync(scratch, { recursive: true, force: true });
});

test("a docs contributor needs Bun and nothing else", () => {
  // The docs gate is tools/src/docs: no compiler or Node, so on a PATH
  // without Bun, Bun is the one problem.
  const out = expectFail("doctor docs: 1 problem(s)", tool("doctor", "docs"));
  expect(out).toContain("missing/incompatible: bun");
  expectFail("usage:", tool("doctor", "typo"));
});

test("doctor names Mise/Nix first; the rustup helper is the native-CI fallback", () => {
  const out = expectFail("mise install", tool("doctor", "core"));
  expect(out).toContain("bun tools/main.ts setup-rust core");
  expectFail("nix develop should provide this", tool("doctor", "core"), { IN_NIX_SHELL: "1" });
});

test("a fixture Linux toolchain passes core", () => {
  stub("uname", 'case "$1" in -s) echo Linux ;; -m) echo "${SETUP_TEST_ARCH:-x86_64}" ;; esac');
  stub(
    "rustc",
    [
      'test "$RUSTUP_AUTO_INSTALL" = 0 || exit 1',
      'if [ "$1" = --print ]; then echo "$SETUP_TEST_SYSROOT"; exit 0; fi',
      'if [ "$1" = -o ]; then',
      "    if [ -n \"$SETUP_TEST_LINK_FAIL\" ]; then echo 'libSystem.tbd:4:20: error: unknown architecture' >&2; exit 1; fi",
      '    printf \'#!/bin/sh\\nexit 0\\n\' >"$2"; chmod +x "$2"; exit 0',
      "fi",
      `echo 'rustc ${RUST_CHANNEL} (fixture)'`,
    ].join("\n"),
  );
  for (const name of ["cargo", "cc", "mold", "pkg-config", "npm"]) stub(name, "exit 0");
  stub("node", "echo 22");
  expectPass(tool("doctor", "core"));
});

test("environment identity is checked before Apple normalization can hide a mixed shell", () => {
  script(
    join(repo, "check-desktop.ts"),
    'import { desktopToolchainOk, pins } from "./tools/src/dev/toolchain.ts";\nprocess.exit(desktopToolchainOk(pins().rustChannel) ? 0 : 1);\n',
  );
  const check = [process.execPath, join(repo, "check-desktop.ts")];
  expectFail("mixed Nix/Mise desktop toolchain", tool("doctor", "desktop"), {
    PHUX_ENV: "mise",
    IN_NIX_SHELL: "1",
  });
  expectPass(check, { PHUX_ENV: "mise" });
  expectPass(check, { PHUX_ENV: "nix", IN_NIX_SHELL: "1" });
  // Shell hooks can shadow Nix tools without changing PHUX_ENV.
  const wrappers = join(scratch, "custom-tools/command-wrappers/bin");
  mkdirSync(wrappers, { recursive: true });
  copyFileSync(join(bin, "cargo"), join(wrappers, "cargo"));
  expectFail("mixed Nix/Mise desktop toolchain", check, {
    PATH: `${wrappers}:${bin}`,
    IN_NIX_SHELL: "1",
    PHUX_ENV: "nix",
  });
  const good = readFileSync(join(bin, "rustc"), "utf8");
  writeFileSync(join(bin, "rustc"), good.replace(`rustc ${RUST_CHANNEL} `, "rustc 0.0.0 "));
  expectFail(`desktop requires Rust ${RUST_CHANNEL} (found: rustc 0.0.0`, check);
  writeFileSync(join(bin, "rustc"), good);
});

test("tools present but the link broken (a linker older than the SDK) fail", () => {
  expectFail("unknown architecture", tool("doctor", "core"), { SETUP_TEST_LINK_FAIL: "1" });
});

test("integrations need Node 24+ and Bun", () => {
  expectFail("Node 24+", tool("doctor", "integrations"));
  stub("node", "echo 24");
  expectFail("bun", tool("doctor", "integrations"));
  stub("bun", "exit 0");
  expectPass(tool("doctor", "integrations"));
});

test("native needs the pinned Zig", () => {
  expectFail(`Zig ${ZIG_VERSION}`, tool("doctor", "native"));
  stub("zig", "echo 0.0.0");
  expectFail("found: 0.0.0", tool("doctor", "native"));
  stub("zig", `echo ${ZIG_VERSION}`);
  expectPass(tool("doctor", "native"));
});

test("Linux desktop checks libraries, even without a graphical login", () => {
  stub("python3", "exit 0");
  stub("bun", `echo '${BUN_VERSION}'`);
  expect(expectPass(tool("doctor", "desktop"))).toContain("xkbcommon-x11");
  expectPass(tool("doctor", "desktop"), { SETUP_TEST_ARCH: "aarch64" });
  expectFail("unsupported desktop platform", tool("doctor", "desktop"), {
    SETUP_TEST_ARCH: "ppc64le",
  });
  stub("pkg-config", 'test "$2" != xkbcommon-x11');
  expectFail("xkbcommon-x11 development libraries", tool("doctor", "desktop"));
  stub("pkg-config", "exit 0");
});

test("browser-client work reuses its committed engine; Zig is not required", () => {
  exported["SETUP_TEST_SYSROOT"] = join(scratch, "sysroot");
  mkdirSync(join(scratch, "sysroot/lib/rustlib/wasm32-unknown-unknown/lib"), { recursive: true });
  mkdirSync(join(repo, "clients/phux-web/vendor"), { recursive: true });
  copyFileSync(
    join(ROOT, "clients/phux-web/Cargo.toml"),
    join(repo, "clients/phux-web/Cargo.toml"),
  );
  writeFileSync(join(repo, "clients/phux-web/vendor/ghostty-vt.wasm"), "");
  stub("wasm-bindgen", `echo 'wasm-bindgen ${BINDGEN}'`);
  stub("wasm-pack", "exit 0");
  stub("wasm-opt", "exit 0");
  rmSync(join(bin, "zig"));
  expectPass(tool("doctor", "web"));
  stub("zig", `echo ${ZIG_VERSION}`);
  rmSync(join(bin, "mold"));
  expectFail("mold", tool("doctor", "core"));
});

test("macOS diagnoses an SDK with no nmedit, and the desktop needs only that SDK", () => {
  stub("uname", 'case "$1" in -s) echo Darwin ;; -m) echo "${SETUP_TEST_ARCH:-arm64}" ;; esac');
  stub("xcrun", 'test "$1" = --show-sdk-path');
  expectFail("macOS SDK/nmedit", tool("doctor", "native"));
  stub("xcrun", "exit 0");
  stub("bun", `echo '${BUN_VERSION}'`);
  expectPass(tool("doctor", "desktop"));
  stub("bun", "echo 0.0.0");
  expectFail(`Bun ${BUN_VERSION} (found: 0.0.0)`, tool("doctor", "desktop"));
});

test("opt-in rustup components do not leak into a core contributor's install", () => {
  const log = join(scratch, "rustup-log");
  exported["SETUP_TEST_LOG"] = log;
  stub("rustup", 'echo "$*" >>"$SETUP_TEST_LOG"');
  expectPass(tool("setup-rust", "core"));
  expect(lines(log)).toContain(`toolchain install ${RUST_CHANNEL} --profile minimal`);
  expect(lines(log)).not.toMatch(/wasm32|llvm-tools|rust-analyzer|default /);
  expectPass(tool("setup-rust", "web"));
  expect(lines(log)).toContain(`target add --toolchain ${RUST_CHANNEL} wasm32-unknown-unknown`);
  expectFail("usage:", tool("setup-rust", "typo"));
});

async function sha256(path: string): Promise<string> {
  const hasher = new Bun.CryptoHasher("sha256");
  hasher.update(await Bun.file(path).arrayBuffer());
  return hasher.digest("hex");
}

test("a corrupt Zig download is never extracted or published; a verified one resumes", async () => {
  const archive = join(scratch, "download.tar.xz");
  const downloads = join(scratch, "downloads");
  const toolchains = join(scratch, "toolchains");
  exported["SETUP_TEST_ARCHIVE"] = archive;
  exported["SETUP_TEST_DOWNLOADS"] = downloads;
  stub("curl", CURL);
  link("cp");
  link("tail");
  stub("sleep", "exit 0");
  writeFileSync(archive, "corrupt archive");
  expectFail("checksum", tool("install-zig", toolchains));
  expect(existsSync(join(toolchains, `zig-aarch64-macos-${ZIG_VERSION}`))).toBe(false);
  expectFail("checksum", tool("install-zig", toolchains), { SETUP_TEST_ARCH: "x86_64" });
  expect(existsSync(join(toolchains, `zig-x86_64-macos-${ZIG_VERSION}`))).toBe(false);

  // A fixture pin for the valid path, with a real tarball and real SHA verification.
  const payload = join(scratch, "payload", `zig-aarch64-macos-${ZIG_VERSION}`);
  mkdirSync(payload, { recursive: true });
  copyFileSync(join(bin, "zig"), join(payload, "zig"));
  chmodSync(join(payload, "zig"), 0o755);
  expect(
    Bun.spawnSync([
      "tar",
      "-cf",
      archive,
      "-C",
      dirname(payload),
      `zig-aarch64-macos-${ZIG_VERSION}`,
    ]).exitCode,
  ).toBe(0);
  writeFileSync(
    join(repo, ".config/zig-toolchain.json"),
    JSON.stringify(
      {
        version: ZIG_VERSION,
        archives: {
          "aarch64-macos": {
            archive: `zig-aarch64-macos-${ZIG_VERSION}.tar.xz`,
            sha256: await sha256(archive),
          },
        },
      },
      null,
      2,
    ),
  );
  rmSync(downloads, { force: true });
  const out = expectPass(tool("install-zig", toolchains), { SETUP_TEST_CURL_MODE: "resume" });
  expect(lines(downloads)).toBe("partial\nresumed\n");
  expect(out.split("\n")).toContain(join(toolchains, `zig-aarch64-macos-${ZIG_VERSION}`));
  rmSync(downloads, { force: true });

  // An endpoint that rejects resuming exhausts the bounded retries, cleans
  // the stage and leaves an existing verified installation for reuse.
  const noRange = join(scratch, "no-range");
  expectFail("could not download Zig", tool("install-zig", noRange), {
    SETUP_TEST_CURL_MODE: "no-range",
  });
  expect(lines(downloads)).toBe("partial\nrefused-range\nrefused-range\nrefused-range\n");
  expect(readdirSync(noRange)).toEqual([]);
  rmSync(downloads, { force: true });
  expectPass(tool("install-zig", toolchains));
  expect(existsSync(downloads)).toBe(false);
  expectFail("usage:", tool("install-zig"));
}, 60_000);

// Engine regeneration rejects corrupt source before building, preserves the
// old artifact on ABI failure, and never replaces it in comparison mode. It
// builds only with the digest-verified Zig it installs, never a Zig on PATH,
// and tolerates the compiler's occasional nondeterministic build.
test("build-vt-wasm.sh builds only with the verified Zig and guards the committed engine", () => {
  const scripts = join(repo, "clients/phux-web/scripts");
  mkdirSync(scripts, { recursive: true });
  copyFileSync(
    join(ROOT, "clients/phux-web/scripts/build-vt-wasm.sh"),
    join(scripts, "build-vt-wasm.sh"),
  );
  mkdirSync(join(repo, "dev/zig-mirrors"), { recursive: true });
  for (const file of ["build.zig", "build.zig.zon"]) {
    copyFileSync(join(ROOT, "dev/zig-mirrors", file), join(repo, "dev/zig-mirrors", file));
  }
  for (const name of ["cmp", "du", "cut"]) link(name);
  // The script installs Zig through `bun tools/main.ts install-zig`.
  rmSync(join(bin, "bun"));
  symlinkSync(process.execPath, join(bin, "bun"));
  const calls = join(scratch, "zig-calls");
  const builds = join(scratch, "builds");
  Object.assign(exported, {
    PHUX_TOOLCHAIN_DIR: join(scratch, "toolchains"),
    SETUP_TEST_ZIG_CALLS: calls,
    SETUP_TEST_ARO: "aro-0.0.0-JSD1QtuBNwCASyBtNF3pqTl_W3oAJQGEVyFAtrBSE_Pa",
  });
  const build = (...args: string[]) => [BASH, join(scripts, "build-vt-wasm.sh"), ...args];
  const engine = join(repo, "clients/phux-web/vendor/ghostty-vt.wasm");
  writeFileSync(engine, "old");
  writeFileSync(join(scratch, "download.tar.xz"), "corrupt");
  stub("zig", "echo 'decoy zig on PATH was used'\nexit 1");
  expectFail("source checksum mismatch", build());
  expect(lines(engine)).toBe("old");
  expect(lines(calls)).toBe("");

  const source = join(scratch, "local engine");
  Object.assign(exported, {
    GHOSTTY_SRC: source,
    SETUP_TEST_EXPECT_SOURCE: source,
    // Each build emits the next line of SETUP_TEST_BUILDS, or "rebuilt".
    SETUP_TEST_BUILDS: builds,
  });
  mkdirSync(source);
  writeFileSync(join(source, "build.zig"), "");
  script(
    join(scratch, "toolchains", `zig-aarch64-macos-${ZIG_VERSION}`, "zig"),
    FIXTURE_ZIG(ZIG_VERSION),
  );

  // A failed hash-checked bootstrap stops both modes before compilation, ABI
  // checks, consuming a deterministic-build result, or touching the vendor file.
  writeFileSync(builds, "not-consumed");
  for (const mode of ["build", "--check"]) {
    writeFileSync(calls, "");
    expectFail("fixture mirror rejected", build(mode), { SETUP_TEST_FETCH_FAIL: "1" });
    expect(lines(calls)).toBe("fetch\n");
    expect(lines(builds)).toBe("not-consumed");
    expect(lines(engine)).toBe("old");
  }
  writeFileSync(builds, "");
  stub("node", "echo 'fixture ABI rejected'\nexit 1");
  writeFileSync(calls, "");
  expectFail("ABI rejected", build());
  expect(lines(calls)).toBe("fetch\ncompile\n");
  expect(lines(engine)).toBe("old");
  stub("node", "exit 0");
  writeFileSync(calls, "");
  const differs = expectFail("engine differs in 3 rebuilds", build("--check"));
  expect(lines(calls)).toBe("fetch\ncompile\ncompile\ncompile\n");
  expect(differs.match(/^attempt [123]: rebuilt sha256/gm)?.length).toBe(3);
  expect(lines(engine)).toBe("old");
  writeFileSync(calls, "");
  expectPass(build());
  expect(lines(calls)).toBe("fetch\ncompile\ncompile\n");
  expect(lines(engine)).toBe("rebuilt");
  writeFileSync(calls, "");
  expectPass(build("--check"));
  expect(lines(calls)).toBe("fetch\ncompile\n");

  // Resolve a relative development override (including spaces) before the
  // fetch changes cwd to the manifest shim.
  writeFileSync(calls, "");
  const relative = run(build("--check"), { GHOSTTY_SRC: "local engine" }, scratch);
  expect(relative.code).toBe(0);
  expect(lines(calls)).toBe("fetch\ncompile\n");

  // One divergent build is retried from fresh caches; two that disagree never
  // become the committed engine.
  writeFileSync(builds, "variant\nrebuilt\n");
  expect(expectPass(build("--check"))).toContain("matches the verified source rebuild (attempt 2)");
  expect(lines(engine)).toBe("rebuilt");
  writeFileSync(builds, "variant-1\nvariant-2\nrebuilt\n");
  expect(expectPass(build("--check"))).toContain("matches the verified source rebuild (attempt 3)");
  writeFileSync(builds, "variant\nrebuilt\n");
  expectFail("two rebuilds differ", build());
  expect(lines(engine)).toBe("rebuilt");
}, 120_000);
