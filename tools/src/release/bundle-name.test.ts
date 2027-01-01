import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const ROOT = join(import.meta.dir, "../../..");
const run = (...command: string[]) => Bun.spawnSync(command, { cwd: ROOT });
const HEAD = run("git", "rev-parse", "HEAD").stdout.toString().trim();
const TIME = Number(run("git", "log", "-1", "--format=%ct").stdout.toString());

test.each([`blood.${HEAD}`, `next.${HEAD}`, "v2.0.0", "v12.34.56"])(
  "the app of %s says so, with the time of its commit",
  (build) => {
    const file = join(mkdtempSync(join(tmpdir(), "phux-name-")), "phux-build");
    const named = run("bash", "packaging/blood-desktop/bundle.sh", "name", build, file);
    expect(named.stderr.toString()).toBe("");
    expect(readFileSync(file, "utf8")).toBe(`${build}\n`);
    expect(statSync(file).mtimeMs / 1000).toBe(TIME);
  },
);

test.each([
  [`blood.${"0".repeat(40)}`, "names no commit that is here"],
  ["v2.0", "neither vX.Y.Z nor CHANNEL.COMMIT"],
  ["2.0.0", "neither vX.Y.Z nor CHANNEL.COMMIT"],
  ["blood.0", "neither vX.Y.Z nor CHANNEL.COMMIT"],
])("no app is named %s", (build, why) => {
  const file = join(mkdtempSync(join(tmpdir(), "phux-name-")), "phux-build");
  const named = run("bash", "packaging/blood-desktop/bundle.sh", "name", build, file);
  expect(named.exitCode).toBe(1);
  expect(named.stderr.toString()).toContain(why);
});
