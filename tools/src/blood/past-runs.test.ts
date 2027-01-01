import { expect, test } from "bun:test";
import { failedProofs, failedRun, greens } from "./past-runs.ts";
import type { Proof } from "./proof.ts";

test("a pushed commit is green when the run of its push is, whatever the clock's run came to", () => {
  const [x, y] = ["a".repeat(40), "b".repeat(40)];
  const run = (event: string, conclusion: string, headSha = x): object => ({
    event,
    conclusion,
    headSha,
    displayTitle: "blood",
  });
  const clock = run("workflow_dispatch", "success");
  for (const pushed of ["cancelled", "failure", ""]) {
    expect(greens([clock, run("push", pushed)])).toEqual([]);
  }
  expect(greens([run("workflow_dispatch", "failure"), run("push", "success")])).toEqual([x]);
  // A lane's branch, and what `roll` commits, have no run of a push.
  expect(greens([clock, run("push", "failure", y)])).toEqual([x]);
  expect(greens([{ ...clock, displayTitle: "only client" }])).toEqual([]);
});

test("a failed run counts only on an ancestor commit after the last green one, and not for chosen jobs", () => {
  const [base, failed, head] = ["a".repeat(40), "b".repeat(40), "c".repeat(40)];
  const run = (over: object = {}): object => ({
    conclusion: "failure",
    status: "completed",
    event: "workflow_dispatch",
    headSha: failed,
    displayTitle: "blood",
    ...over,
  });
  const below = (sha: string): boolean => sha === failed || sha === base || sha === head;
  const after = (from: string, sha: string): boolean => from === base && sha === failed;
  expect(failedRun(run(), base, below, after)).toBe(failed);
  expect(failedRun(run({ event: "push" }), base, below, after)).toBe(failed);
  for (const other of [
    { conclusion: "success" },
    { conclusion: "cancelled" },
    { status: "in_progress" },
    { event: "pull_request" },
    { displayTitle: "only pool" },
    { headSha: base },
    { headSha: "d".repeat(40) },
    { headSha: "short" },
  ]) {
    expect(failedRun(run(other), base, below, after)).toBeUndefined();
  }
  expect(failedRun(run(), base, below, () => false)).toBeUndefined();
  expect(failedRun(run(), undefined, below, after)).toBeUndefined();
  expect(failedRun(run(), "short", below, after)).toBeUndefined();
});

test("failed-run proofs keep only complete proofs on the same tree, after the last green commit and below HEAD", () => {
  const sha = (value: string): string => value.repeat(40);
  const [base, failed, proven, before, far, head] = [
    sha("1"),
    sha("2"),
    sha("3"),
    sha("4"),
    sha("5"),
    sha("6"),
  ];
  const [tree, headTree] = [sha("a"), sha("b")];
  const trees = new Map([
    [base, sha("c")],
    [failed, tree],
    [proven, tree],
    [before, tree],
    [far, tree],
    [head, headTree],
  ]);
  const run = (headSha: string, over: object = {}): object => ({
    conclusion: "failure",
    status: "completed",
    event: "workflow_dispatch",
    headSha,
    displayTitle: "blood",
    ...over,
  });
  const said = (id: string, commit: string, over: object = {}): Proof => ({
    run: id,
    sha: commit,
    needs: {},
    engines: {},
    ...over,
  });
  const runs = [
    run(failed),
    run(failed, { displayTitle: "only pool" }),
    run(failed, { status: "in_progress" }),
    run(before),
    run(far),
  ];
  const below = (commit: string): boolean => [base, failed, proven, before, head].includes(commit);
  const after = (from: string, commit: string): boolean =>
    from === base && [failed, proven, far, head].includes(commit);
  let asked = 0;
  const found = failedProofs([{ name: "branch", runs }], base, headTree, {
    below,
    after,
    treeOf: (commit) => {
      const value = trees.get(commit);
      if (value === undefined) throw new Error(`no tree for ${commit}`);
      return value;
    },
    proofs: (commit) => {
      asked++;
      expect(commit).toBe(failed);
      return [
        said("1", proven),
        said("1", proven),
        said("2", proven, { partial: true }),
        said("3", before),
        said("4", far),
        said("5", head),
        said("6", base),
        said("7", "short"),
      ];
    },
  });
  expect(asked).toBe(1);
  expect(found).toEqual([said("1", proven)]);
  expect(
    failedProofs([{ name: "branch", runs }], undefined, headTree, {
      below,
      after,
      treeOf: () => tree,
      proofs: () => [said("1", proven)],
    }),
  ).toEqual([]);
  expect(
    failedProofs([{ name: "branch", runs }], base, "not-a-tree", {
      below,
      after,
      treeOf: () => tree,
      proofs: () => [said("1", proven)],
    }),
  ).toEqual([]);
});
