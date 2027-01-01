// Canonical Rune content hashing and metadata-only qualification reuse.
import { afterAll, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { git } from "../lib/git.ts";
import type { Table } from "../lib/value.ts";
import { Classifier } from "./classify.ts";
import { runeContentHash } from "./content-hash.ts";
import {
  contentArtifactName,
  findContentValidation,
  type ContentReceipt,
  type Source,
} from "./receipt.ts";

const repo = mkdtempSync(join(tmpdir(), "phux-content-hash-"));
git(["init", "--quiet"], repo);
git(["config", "user.email", "content-hash@example.invalid"], repo);
git(["config", "user.name", "Content hash fixture"], repo);
git(["config", "core.hooksPath", "/dev/null"], repo);

function commit(files: Record<string, string>): string {
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(repo, path)), { recursive: true });
    writeFileSync(join(repo, path), text);
  }
  git(["add", "--all"], repo);
  git(["commit", "--quiet", "-m", "fixture"], repo);
  return git(["rev-parse", "HEAD"], repo).trim();
}

const manifest = (version: string) =>
  `[workspace]\nmembers = ["crates/phux-core"]\n[workspace.package]\nversion = "${version}"\n`;

const runeLock = (workspaceVersion: string, runeVersion = "0.1.91", depChecksum = "aaa") =>
  `version = 3\n\n[[package]]\nname = "phux-core"\nversion = "${workspaceVersion}"\n\n[[package]]\nname = "phux-rune-ios"\nversion = "${runeVersion}"\n\n[[package]]\nname = "serde"\nversion = "1.0.230"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "${depChecksum}"\n`;

const base = commit({
  "Cargo.toml": manifest("0.178.0"),
  "crates/phux-core/Cargo.toml":
    '[package]\nname = "phux-core"\nversion.workspace = true\nedition = "2024"\n',
  "crates/phux-core/src/lib.rs": "pub fn answer() -> u32 { 42 }\n",
  "clients/rune/Cargo.toml": '[workspace]\nmembers = ["android", "ios/bridge"]\n',
  "clients/rune/ios/bridge/Cargo.toml":
    '[package]\nname = "phux-rune-ios"\nversion = "0.1.0"\nedition = "2024"\n[dependencies]\nphux-core = { path = "../../../../crates/phux-core" }\n',
  "clients/rune/android/Cargo.toml":
    '[package]\nname = "phux-rune-android"\nversion = "0.1.0"\nedition = "2024"\n[dependencies]\nphux-core = { path = "../../../crates/phux-core" }\n',
  "clients/rune/Cargo.lock": runeLock("0.178.0"),
  "clients/rune/src/main.rs": "fn main() {}\n",
  "docs/guide.md": "Initial guide.\n",
  "CHANGELOG.md": "# Changelog\n",
});

const afterDocs = commit({
  "docs/guide.md": "Updated guide.\n",
});

const afterMetadata = commit({
  "Cargo.toml": manifest("0.179.0"),
  "clients/rune/Cargo.lock": runeLock("0.179.0"),
  "CHANGELOG.md": "# Changelog\n\n## 0.179.0\n",
});

const afterLockMismatch = commit({
  "Cargo.toml": manifest("0.180.0"),
  // Forgot to bump clients/rune/Cargo.lock to 0.180.0!
  "clients/rune/Cargo.lock": runeLock("0.179.0"),
});

const afterCodeChange = commit({
  "Cargo.toml": manifest("0.179.0"),
  "clients/rune/Cargo.lock": runeLock("0.179.0"),
  "crates/phux-core/src/lib.rs": "pub fn answer() -> u32 { 43 }\n",
});

const afterRegistryChange = commit({
  "crates/phux-core/src/lib.rs": "pub fn answer() -> u32 { 42 }\n",
  "clients/rune/Cargo.lock": runeLock("0.179.0", "0.1.91", "bbb"),
});

const beforeView = runeContentHash(afterRegistryChange, repo);
const afterViewChange = commit({ "blood/phone/phone.blood": "// The view.\n" });

afterAll(() => {
  rmSync(repo, { recursive: true, force: true });
});

test("docs and verified root release-please bumps preserve the Rune content hash", () => {
  const classifier = new Classifier();
  const hBase = runeContentHash(base, repo, classifier);
  const hDocs = runeContentHash(afterDocs, repo, classifier);
  const hMeta = runeContentHash(afterMetadata, repo, classifier);
  expect(hBase).toMatch(/^[a-f0-9]{64}$/);
  expect(hDocs).toBe(hBase);
  expect(hMeta).toBe(hBase);
  // Also succeeds deterministically on the real repository checkout.
  expect(runeContentHash("HEAD")).toMatch(/^[a-f0-9]{64}$/);
});

test("code, lock mismatch, or registry edits move the Rune content hash", () => {
  const classifier = new Classifier();
  const hBase = runeContentHash(base, repo, classifier);
  expect(runeContentHash(afterLockMismatch, repo, classifier)).not.toBe(hBase);
  expect(runeContentHash(afterCodeChange, repo, classifier)).not.toBe(hBase);
  expect(runeContentHash(afterRegistryChange, repo, classifier)).not.toBe(hBase);
});

test("a changed Blood view moves the Rune content hash", () => {
  expect(beforeView).toMatch(/^[a-f0-9]{64}$/);
  expect(runeContentHash(afterViewChange, repo)).not.toBe(beforeView);
});

test("content validation reuses verified main-push qualification and fails closed on mismatch or failure", () => {
  const classifier = new Classifier();
  const hash = runeContentHash(afterMetadata, repo, classifier);
  if (hash === undefined) throw new Error("expected content hash");
  const expected: ContentReceipt = {
    schema: 2,
    content_hash: hash,
    workflow: ".github/workflows/rune-macos.yml",
    coverage: "rune_ios",
  };
  let run: Table = {
    conclusion: "success",
    event: "push",
    head_branch: "main",
    head_sha: base,
    path: expected.workflow,
    head_repository: { full_name: "owner/project" },
    repository: { full_name: "owner/project" },
  };
  const artifact: Table = { id: 7, workflow_run: { id: 9 }, expired: false, size_in_bytes: 300 };
  const source: Source = {
    json(path) {
      if (path.endsWith("/runs/9")) return run;
      return { artifacts: [artifact] };
    },
    download(runId, name, dir) {
      expect([runId, name]).toEqual(["9", contentArtifactName(expected)]);
      writeFileSync(join(dir, "receipt.json"), JSON.stringify(expected));
    },
  };
  const hashOf = (sha: string) => runeContentHash(sha, repo, classifier);

  // Base passed main push rune-macos -> metadata commit C reuses it.
  expect(findContentValidation(expected, "owner/project", hashOf, source)).toBe(9);
  // A failed main push cannot qualify C (A red -> B docs -> C metadata).
  run = { ...run, conclusion: "failure" };
  expect(findContentValidation(expected, "owner/project", hashOf, source)).toBeUndefined();
  // A run whose commit had different code cannot forge C's content receipt.
  run = { ...run, conclusion: "success", head_sha: afterCodeChange };
  expect(findContentValidation(expected, "owner/project", hashOf, source)).toBeUndefined();
  // A non-main push branch cannot qualify C.
  run = { ...run, head_sha: base, head_branch: "topic" };
  expect(findContentValidation(expected, "owner/project", hashOf, source)).toBeUndefined();
  // A workflow_dispatch run cannot qualify C.
  run = { ...run, head_branch: "main", event: "workflow_dispatch" };
  expect(findContentValidation(expected, "owner/project", hashOf, source)).toBeUndefined();
});
