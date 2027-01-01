// Canonical Rune source-content hash for metadata-only qualification reuse.
//
// Two commits produce the same hash iff every Rune-affecting file in the tree
// has identical content apart from verified root workspace version bumps
// (`Cargo.toml` workspace.package.version and matching workspace path-crate
// versions in `clients/rune/Cargo.lock`). Any code, dependency, workflow,
// toolchain or `clients/rune/Cargo.toml` edit moves the hash and fails closed.
import { createHash } from "node:crypto";
import { git, show } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { isTable, str, type Table } from "../lib/value.ts";
import { Classifier } from "./classify.ts";
import { isInBloodView } from "./rune-macos.ts";

const SEMVER = /^[0-9]+\.[0-9]+\.[0-9]+$/;
const ROOT_MANIFEST = "Cargo.toml";
const RUNE_LOCK = "clients/rune/Cargo.lock";
const NORMALIZED_VERSION = "0.0.0";

function canonicalJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonicalJson).join(",")}]`;
  if (isTable(value)) {
    const entries = Object.keys(value)
      .toSorted()
      .map((key) => `${JSON.stringify(key)}:${canonicalJson(value[key])}`);
    return `{${entries.join(",")}}`;
  }
  return JSON.stringify(value);
}

function sha256(text: string): string {
  return createHash("sha256").update(text).digest("hex");
}

function parseToml(text: string): unknown {
  try {
    return Bun.TOML.parse(text);
  } catch {
    return undefined;
  }
}

/** Normalize Cargo.toml's workspace.package.version -> "0.0.0" and return the original version. */
function normalizeRootManifest(text: string): { version: string; digest: string } | undefined {
  const doc = parseToml(text);
  const workspace = isTable(doc) ? doc["workspace"] : undefined;
  const pkg = isTable(workspace) ? workspace["package"] : undefined;
  if (!isTable(pkg)) return undefined;
  const version = str(pkg["version"]);
  if (version === undefined || !SEMVER.test(version)) return undefined;
  pkg["version"] = NORMALIZED_VERSION;
  return { version, digest: sha256(canonicalJson(doc)) };
}

/**
 * Normalize workspace path-crate entries in clients/rune/Cargo.lock whose
 * version equals the root workspace version. Registry packages, checksums,
 * and Rune's own crate version stay verbatim.
 */
function normalizeRuneLock(text: string, workspaceVersion: string): string | undefined {
  const doc = parseToml(text);
  if (!isTable(doc)) return undefined;
  const packages = doc["package"];
  if (!Array.isArray(packages)) return undefined;
  const normalized: Table[] = [];
  for (const item of packages) {
    if (!isTable(item) || str(item["name"]) === undefined) return undefined;
    if (!("source" in item) && item["version"] === workspaceVersion) {
      normalized.push({ ...item, version: NORMALIZED_VERSION });
    } else {
      normalized.push(item);
    }
  }
  return sha256(canonicalJson({ ...doc, package: normalized }));
}

interface TreeEntry {
  readonly mode: string;
  readonly oid: string;
  readonly path: string;
}

function listTreeBlobs(rev: string, cwd: string): TreeEntry[] | undefined {
  let raw: string;
  try {
    raw = git(["ls-tree", "-r", "-z", rev], cwd);
  } catch {
    return undefined;
  }
  const entries: TreeEntry[] = [];
  for (const record of raw.split("\0")) {
    if (record === "") continue;
    const tab = record.indexOf("\t");
    if (tab < 0) return undefined;
    const [mode, type, oid] = record.slice(0, tab).split(" ");
    const path = record.slice(tab + 1);
    if (type !== "blob") continue;
    if (!mode || !oid || !path) return undefined;
    entries.push({ mode, oid, path });
  }
  return entries;
}

/**
 * Deterministic 64-hex SHA-256 of every Rune-affecting file at `rev`, with
 * only verified root workspace release-metadata version fields normalized.
 * Returns undefined on any git/parse failure (fail closed).
 */
export function runeContentHash(
  rev: string,
  cwd = ROOT,
  classifier = new Classifier(cwd),
): string | undefined {
  const blobs = listTreeBlobs(rev, cwd);
  if (blobs === undefined || blobs.length === 0) return undefined;
  const runeBlobs = blobs
    .filter(({ path }) => classifier.affectsSurface(path, "rune") || isInBloodView(path))
    .toSorted((left, right) => (left.path < right.path ? -1 : left.path > right.path ? 1 : 0));
  if (runeBlobs.length === 0) return undefined;

  let workspaceVersion: string | undefined;
  let manifestDigest: string | undefined;
  if (runeBlobs.some((entry) => entry.path === ROOT_MANIFEST)) {
    const raw = show(rev, ROOT_MANIFEST, cwd);
    if (raw === undefined) return undefined;
    const normalized = normalizeRootManifest(raw);
    if (normalized === undefined) return undefined;
    workspaceVersion = normalized.version;
    manifestDigest = normalized.digest;
  }

  let lockDigest: string | undefined;
  if (runeBlobs.some((entry) => entry.path === RUNE_LOCK)) {
    if (workspaceVersion === undefined) return undefined;
    const raw = show(rev, RUNE_LOCK, cwd);
    if (raw === undefined) return undefined;
    lockDigest = normalizeRuneLock(raw, workspaceVersion);
    if (lockDigest === undefined) return undefined;
  }

  const hash = createHash("sha256");
  hash.update("rune-content-v1\n");
  for (const entry of runeBlobs) {
    if (entry.path === ROOT_MANIFEST && manifestDigest !== undefined) {
      hash.update(`${entry.mode} ${entry.path}\0meta:${manifestDigest}\n`);
    } else if (entry.path === RUNE_LOCK && lockDigest !== undefined) {
      hash.update(`${entry.mode} ${entry.path}\0meta:${lockDigest}\n`);
    } else {
      hash.update(`${entry.mode} ${entry.path}\0blob:${entry.oid}\n`);
    }
  }
  return hash.digest("hex");
}
