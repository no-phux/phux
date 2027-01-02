// Evaluate the workflow's actual, deliberately JS-compatible expressions.
// This is not a general GitHub expression interpreter: these fixtures use
// only boolean operators, format(), startsWith() and populated contexts.
import { expect, test } from "bun:test";
import { table, type Table } from "../lib/value.ts";
import { concurrencyGroup, evaluate, workflow } from "./workflows.ts";

function context(event: string, overrides: Table = {}): Table {
  return {
    event_name: event,
    actor: "maintainer",
    repository: "no-phux/phux",
    head_ref: "topic",
    ref_name: "topic",
    ref: "refs/heads/topic",
    sha: "a".repeat(40),
    event: {
      head_commit: { message: "fix: ordinary change" },
      pull_request: {
        number: event === "pull_request" ? 1 : 0,
        head: { repo: { full_name: "no-phux/phux" } },
      },
    },
    ...overrides,
  };
}

const group = (owner: Table, github: Table): string => concurrencyGroup(owner, { github });

const CI = workflow("ci.yml");

test.each(["ci.yml", "blood.yml", "rune-macos.yml"])(
  "%s: of main's pushes the newest waits alone, a release waits for none, and none is stopped",
  (file) => {
    const owner = workflow(file);
    const push = context("push", { ref: "refs/heads/main", ref_name: "main" });
    const newer = { ...push, sha: "b".repeat(40) };
    // tools/src/routing/last-green.ts plans the newest from all that gave way to it.
    expect(group(owner, push)).toBe(group(owner, newer));
    const release = { ...push, event: { head_commit: { message: "chore: release main (#1)" } } };
    expect(group(owner, release)).not.toBe(group(owner, push));
    expect(group(owner, release)).not.toBe(group(owner, { ...release, sha: newer.sha }));
    // By hand it is apart from the pushes.
    const byHand = context("workflow_dispatch", { ref: "refs/heads/main", ref_name: "main" });
    expect(group(owner, byHand)).not.toBe(group(owner, push));
    const limit = table(owner["concurrency"]);
    expect(evaluate(limit["cancel-in-progress"], { github: push })).toBe(false);
    // With `max` the older ones would stay.
    expect(limit["queue"]).toBeUndefined();
  },
);

test("PR updates, close and dispatch share a group without crossing repo/ref boundaries", () => {
  const pr = context("pull_request", { ref: "refs/pull/1/merge" });
  const dispatch = context("workflow_dispatch");
  expect(group(CI, pr)).toBe(group(CI, dispatch));
  expect(group(CI, { ...dispatch, ref: "refs/tags/topic" })).not.toBe(group(CI, pr));
  expect(group(CI, { ...pr, ref: "refs/heads/main" })).toBe(group(CI, pr));
  const fork = {
    ...pr,
    head_ref: "bar",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux-foo" } } } },
  };
  expect(group(CI, fork)).not.toBe(
    group(CI, { ...dispatch, ref_name: "foo-bar", ref: "refs/heads/foo-bar" }),
  );
  for (const event of ["pull_request", "workflow_dispatch"]) {
    expect(
      evaluate(table(CI["concurrency"])["cancel-in-progress"], { github: context(event) }),
    ).toBe(true);
  }
});
