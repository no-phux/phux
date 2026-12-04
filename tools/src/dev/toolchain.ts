// Reads of the existing toolchain pins: no second Rust/Zig version registry.
// rust-toolchain.toml owns the Rust channel and default components,
// .config/zig-toolchain.json the Zig version and audited archive digests, and
// mise.toml the Bun pin.
import { readFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { hint, status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { output, which } from "./shell.ts";

export interface Pins {
  readonly rustChannel: string;
  readonly rustComponents: readonly string[];
  readonly zigVersion: string;
  /** The audited archive digest for a Zig target, e.g. `aarch64-macos`. */
  zigDigest(target: string): string | undefined;
}

function read(root: string, path: string): string {
  try {
    return readFileSync(`${root}/${path}`, "utf8");
  } catch {
    return "";
  }
}

/** The first capture of `pattern` (multiline) in `text`, or "". */
export function field(text: string, pattern: RegExp): string {
  return pattern.exec(text)?.[1] ?? "";
}

export function pins(root = ROOT): Pins {
  const toolchain = read(root, "rust-toolchain.toml");
  const rustChannel = field(toolchain, /^channel = "([^"]*)"/m);
  const rustComponents = field(toolchain, /^components = \[(.*)\]/m)
    .replaceAll(/["\s]/g, "")
    .split(",")
    .filter((component) => component !== "");
  let zig: unknown;
  try {
    zig = JSON.parse(read(root, ".config/zig-toolchain.json"));
  } catch {
    zig = undefined;
  }
  const zigVersion = str(table(zig)["version"]) ?? "";
  if (rustChannel === "" || zigVersion === "") {
    throw new Failure(
      "cannot read Rust/Zig pins; check rust-toolchain.toml and .config/zig-toolchain.json",
    );
  }
  return {
    rustChannel,
    rustComponents,
    zigVersion,
    zigDigest: (target) => str(table(table(table(zig)["archives"])[target])["sha256"]) ?? undefined,
  };
}

/** The Bun version mise.toml pins, or "". */
export function bunPin(root = ROOT): string {
  return field(read(root, "mise.toml"), /^bun = "([^"]*)"/m);
}

/** The exact wasm-bindgen version the browser client pins, or "". */
export function wasmBindgenPin(root = ROOT): string {
  return field(read(root, "clients/phux-web/Cargo.toml"), /^wasm-bindgen = "=([^"]*)"/m);
}

/**
 * Check before the desktop's Apple normalization changes PATH: otherwise its
 * doctor can pass with rustup while desktop-cli still runs a mixed environment.
 */
export function desktopToolchainOk(channel: string, root = ROOT): boolean {
  const env = process.env;
  const cargo = which("cargo") ?? "";
  const rustc = which("rustc") ?? "";
  const mise =
    env["PHUX_ENV"] === "mise" ||
    cargo.includes("/mise/") ||
    cargo.endsWith("/command-wrappers/bin/cargo") ||
    rustc.includes("/mise/");
  if (env["IN_NIX_SHELL"] && mise) {
    status("error", "mixed Nix/Mise desktop toolchain; refusing to build.");
    hint(
      "Select PHUX_ENV=mise in .envrc.local, then direnv reload (or leave nix develop and open a clean Mise shell).",
    );
    hint("mise exec changes PATH but does not unload Nix SDK/compiler variables.");
    return false;
  }
  const version = output(["rustc", "--version"], {
    cwd: root,
    env: { ...env, RUSTUP_AUTO_INSTALL: "0" },
  });
  if (!version.startsWith(`rustc ${channel} `)) {
    status(
      "error",
      `desktop requires Rust ${channel} (found: ${version || "none"}); run mise install or reload nix develop.`,
    );
    return false;
  }
  return true;
}
