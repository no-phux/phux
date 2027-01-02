// Git ends no download that stands still by itself, and a job then waits until its own limit.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import type { Table } from "../lib/value.ts";
import { action, job, run, steps, uses, workflow } from "./workflows.ts";

const LIMIT = "./.github/actions/stalled-fetch";
const BUN = "./.github/actions/setup-bun";

const edge = workflow("build-edge.yml");
const places: [string, string, Table[]][] = [
  ["setup-rust-lane", LIMIT, steps(action("setup-rust-lane"))],
  ["rune-host", BUN, steps(action("rune-host"))],
  ["native", BUN, steps(job(workflow("blood-rest.yml"), "native"))],
  ["edge, x86_64", BUN, steps(job(edge, "x86_64"))],
  ["edge, aarch64", BUN, steps(job(edge, "aarch64"))],
  ["edge, mac", BUN, steps(job(edge, "mac"))],
];

test.each(places)("%s limits a stalled download before any cargo", (_, by, body) => {
  const limit = body.findIndex((step) => uses(step) === by);
  const first = body.findIndex((step) =>
    /cargo |setup-rust|rustup|build-release|nix develop/.test(run(step)),
  );
  expect(limit).toBeGreaterThanOrEqual(0);
  expect(first).toBeGreaterThan(limit);
});

test("the limit is git's own, for all later steps", () => {
  expect(steps(action("setup-bun")).map(uses)).toContain(LIMIT);
  // It checks out no more than it names.
  expect(readFileSync(repoPath(".github/workflows/main-red.yml"), "utf8")).toContain(
    `${LIMIT.slice(2)}/\n`,
  );
  const [step] = steps(action("stalled-fetch"));
  expect(run(step ?? {})).toMatch(
    /GIT_HTTP_LOW_SPEED_LIMIT=\d+\n.*GIT_HTTP_LOW_SPEED_TIME=\d+\n.*GITHUB_ENV/s,
  );
});
