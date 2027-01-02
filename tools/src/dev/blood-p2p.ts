// blood-p2p, which phux reaches other computers through (crates/phux-p2p). It is built from a pinned
// commit by the Blood release that commit names, which need not be the one phux itself is built with.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { download } from "../lib/download.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import {
  type BloodPin,
  bootstrapCompiler,
  isIos,
  jobs,
  oldest,
  parseBloodPin,
  place,
  step,
} from "./blood.ts";

const REPO = "https://github.com/anomalyco/blood-p2p";
const PIN = ".config/blood-p2p.json";
/** In a built prefix: it is all there when this is. */
const LIBRARY = "lib/libblood_p2p.a";

export function readP2pPin(root = ROOT): BloodPin {
  return parseBloodPin(readFileSync(join(root, PIN), "utf8"), PIN);
}

/** Names what is built by all that it is built from: the pin, the target and the oldest systems. */
export function p2pName(pin: BloodPin, target: string | undefined): string {
  const from = JSON.stringify([pin, oldest(target)]);
  const hash = new Bun.CryptoHasher("sha256").update(from).digest("hex");
  return `p2p-${target ?? "host"}-${hash.slice(0, 16)}`;
}

/**
 * Builds the library under DIRECTORY and prints ONLY the prefix that PHUX_P2P_DIR takes. TARGET is
 * one of Blood's, such as ios-arm64. What is built already is reused.
 */
export function bloodP2p(directory: string, target: string | undefined, root = ROOT): number {
  const pin = readP2pPin(root);
  mkdirSync(directory, { recursive: true });
  const base = resolve(directory);
  const dest = join(base, p2pName(pin, target));
  if (!existsSync(join(dest, LIBRARY))) {
    const stage = mkdtempSync(join(base, ".p2p-build."));
    try {
      status("info", `building blood-p2p for ${target ?? "this host"}`);
      build(pin, target, stage);
      place(join(stage, "built"), dest, LIBRARY);
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
  }
  console.log(dest);
  return 0;
}

function build(pin: BloodPin, target: string | undefined, stage: string): void {
  const [source, built] = [join(stage, "source"), join(stage, "built")];
  for (const folder of [source, join(built, "lib"), join(built, "bin")]) {
    mkdirSync(folder, { recursive: true });
  }
  step(["git", "init", "-q"], source);
  download(["git", "fetch", "-q", "--depth", "1", REPO, pin.commit], { cwd: source });
  step(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], source);
  const blood = bootstrapCompiler(pin, stage);
  const env = { ...oldest(target), ...jobs() };
  step([blood, "pkg", "fetch"], source, env);
  // Apple's linker would read it as the platform of an iOS build.
  const clean = isIos(target) ? ["-u", "MACOSX_DEPLOYMENT_TARGET"] : [];
  const make = ["env", ...clean, blood, "build"];
  const library = ["--emit", "staticlib", "--rt-prefix", "blood_p2p", "-o", join(built, LIBRARY)];
  const options = target === undefined ? [] : ["--target", target];
  step([...make, "p2p_ffi.main", "--release", ...library, ...options], source, env);
  if (target === undefined) {
    const relay = join(built, "bin/p2p-relay");
    step([...make, "p2p_relay_srv.main", "--release", "-o", relay], source, env);
  }
}
