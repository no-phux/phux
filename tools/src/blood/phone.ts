// The phone links the same session, input and screen as the browser.
import { mkdirSync } from "node:fs";
import { isAbsolute, join } from "node:path";
import { ROOT } from "../lib/repo.ts";
import { compilerPath, exclusively, WORK, workspace } from "./desk.ts";

const [target, out, name = "web"] = Bun.argv.slice(2);
if (
  (target !== "ios-arm64" && target !== "ios-sim-arm64") ||
  !out ||
  !isAbsolute(out) ||
  (name !== "web" && name !== "phone") ||
  Bun.argv.length > 5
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
    const build = [
      "/bin/bash",
      "-ec",
      'source "$0"; exec "$@"',
      join(ROOT, "dev/lib/apple-toolchain-env.sh"),
      compilerPath(),
      "build",
      name,
      "--target",
      target,
      "--rt-prefix",
      "phone",
      "--emit",
      "staticlib",
      "--emit-header",
      join(out, "BloodPhone.h"),
      "-o",
      join(out, "libBloodPhone.a"),
    ];
    const run = Bun.spawnSync(build, {
      cwd: join(WORK, name),
      env: { BLOOD_JOBS: "4", ...process.env },
      stdio: ["inherit", "inherit", "inherit"],
    });
    return run.exitCode ?? 1;
  }),
);
