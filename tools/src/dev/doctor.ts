// Check only the selected work area's prerequisites. Never install, and never
// build anything but a throwaway hello-world link probe in a temp directory.
import {
  accessSync,
  constants,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { hint, status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { healMbxTarget } from "./mbx-target.ts";
import { output, sh, which } from "./shell.ts";
import { bunPin, desktopToolchainOk, pins, wasmBindgenPin, type Pins } from "./toolchain.ts";

export const DOCTOR_SCOPES = [
  "docs",
  "core",
  "native",
  "server",
  "integrations",
  "web",
  "desktop",
  "ci",
] as const;
export type DoctorScope = (typeof DOCTOR_SCOPES)[number];

export function isDoctorScope(value: string): value is DoctorScope {
  return (DOCTOR_SCOPES as readonly string[]).includes(value);
}

/** One doctor run: its pins and the problems found so far. */
class Doctor {
  failures = 0;
  constructor(readonly pins: Pins) {}

  ok(message: string): void {
    status("ok", message);
  }

  fail(what: string, remedy: string): void {
    status("error", `missing/incompatible: ${what}`);
    hint(remedy);
    this.failures += 1;
  }

  need(tool: string, remedy: string): void {
    if (which(tool) === undefined) this.fail(tool, remedy);
    else this.ok(tool);
  }
}

/**
 * Prefer the environment the caller is in. Native helpers are CI fallbacks,
 * not the human path (docs/development.md).
 */
function envRemedy(fallback: string): string {
  if (process.env["IN_NIX_SHELL"]) {
    return `nix develop should provide this; check flake.nix\n  native fallback: ${fallback}`;
  }
  return `mise install\n  or: nix develop\n  native fallback: ${fallback}`;
}

function uname(flag: "-s" | "-m"): string {
  return output(["uname", flag]);
}

function executable(path: string): boolean {
  try {
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function succeeds(argv: readonly string[]): boolean {
  return sh(argv).code === 0;
}

/**
 * Advisory: libghostty-vt-sys downloads a prebuilt libghostty-vt with curl and
 * tar (docs/development.md#libghostty-vt). Without them, or with a flavor
 * override, every fresh target directory runs the ~200 s Zig build instead.
 * Nothing here needs Nix trust configuration.
 */
function ghosttyEngine(doctor: Doctor): void {
  if (which("curl") !== undefined && which("tar") !== undefined) {
    doctor.ok("curl and tar (prebuilt libghostty-vt download)");
  } else {
    status("warn", "curl or tar missing; libghostty-vt builds from source with Zig");
    hint("install curl and tar; see docs/development.md#libghostty-vt");
  }
  for (const name of [
    "LIBGHOSTTY_VT_SYS_FROM_SOURCE",
    "LIBGHOSTTY_VT_SYS_CPU",
    "LIBGHOSTTY_VT_SYS_LIB_DIR",
    "GHOSTTY_SOURCE_DIR",
    "CARGO_NET_OFFLINE",
  ]) {
    if (process.env[name]) {
      status("warn", `${name} is set; libghostty-vt skips the prebuilt download`);
    }
  }
}

function rustTools(doctor: Doctor, scope: string): void {
  const channel = doctor.pins.rustChannel;
  const version = output(["rustc", "--version"]);
  if (version.startsWith(`rustc ${channel} `)) doctor.ok(version);
  else {
    doctor.fail(
      `Rust ${channel} (found: ${version || "none"})`,
      envRemedy(`bun tools/main.ts setup-rust ${scope}`),
    );
  }
  if (
    succeeds(["cargo", "--version"]) &&
    succeeds(["cargo", "fmt", "--version"]) &&
    succeeds(["cargo", "clippy", "--version"])
  ) {
    doctor.ok("Cargo, rustfmt, clippy");
  } else {
    doctor.fail("Cargo/rustfmt/clippy", envRemedy(`bun tools/main.ts setup-rust ${scope}`));
  }
  // Advisory: Cargo works without mbx, but parallel worktrees then each pay a
  // cold build and an unmanaged target/ (docs/development.md#build-cache-mbx).
  if (which("mbx") === undefined) {
    status("warn", "mbx not on PATH; Cargo runs without the shared build cache");
    hint("mise install, or nix develop (docs/development.md#build-cache-mbx)");
  } else {
    doctor.ok(output(["mbx", "--version"]));
  }
  if (!healMbxTarget(process.cwd())) {
    status("warn", "could not recreate a pruned mbx target directory");
  }
  doctor.need("cc", "Install platform compiler tools; see docs/development.md#platform-packages");
  rustLinkProbe(doctor);
  if (uname("-s") === "Linux") {
    doctor.need(
      "mold",
      "sudo apt-get install -y mold (required by .cargo/config.toml on Linux GNU)",
    );
  }
}

/**
 * Every tool can be present and still not link: a linker older than the
 * selected macOS SDK rejects its .tbd stubs ("unknown architecture"). Only a
 * real link finds that, so link the smallest program there is. Cargo's
 * per-target linker override is honored so the probe links the way
 * `cargo build` will.
 */
function rustLinkProbe(doctor: Doctor): void {
  const dir = mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "phux-doctor."));
  try {
    writeFileSync(join(dir, "probe.rs"), "fn main() {}\n");
    const host = /^host: (.*)$/m.exec(output(["rustc", "-vV"]))?.[1] ?? "";
    const linkerVar = `CARGO_TARGET_${host.toUpperCase().replaceAll("-", "_")}_LINKER`;
    const linker = host === "" ? "" : (process.env[linkerVar] ?? "");
    const link = sh([
      "rustc",
      ...(linker === "" ? [] : ["-C", `linker=${linker}`]),
      "-o",
      join(dir, "probe"),
      join(dir, "probe.rs"),
    ]);
    if (link.code === 0 && sh([join(dir, "probe")]).code === 0) {
      doctor.ok("Rust links and runs a binary");
      return;
    }
    const log = (link.stdout + link.stderr).split("\n");
    const detail =
      log.find((line) => /unknown architecture|symbol\(s\) not found/.test(line)) ??
      log.find((line) => line.includes("error")) ??
      "";
    doctor.fail(
      `Rust link probe (${detail || "no output"})`,
      "Make cc and the SDK agree: open a clean shell so no SDKROOT/DEVELOPER_DIR is inherited, and see docs/development.md#platform-packages",
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function zigTool(doctor: Doctor): void {
  const expected = doctor.pins.zigVersion;
  const version = output(["zig", "version"]);
  if (version === expected) doctor.ok(`Zig ${version}`);
  else {
    doctor.fail(
      `Zig ${expected} (found: ${version || "none"})`,
      envRemedy(
        'export PATH="$(bun tools/main.ts install-zig "${XDG_DATA_HOME:-$HOME/.local/share}/phux/toolchains"):$PATH"',
      ),
    );
  }
}

function macSdk(doctor: Doctor): void {
  if (uname("-s") !== "Darwin") return;
  if (succeeds(["xcrun", "--show-sdk-path"]) && succeeds(["xcrun", "--find", "nmedit"])) {
    doctor.ok("macOS SDK and nmedit");
  } else {
    doctor.fail(
      "macOS SDK/nmedit",
      "Install/select full Xcode: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer",
    );
  }
}

function nativeTools(doctor: Doctor): void {
  rustTools(doctor, "native");
  zigTool(doctor);
  ghosttyEngine(doctor);
  doctor.need("pkg-config", "brew install pkgconf; or sudo apt-get install -y pkg-config");
  macSdk(doctor);
}

function nodeTools(doctor: Doctor): void {
  const version = output(["node", "-p", 'process.versions.node.split(".")[0]']);
  if (/^\d+$/.test(version) && Number(version) >= 24) doctor.ok(`Node ${version}`);
  else {
    // Name what is there, not only what is missing: a node that is on PATH
    // but cannot start reads otherwise exactly like no node at all.
    const path = which("node");
    let found = "not on PATH";
    if (path !== undefined) {
      const ran = sh(["node", "--version"]);
      const lines = (ran.stdout + ran.stderr).split("\n").slice(0, 2);
      found = `${path}: ${lines.join(" ")}`;
    }
    doctor.fail(
      `Node 24+ (CI uses 26; found: ${found})`,
      envRemedy(
        "Install Node 26 LTS from https://nodejs.org or brew install node@26; put its bin directory on PATH",
      ),
    );
  }
  doctor.need("npm", "Install npm with Node 26; see docs/development.md");
}

function desktopTools(doctor: Doctor): void {
  if (!desktopToolchainOk(doctor.pins.rustChannel)) {
    doctor.fail(
      "desktop toolchain selection",
      "Choose one environment; see docs/development.md#rune-desktop",
    );
    return;
  }
  nativeTools(doctor);
  nodeTools(doctor);
  const expected = bunPin();
  const actual = output(["bun", "--version"]);
  if (actual === expected) doctor.ok(`Bun ${actual}`);
  else {
    doctor.fail(
      `Bun ${expected} (found: ${actual || "none"})`,
      "mise install; use the repository Bun pin",
    );
  }
  const platform = `${uname("-s")}/${uname("-m")}`;
  if (platform === "Linux/x86_64" || platform === "Linux/aarch64") linuxDesktopTools(doctor);
  else if (platform !== "Darwin/arm64") {
    doctor.fail("unsupported desktop platform", "Use Apple-silicon macOS or x86-64/ARM64 Linux");
  }
}

function linuxDesktopTools(doctor: Doctor): void {
  for (const library of [
    "fontconfig",
    "freetype2",
    "xkbcommon",
    "xkbcommon-x11",
    "wayland-client",
    "x11",
    "xcb",
  ]) {
    if (succeeds(["pkg-config", "--exists", library])) doctor.ok(library);
    else {
      doctor.fail(
        `${library} development libraries`,
        "Install the Linux desktop packages in docs/development.md#rune-desktop; or use nix develop",
      );
    }
  }
  if (`${process.env["DISPLAY"] ?? ""}${process.env["WAYLAND_DISPLAY"] ?? ""}` !== "") {
    doctor.ok("graphical session");
  } else {
    status(
      "warn",
      "no DISPLAY or WAYLAND_DISPLAY; builds and headless tests work, launching needs a graphical session",
    );
  }
}

/**
 * Advisory: the size ratchet and the docs check run from these hooks, and Git
 * ignores them until core.hooksPath points here. `bd hooks install` sets it.
 */
function gitHooks(doctor: Doctor): void {
  if (output(["git", "config", "--get", "core.hooksPath"]).endsWith(".beads/hooks")) {
    doctor.ok("Git hooks in .beads/hooks");
  } else {
    status("warn", "core.hooksPath is not .beads/hooks; pre-commit gates will not run");
    hint("git config core.hooksPath .beads/hooks");
  }
}

/** What `just test` needs beyond a native build, and what a pane leaks into it. */
function serverTools(doctor: Doctor): void {
  nativeTools(doctor);
  doctor.need("cargo-nextest", envRemedy("see docs/development.md#validating-a-change"));
  const runner = "dev/test-env-runner.sh";
  const config = existsSync(".cargo/config.toml") ? readFileSync(".cargo/config.toml", "utf8") : "";
  if (executable(runner) && new RegExp(`^runner = "${runner}"`, "m").test(config)) {
    doctor.ok("test runner strips inherited PHUX_* from test processes");
  } else {
    doctor.fail("test env runner", "restore [target.'cfg(unix)'] runner in .cargo/config.toml");
  }
  const names = Object.keys(process.env)
    .filter((name) => name.startsWith("PHUX_"))
    .toSorted();
  if (names.length > 0) {
    status(
      "warn",
      `this shell has ${names.join(" ")} set; tests never see them, but cargo run and raw phux do`,
    );
    hint("keep dev servers on `just rebuild` or an explicit temp socket");
  }
}

function webTools(doctor: Doctor): void {
  rustTools(doctor, "web");
  nodeTools(doctor);
  doctor.need("bun", "mise install; or: nix develop");
  doctor.need("wasm-pack", envRemedy("cargo install --locked wasm-pack --version 0.15.1"));
  doctor.need(
    "wasm-opt",
    "brew install binaryen; or sudo apt-get install -y binaryen; Nix: nix develop",
  );
  const bindgen = wasmBindgenPin();
  if (bindgen !== "" && output(["wasm-bindgen", "--version"]) === `wasm-bindgen ${bindgen}`) {
    doctor.ok(`wasm-bindgen ${bindgen}`);
  } else {
    doctor.fail(
      `wasm-bindgen CLI ${bindgen}`,
      envRemedy(`cargo install --locked wasm-bindgen-cli --version ${bindgen}`),
    );
  }
  const sysroot = output(["rustc", "--print", "sysroot"]);
  if (sysroot !== "" && existsSync(`${sysroot}/lib/rustlib/wasm32-unknown-unknown/lib`)) {
    doctor.ok("Rust WASM target");
  } else {
    doctor.fail("Rust WASM target", envRemedy("bun tools/main.ts setup-rust web"));
  }
  if (existsSync("clients/phux-web/vendor/ghostty-vt.wasm")) {
    doctor.ok("Committed WASM engine present (run tests to verify ABI)");
  } else {
    doctor.fail(
      "committed ghostty-vt.wasm",
      "Restore clients/phux-web/vendor/ghostty-vt.wasm from the checkout; see docs/development.md#browser-client",
    );
  }
}

function ciTools(doctor: Doctor): void {
  nativeTools(doctor);
  nodeTools(doctor);
  for (const tool of ["just", "actionlint", "shellcheck", "jq", "python3", "bun", "curl"]) {
    doctor.need(tool, envRemedy("See docs/development.md#validating-a-change"));
  }
  if (Number(output(["bash", "-c", 'echo "${BASH_VERSINFO[0]}"']) || "0") < 4) {
    doctor.fail("Bash 4+ for the guards scripts", "brew install bash; put Homebrew bin on PATH");
  }
  if (succeeds(["cargo", "nextest", "--version"])) doctor.ok("cargo-nextest");
  else {
    doctor.fail(
      "cargo-nextest",
      "Install the official prebuilt binary: https://nexte.st/docs/installation/pre-built-binaries/ (Mise has no registry entry; Nix provides it)",
    );
  }
  if (succeeds(["cargo", "deny", "--version"])) doctor.ok("cargo-deny");
  else {
    doctor.fail(
      "cargo-deny",
      envRemedy(
        "Install the prebuilt cargo-deny binary; see docs/development.md#validating-a-change",
      ),
    );
  }
}

const SCOPES: Record<DoctorScope, (doctor: Doctor) => void> = {
  docs: (doctor) => doctor.need("bun", "mise install; or: nix develop"),
  core: (doctor) => rustTools(doctor, "core"),
  native: nativeTools,
  server: serverTools,
  desktop: desktopTools,
  integrations: (doctor) => {
    nodeTools(doctor);
    doctor.need("bun", "mise install; or: nix develop");
  },
  web: webTools,
  ci: ciTools,
};

/** Run `scope`'s checks from the repository root; returns the exit code. */
export function doctor(scope: DoctorScope): number {
  const found = pins();
  process.chdir(ROOT);
  // Rustup proxies must not turn a diagnostic into an implicit toolchain download.
  process.env["RUSTUP_AUTO_INSTALL"] = "0";
  const run = new Doctor(found);
  run.need("git", "Install Git with your platform package manager");
  gitHooks(run);
  SCOPES[scope](run);
  const summary = `doctor ${scope}: ${run.failures} problem(s). See docs/development.md.`;
  status(run.failures === 0 ? "ok" : "error", summary);
  return run.failures === 0 ? 0 : 1;
}
