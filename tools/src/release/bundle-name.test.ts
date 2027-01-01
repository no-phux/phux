import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { table } from "../lib/value.ts";
import { job, jobs, workflow, workflowNames, workflowText } from "../policy/workflows.ts";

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

test("only the rehearsal builds a release without a tag, and it signs, publishes and keeps nothing", () => {
  const named = workflowNames().filter((file) =>
    Object.values(jobs(workflow(file))).some(
      (each) => table(each["with"] ?? {})["id"] !== undefined,
    ),
  );
  expect(named).toEqual(["release-rehearsal.yml"]);
  const rehearsal = workflow("release-rehearsal.yml");
  for (const id of ["cli-build", "desk-build"]) {
    expect(table(job(rehearsal, id)["with"])["sign"]).toBe(false);
  }
  // build-cli.yml signs unless it is told not to, desk-build.yml only when it is told to.
  const release = workflow("release.yml");
  expect(table(job(release, "cli-build")["with"])["sign"] ?? true).toBe(true);
  expect(table(job(release, "desk-build")["with"])["sign"]).toBe(true);
  // The installer asks for Apple's signature, and of a release it is never kept from that.
  expect(table(job(rehearsal, "install")["with"])["unsigned"]).toBe(true);
  expect(job(release, "desk-install")["with"]).toBeUndefined();
  expect(rehearsal["permissions"]).toEqual({ actions: "read", contents: "read" });
  expect(workflowText("release-rehearsal.yml")).not.toMatch(
    /secrets\.\w|secrets: |gh release|: write/,
  );
});
