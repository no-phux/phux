// Builds the library that the iPhone app links: `web` is the session, input and screen of the browser, and `phone` the
// desktop's own app. `phone` draws with Blood's Metal renderer, which is put into the library, its headers beside it
// in `ui`: a bridging header says `#include "ui/mac/ui_abi.h"`.
import { cpSync, mkdirSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { compilerPath, exclusively, WORK, workspace } from "./desk.ts";

/** Clang's words for each system: the SDK, and the oldest iOS that Blood builds for. */
const SYSTEMS = {
  "ios-arm64": ["iphoneos", "arm64-apple-ios17.4"],
  "ios-sim-arm64": ["iphonesimulator", "arm64-apple-ios17.4-simulator"],
} as const;

/** Runs ARGV with Apple's own tools, also in a Nix shell. */
function apple(argv: readonly string[], cwd: string): number {
  const shell = ["/bin/bash", "-ec", 'source "$0"; exec "$@"'];
  const run = Bun.spawnSync([...shell, join(ROOT, "dev/lib/apple-toolchain-env.sh"), ...argv], {
    cwd,
    env: { BLOOD_JOBS: "4", ...process.env },
    stdio: ["inherit", "inherit", "inherit"],
  });
  return run.exitCode ?? 1;
}

function library(name: string, target: keyof typeof SYSTEMS, out: string): number {
  const names = ["--rt-prefix", "phone", "--emit-header", join(out, "BloodPhone.h")];
  const made = ["--emit", "staticlib", "-o", join(out, "libBloodPhone.a")];
  const build = [compilerPath(), "build", name, "--release", "--target", target, ...names, ...made];
  return apple(build, join(WORK, name));
}

function renderer(target: keyof typeof SYSTEMS, out: string): number {
  const [sdk, triple] = SYSTEMS[target];
  const ui = join(WORK, "pkg/ui");
  // One pattern each: Bun finds nothing for a brace that holds a slash.
  for (const pattern of ["*.h", "mac/*.h"])
    for (const file of new Bun.Glob(pattern).scanSync({ cwd: ui }))
      cpSync(join(ui, file), join(out, "ui", file));
  const object = join(out, "metal_mac.o");
  const clang = [
    "xcrun",
    "--sdk",
    sdk,
    "clang",
    "-target",
    triple,
    "-std=c23",
    "-fobjc-arc",
    "-O2",
  ];
  return (
    apple([...clang, "-c", join(ui, "mac/metal_mac.m"), "-o", object], out) ||
    apple(["xcrun", "ar", "-r", join(out, "libBloodPhone.a"), object], out)
  );
}

if (import.meta.main) {
  const [target, out, name = "web", ...more] = Bun.argv.slice(2);
  if (
    (target !== "ios-arm64" && target !== "ios-sim-arm64") ||
    !out ||
    !isAbsolute(out) ||
    (name !== "web" && name !== "phone") ||
    more.length > 0
  ) {
    console.error(
      "usage: bun tools/src/blood/phone.ts ios-arm64|ios-sim-arm64 ABS_OUT_DIR [web|phone]",
    );
    process.exit(2);
  }
  mkdirSync(out, { recursive: true });
  process.exit(
    exclusively(() => {
      workspace();
      return library(name, target, out) || (name === "phone" ? renderer(target, out) : 0);
    }),
  );
}
