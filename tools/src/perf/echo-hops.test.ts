import { expect, test } from "bun:test";
import { repoPath } from "../lib/repo.ts";

test("the typing gate's arithmetic holds", () => {
  const run = Bun.spawnSync(["python3", repoPath("benchmarks/echo_hops.py"), "selftest"]);
  expect(run.stderr.toString()).toBe("");
  expect(run.exitCode).toBe(0);
});
