import { expect, test } from "bun:test";
import type { Api } from "../lib/github.ts";
import { find, keyOf, withImports } from "./same-rust.ts";

const file = (path: string, blob: string): string => `100644 blob ${blob}\t${path}`;
const key = (path: string, blob: string, ...others: string[]): string =>
  keyOf([file("Cargo.lock", "1"), file(path, blob)].join("\n"), others);

test("what cargo does not see makes no other phux", () => {
  for (const path of ["blood/desktop/desk.blood", ".github/workflows/blood.yml", "tools/main.ts"]) {
    expect(key(path, "1")).toBe(key(path, "2"));
  }
});

test("all else does, and so do the engine and the compiler", () => {
  const seen = ["crates/phux/src/lib.rs", "docs/building.md", "bloodless/new", "new.toml"];
  seen.push(".github/workflows/build-cli.yml", ".github/actions/blood-engine/action.yml");
  for (const path of seen) {
    expect(key(path, "1")).not.toBe(key(path, "2"));
  }
  expect(key("a", "1", "engine-1")).not.toBe(key("a", "1", "engine-2"));
});

test("a phux comes from a green package run of a commit on BLOOD", () => {
  const own = { id: 1 };
  const good = {
    id: 7,
    path: ".github/workflows/blood.yml",
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "success",
    display_title: "blood",
    head_sha: "a",
    head_repository: own,
    repository: own,
    head_commit: { tree_id: "files" },
    created_at: "2026-01-01T10:00:00Z",
  };
  const from = (run: object, landed: string | null = "files"): string | undefined => {
    const artifact = {
      id: 9,
      name: "phux",
      created_at: "2026-01-01T10:30:00Z",
      expired: false,
      digest: `sha256:${"0".repeat(64)}`,
      workflow_run: { id: 7, head_sha: "a" },
    };
    const github: Api = {
      json: (path) => (path.includes("/runs/") ? { ...good, ...run } : { artifacts: [artifact] }),
      bytes: () => new Uint8Array(),
    };
    return find("phux", github, () => landed ?? undefined)?.run;
  };
  expect(from({})).toBe("7");
  expect(from({}, null)).toBeUndefined();
  expect(from({ conclusion: "failure" })).toBeUndefined();
  expect(from({ event: "pull_request" })).toBeUndefined();
  expect(from({ head_repository: { id: 2 } })).toBeUndefined();
  expect(from({ display_title: "only pool" })).toBeUndefined();
});

test("what builds the engine is all that its builder imports", () => {
  const files = withImports("tools/src/dev/blood.ts");
  expect(files).toContain("tools/src/dev/blood.ts");
  expect(files).toContain("tools/src/dev/shell.ts");
  // Only another of them imports this one.
  expect(withImports("tools/src/dev/blood-notice.ts")).toContain("tools/src/lib/output.ts");
  expect(files).toContain("tools/src/lib/output.ts");
});
