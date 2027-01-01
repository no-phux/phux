// A workflow builds the commit its run names, never a moving branch: a
// `github.ref` checkout builds whatever the branch is when the job starts.
import { expect, test } from "bun:test";
import { workflowNames, workflowText } from "./workflows.ts";

const MOVING_REF = /github\.(?:ref|head_ref|ref_name)\b/;

test("no checkout follows the triggering branch", () => {
  for (const name of workflowNames()) {
    for (const [, value] of workflowText(name).matchAll(/^\s+ref: (.+)$/gm)) {
      expect([name, value, MOVING_REF.test(value ?? "")]).toEqual([name, value, false]);
    }
  }
});
