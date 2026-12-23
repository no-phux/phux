// Native-CI toolchain helpers. Humans use mise or nix (docs/development.md);
// these are the clean-runner fallbacks the native and release lanes run.
import { existsSync, mkdirSync, mkdtempSync, realpathSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";
import { hint, status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { doctor } from "./doctor.ts";
import { attached, output, sh, which } from "./shell.ts";
import { pins } from "./toolchain.ts";

export const RUST_SCOPES = ["core", "native", "web", "profiling", "editor"] as const;
export type RustScope = (typeof RUST_SCOPES)[number];

export function isRustScope(value: string): value is RustScope {
  return (RUST_SCOPES as readonly string[]).includes(value);
}

/** Run a step with the caller's stdio; a failure ends the command with its code. */
class StepFailed extends Error {
  constructor(readonly code: number) {
    super(`exit ${code}`);
  }
}

function step(argv: readonly string[], options: { cwd?: string } = {}): void {
  const code = attached(argv, options);
  if (code !== 0) throw new StepFailed(code);
}

function steps(body: () => void): number {
  try {
    body();
    return 0;
  } catch (error) {
    if (error instanceof StepFailed) return error.code;
    throw error;
  }
}

/** Use an existing rustup installation without changing an existing default. */
export function setupRust(scope: RustScope): number {
  const found = pins();
  if (which("rustup") === undefined) {
    status("error", "rustup is not installed");
    hint("Install rustup from https://rustup.rs (minimal profile); then rerun this command.");
    return 1;
  }
  // The manifest owns the default components; this helper only adds opt-in ones.
  if (found.rustComponents.length === 0) {
    status("error", "cannot read rust-toolchain.toml components");
    return 1;
  }
  const channel = found.rustChannel;
  status("info", `setting up Rust ${channel} (${scope})`);
  const code = steps(() => {
    step([
      "rustup",
      "toolchain",
      "install",
      channel,
      "--profile",
      "minimal",
      "--component",
      found.rustComponents.join(","),
    ]);
    if (scope === "web") {
      step(["rustup", "target", "add", "--toolchain", channel, "wasm32-unknown-unknown"]);
    } else if (scope === "profiling") {
      step(["rustup", "component", "add", "--toolchain", channel, "llvm-tools-preview"]);
    } else if (scope === "editor") {
      step(["rustup", "component", "add", "--toolchain", channel, "rust-src", "rust-analyzer"]);
    }
  });
  if (code !== 0) return code;
  status("ok", `Rust ${channel} (${scope}) is ready`);
  return 0;
}

const ZIG_TARGETS: Record<string, string> = {
  "Darwin/arm64": "aarch64-macos",
  "Darwin/x86_64": "x86_64-macos",
  "Linux/x86_64": "x86_64-linux",
  "Linux/aarch64": "aarch64-linux",
  "Linux/arm64": "aarch64-linux",
};

async function sha256(path: string): Promise<string> {
  const hasher = new Bun.CryptoHasher("sha256");
  hasher.update(await Bun.file(path).arrayBuffer());
  return hasher.digest("hex");
}

/** Copy a child's output to stderr: stdout of install-zig is only the bin directory. */
function quiet(argv: readonly string[], cwd?: string): number {
  const ran = sh(argv, cwd === undefined ? {} : { cwd });
  process.stderr.write(ran.stdout + ran.stderr);
  return ran.code;
}

/**
 * Install the release-pinned compiler under an explicit user-owned directory
 * and print ONLY its bin directory on stdout, suitable for PATH or GITHUB_PATH.
 * An existing installation is never overwritten or recursively deleted.
 */
export async function installZig(directory: string): Promise<number> {
  const found = pins();
  const version = found.zigVersion;
  const target = ZIG_TARGETS[`${output(["uname", "-s"])}/${output(["uname", "-m"])}`];
  if (target === undefined) {
    status(
      "error",
      `No release-pinned Zig archive for this host. Install Zig ${version} manually; see docs/development.md.`,
    );
    return 1;
  }
  const sha = found.zigDigest(target) ?? "";
  if (!/^[0-9a-f]{64}$/.test(sha)) {
    status("error", `missing Zig digest for ${target}`);
    return 1;
  }
  mkdirSync(directory, { recursive: true });
  const base = realpathSync(directory);
  const name = `zig-${target}-${version}`;
  const archive = `${name}.tar.xz`;
  const dest = join(base, name);
  if (existsSync(dest)) {
    if (output([join(dest, "zig"), "version"]) !== version) {
      status("error", `invalid existing Zig installation: ${dest}; choose a different DIRECTORY`);
      return 1;
    }
    console.log(dest);
    return 0;
  }
  const stage = mkdtempSync(join(base, ".zig-download."));
  try {
    status("info", `installing Zig ${version} (${target})`);
    const file = join(stage, archive);
    // Each try resumes: `--retry` starts over and gives up on a transfer cut
    // off midway. The digest below still decides.
    for (let attempt = 1; ; attempt += 1) {
      const code = quiet([
        "curl",
        "-fSL",
        "-C",
        "-",
        "--connect-timeout",
        "20",
        "--max-time",
        "600",
        `https://ziglang.org/download/${version}/${archive}`,
        "-o",
        file,
      ]);
      if (code === 0) break;
      if (attempt === 4) {
        status("error", `could not download Zig ${version}`);
        return 1;
      }
      // `sleep` from PATH, as the shell helper did: tests stub it.
      sh(["sleep", "2"]);
    }
    // The toolchain manifest owns the audited archive hashes. Never fetch the
    // expected checksum from the same endpoint as the compiler at install time.
    const actual = await sha256(file);
    if (actual !== sha) {
      status("error", `${archive}: checksum mismatch (expected ${sha}, got ${actual})`);
      return 1;
    }
    if (quiet(["tar", "-xf", archive], stage) !== 0) {
      status("error", `could not extract ${archive}`);
      return 1;
    }
    if (output([join(stage, name, "zig"), "version"]) !== version) {
      status("error", `the extracted compiler is not Zig ${version}`);
      return 1;
    }
    renameSync(join(stage, name), dest);
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  console.log(dest);
  return 0;
}

/**
 * Same entry point locally and on a clean native CI runner. This is a setup
 * smoke, not a replacement for workspace tests and real-server e2e coverage.
 */
export function nativeSmoke(): number {
  process.chdir(ROOT);
  status("info", "native smoke: checking prerequisites");
  const ready = doctor("native");
  if (ready !== 0) return ready;
  const code = steps(() => {
    status("info", "native smoke: core, protocol, and VT tests");
    // One feature-unified schedule avoids compiling the shared graph once per crate.
    // Match the following dev build for third-party dependencies, too. This
    // small smoke suite doesn't need the full workspace's optimized test deps.
    step([
      "cargo",
      "test",
      "--config",
      `profile.test.package."*".opt-level=${process.env["CARGO_PROFILE_DEV_OPT_LEVEL"] === "0" ? 0 : 1}`,
      "--locked",
      "-p",
      "phux-core",
      "-p",
      "phux-protocol",
      "-p",
      "phux-vt",
      "--features",
      "phux-vt/kitty",
    ]);
    status("info", "native smoke: building CLI and MCP");
    step(["cargo", "build", "--locked", "-p", "phux", "-p", "phux-mcp"]);
    const target = process.env["CARGO_TARGET_DIR"] || "target";
    step([join(target, "debug/phux"), "--version"]);
    step([join(target, "debug/phux-mcp"), "--version"]);
  });
  if (code !== 0) return code;
  status("ok", "native smoke passed");
  return 0;
}
