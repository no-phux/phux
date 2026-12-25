import { expect, test } from "bun:test";
import { appChange, builtFrom } from "./desk-plan.ts";

test.each<[string, boolean]>([
  ["blood/desktop/app/main.blood", true],
  ["blood/client/state/core.blood", true],
  [".config/blood-toolchain.json", true],
  ["packaging/blood-desktop/bundle.sh", true],
  ["packaging/sign-macos-desktop.sh", true],
  ["blood/client/state/far_tests.blood", false],
  ["blood/desktop/scripts/tabs.desk", false],
  ["blood/parity/results.json", false],
  ["crates/phux/src/main.rs", false],
])("%s makes a new app: %p", (path, isNew) => {
  expect(appChange(["docs/install.md", path])).toBe(isNew ? path : undefined);
});

test("only an app that BLOOD built, and that is still there, is the last one", () => {
  const sha = (digit: string) => digit.repeat(40);
  const app = (head_sha: string, run = {}, expired = false) => ({
    expired,
    workflow_run: {
      head_sha,
      head_branch: "BLOOD",
      repository_id: 1,
      head_repository_id: 1,
      ...run,
    },
  });
  const artifacts = [
    app(sha("a"), { head_branch: "blooddesk/pack" }),
    app(sha("b"), { head_repository_id: 2 }),
    app(sha("c"), {}, true),
    app(sha("d")),
    app(sha("e")),
  ];
  expect(builtFrom({ artifacts })).toEqual([sha("d"), sha("e")]);
  expect(builtFrom({})).toEqual([]);
});
