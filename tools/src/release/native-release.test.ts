import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { WORKSPACE_LOCKS } from "../cargo/release-orchestration.ts";
import { git } from "../lib/git.ts";
import { classifyDetection, detect, type Detection } from "../routing/detect.ts";
import { artifactName, findValidation, type Receipt, type Source } from "../routing/receipt.ts";
import { runeMacosPlan } from "../routing/rune-macos.ts";
import { plan, planOutputs } from "../routing/plan.ts";
import { applyRuneGate, nativeReleaseProof, releaseRefusal } from "./publish-plan.ts";

const repo = mkdtempSync(join(tmpdir(), "phux-native-release-"));
const events = mkdtempSync(join(tmpdir(), "phux-native-events-"));
const FIXTURE_TIMEOUT_MS = 30_000;
git(["init", "--quiet"], repo);
git(["config", "user.email", "native@example.invalid"], repo);
git(["config", "user.name", "Native proof fixture"], repo);
git(["config", "core.hooksPath", "/dev/null"], repo);

interface Commit {
  sha: string;
  tree: string;
}

function commit(files: Record<string, string>): Commit {
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(repo, path)), { recursive: true });
    writeFileSync(join(repo, path), text);
  }
  git(["add", "--all"], repo);
  git(["commit", "--quiet", "-m", "fixture"], repo);
  const [sha, tree] = git(["rev-parse", "HEAD", "HEAD^{tree}"], repo).trim().split("\n");
  if (!sha || !tree) throw new Error("Fixture commit or tree is missing");
  return { sha, tree };
}

const metadata = (version: string) => ({
  "Cargo.toml": `[workspace.package]\nversion = "${version}"\n`,
  ...Object.fromEntries(
    WORKSPACE_LOCKS.map((path) => [
      path,
      `version = 3\n[[package]]\nname = "phux"\nversion = "${version}"\n`,
    ]),
  ),
});
const base = commit(metadata("0.1.0"));
const a = commit({ "crates/phux-client-runtime/src/lib.rs": "// native change\n" });
const b = commit({ "docs/fixture.md": "Documentation only.\n" });
const c = commit(metadata("0.2.0"));

afterAll(() => {
  rmSync(repo, { recursive: true, force: true });
  rmSync(events, { recursive: true, force: true });
}, FIXTURE_TIMEOUT_MS);

function detection(before: Commit, after: Commit): Detection {
  const path = join(events, `${before.sha}-${after.sha}.json`);
  writeFileSync(path, JSON.stringify({ before: before.sha, after: after.sha }));
  return detect("push", path, repo);
}

let metadataChange: Detection;
let nativePush: Detection;
let docsPush: Detection;
// Git subprocesses have a fixture budget of their own. The assertions below
// reuse these observations and the immutable tree ids from the fixture commits.
beforeAll(() => {
  metadataChange = detection(b, c);
  nativePush = detection(base, b);
  docsPush = detection(a, b);
}, FIXTURE_TIMEOUT_MS);

function receipt(commit: Commit): Receipt {
  return {
    schema: 2,
    tree: commit.tree,
    workflow: ".github/workflows/rune-macos.yml",
    coverage: "macos,rune_ios",
  };
}

function proof(head: Commit, state: string, built = head) {
  const candidate = receipt(head);
  const saved = receipt(built);
  const run = {
    event: "push",
    head_branch: "main",
    head_sha: built.sha,
    path: saved.workflow,
    conclusion: state === "absent" ? "success" : state,
    head_repository: { full_name: "owner/project" },
    repository: { full_name: "owner/project" },
  };
  const source: Source = {
    json(path) {
      if (path.endsWith("/runs/3")) return run;
      if (path.includes("/git/commits/")) return { tree: { sha: saved.tree } };
      return {
        artifacts:
          state === "absent"
            ? []
            : [
                {
                  workflow_run: { id: 3 },
                  expired: false,
                  size_in_bytes: 400,
                },
              ],
      };
    },
    download(runId, name, dir) {
      expect(runId).toBe("3");
      expect(name).toBe(artifactName(candidate));
      writeFileSync(join(dir, "receipt.json"), JSON.stringify(saved));
    },
  };
  const qualified = findValidation(candidate, "owner/project", source, head.sha) !== undefined;
  return nativeReleaseProof(head.sha, String(run.conclusion), qualified);
}

function publish(sha: string, native: ReturnType<typeof proof>) {
  return applyRuneGate(
    { publish: ["v1.2.3"], delete: [], wait: false, fail: undefined, blocked: "" },
    sha,
    () => native,
    () => sha,
  );
}

test("metadata C qualifies Apple and preserves main's native/icount policy without changing product routing", () => {
  expect(metadataChange.kind).toBe("release-metadata");
  const classification = classifyDetection(metadataChange);
  expect(classification.needed.size).toBe(0);
  const options = { pullRequestFast: true, scope: { kind: "none" as const } };
  expect([...plan(classification, "pull_request", options).lanes]).toEqual(["guards"]);
  expect(planOutputs(plan(classification, "push", options), classification)).toMatchObject({
    native: true,
    icount: true,
    rune: false,
  });
  const native = classifyDetection(metadataChange, "qualify-rune");
  expect(runeMacosPlan(native, "push")).toEqual({
    macos: true,
    ios: true,
    coverage: "macos,rune_ios",
  });
  expect(runeMacosPlan(native, "pull_request").coverage).toBe("");
});

test.each(["pending", "failure", "cancelled", "absent"])(
  "A native change, B docs, C metadata cannot erase %s native proof",
  (state) => {
    const native = proof(c, state);
    expect(native.evidence).toBe(c.sha);
    expect(releaseRefusal("success", c.sha, native.state)).toBeDefined();
    expect(publish(c.sha, native).publish).toEqual([]);
  },
);

test("a native A..B push qualifies even though head B only changes docs", () => {
  const actualPush = classifyDetection(nativePush, "qualify-rune");
  expect(runeMacosPlan(actualPush, "push")).toMatchObject({ macos: true, ios: true });
  // Looking only at B's parent diff would see no Rune inputs.
  expect(classifyDetection(docsPush).needed.has("rune")).toBe(false);
});

test.each(["pending", "failure", "cancelled", "absent"])(
  "a docs-only head B cannot erase %s native proof",
  (state) => {
    const native = proof(b, state);
    expect(releaseRefusal("success", b.sha, native.state)).toBeDefined();
    expect(publish(b.sha, native).publish).toEqual([]);
  },
);

test("only the fully qualified release SHA, not ancestor proof, can ship", () => {
  for (const head of [b, c]) {
    const native = proof(head, "success");
    expect(releaseRefusal("success", head.sha, native.state)).toBeUndefined();
    expect(publish(head.sha, native).publish).toEqual(["v1.2.3"]);
    const ancestor = proof(head, "success", a);
    expect(releaseRefusal("success", head.sha, ancestor.state)).toBeDefined();
    expect(publish(head.sha, ancestor).publish).toEqual([]);
  }
});
