import { expect, test } from "bun:test";
import { proofOf } from "./proof.ts";

const run = (fields: object): object => ({
  id: "1",
  status: "completed",
  conclusion: "success",
  event: "workflow_dispatch",
  title: "blood",
  sha: "lane",
  tree: "files",
  ...fields,
});
const of = (...runs: object[]): object => proofOf(runs, "landed", "files", "9");

test("the same files are tested once, whatever commit they are in", () => {
  expect(of(run({}))).toEqual({ run: "1", busy: false });
  for (const other of [
    { tree: "others" },
    { conclusion: "failure" },
    { conclusion: null, status: "in_progress" },
    { title: "only client" },
    { id: "9" },
  ]) {
    expect(of(run(other))).toEqual({ run: "", busy: false });
  }
});

test("the clock leaves a commit to the run of its push", () => {
  const push = { event: "push", sha: "landed", status: "in_progress", conclusion: null };
  expect(of(run(push))).toEqual({ run: "", busy: true });
  expect(of(run({ ...push, sha: "older" }))).toEqual({ run: "", busy: false });
  expect(of(run({ ...push, status: "completed", conclusion: "failure" }))).toMatchObject({
    busy: false,
  });
});
