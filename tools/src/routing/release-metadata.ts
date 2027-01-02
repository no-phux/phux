// Release-please version bumps are not compile inputs.
//
// A root release PR rewrites version fields, the changelog, and skill version
// lines; treating those as binary inputs rebuilt FFI, Zig and the CLI. Fail
// closed: any other hunk, path, or unreadable side keeps the normal routes.
import { ROOT_TRAIN, WORKSPACE_LOCKS } from "../cargo/release-orchestration.ts";
import { deepEqual, isTable, str, type Table } from "../lib/value.ts";

const SEMVER = /^[0-9]+\.[0-9]+\.[0-9]+$/;
/** An integration also goes out before a release, under npm's tag `next`. It was `blood` while phux 2.0 was made. */
const INTEGRATION = /^[0-9]+\.[0-9]+\.[0-9]+(-(next|blood)\.[0-9]+)?$/;
const SKILL_VERSION =
  /^(\s*)version:\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*#\s*x-release-please-version\s*$/;

type Check = (before: string, after: string) => boolean;

function parse(text: string, format: "toml" | "json"): unknown {
  try {
    return format === "toml" ? Bun.TOML.parse(text) : JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** Remove and return `version` from a parsed document's `path` table. */
function takeVersion(document: unknown, path: string[]): string | undefined {
  let current = document;
  for (const key of path) current = isTable(current) ? current[key] : undefined;
  if (!isTable(current)) return undefined;
  const version = str(current["version"]);
  delete current["version"];
  return version;
}

/** Both sides are equal apart from a valid `version` under `path`. */
function versionOnly(format: "toml" | "json", pattern: RegExp, path: string[] = []): Check {
  return (before, after) => {
    const [old, now] = [parse(before, format), parse(after, format)];
    const versions = [takeVersion(old, path), takeVersion(now, path)];
    return versions.every((version) => pattern.test(version ?? "")) && deepEqual(old, now);
  };
}

export const workspaceManifestOnly = versionOnly("toml", SEMVER, ["workspace", "package"]);
const integrationManifestOnly = versionOnly("json", INTEGRATION);

/** Path packages by name and registry packages in order, or undefined if malformed. */
function splitLock(text: string): { path: Map<string, Table>; registry: Table[] } | undefined {
  const document = parse(text, "toml");
  const packages = isTable(document) ? (document["package"] ?? []) : undefined;
  if (!Array.isArray(packages)) return undefined;
  const path = new Map<string, Table>();
  const registry: Table[] = [];
  for (const entry of packages) {
    const name = isTable(entry) ? str(entry["name"]) : undefined;
    if (!isTable(entry) || name === undefined) return undefined;
    if ("source" in entry) registry.push(entry);
    else if (path.has(name)) return undefined;
    else path.set(name, entry);
  }
  return { path, registry };
}

export const workspaceLockOnly: Check = (before, after) => {
  const [old, now] = [splitLock(before), splitLock(after)];
  if (!old || !now || !deepEqual(old.registry, now.registry) || old.path.size !== now.path.size)
    return false;
  // A crate the bump leaves alone (the Rune client's alpha) may keep any version.
  return [...old.path].every(([name, { version: was, ...previous }]) => {
    const { version, ...current } = now.path.get(name) ?? {};
    const moved = version !== was;
    return (
      now.path.has(name) &&
      deepEqual(previous, current) &&
      (!moved || SEMVER.test(str(version) ?? ""))
    );
  });
};

export const manifestOnly: Check = (before, after) => {
  const [old, now] = [parse(before, "json"), parse(after, "json")];
  if (!isTable(old) || !isTable(now)) return false;
  const keys = Object.keys(old);
  if (!deepEqual(keys.toSorted(), Object.keys(now).toSorted())) return false;
  return keys.every((path) => {
    const pattern = path.startsWith("integrations/") ? INTEGRATION : SEMVER;
    return [old[path], now[path]].every((value) => pattern.test(str(value) ?? ""));
  });
};

export const skillOnly: Check = (before, after) => {
  const [old, now] = [before.split(/\r?\n/), after.split(/\r?\n/)];
  return (
    old.length === now.length &&
    old.every((line, index) => {
      const next = now[index] ?? "";
      return line === next || (SKILL_VERSION.test(line) && SKILL_VERSION.test(next));
    })
  );
};

const CHECKS: Record<string, Check> = {
  "Cargo.toml": workspaceManifestOnly,
  ...Object.fromEntries(WORKSPACE_LOCKS.map((lock) => [lock, workspaceLockOnly])),
  [ROOT_TRAIN.manifest]: manifestOnly,
  ".agents/skills/using-phux/SKILL.md": skillOnly,
  ".agents/skills/using-phux-mcp/SKILL.md": skillOnly,
  // Node release packages in release-please-config.json, not arbitrary package.json files.
  "integrations/pi/package.json": integrationManifestOnly,
  "integrations/opencode-v2/package.json": integrationManifestOnly,
  "integrations/omp/package.json": integrationManifestOnly,
  "integrations/grok/package.json": integrationManifestOnly,
  "integrations/claude/package.json": integrationManifestOnly,
};

export type ReadPair = (
  path: string,
) => readonly [string | undefined, string | undefined] | undefined;

/**
 * A workspace version bump moves every lock with it. One that leaves a lock
 * behind breaks `--locked` builds, so it takes the normal routes and fails
 * there instead of skipping straight to a release.
 */
function locksMoveWithWorkspace(paths: readonly string[]): boolean {
  return !paths.includes("Cargo.toml") || WORKSPACE_LOCKS.every((lock) => paths.includes(lock));
}

/** True when every path is release metadata and each side differs only in versions. */
export function releaseMetadataOnly(paths: readonly string[], readPair: ReadPair): boolean {
  if (paths.length === 0 || !locksMoveWithWorkspace(paths)) return false;
  // Reject a mixed diff before asking Git to load any of its (large) locks.
  const checks = paths.map((path) => ({ path, check: metadataCheck(path) }));
  if (checks.some(({ check }) => check === undefined)) return false;
  return checks.every(({ path, check }) => {
    const [before, after] = readPair(path) ?? [];
    return before !== undefined && after !== undefined && check?.(before, after) === true;
  });
}

function metadataCheck(path: string): Check | undefined {
  if (/(^|\/)CHANGELOG\.md$/.test(path)) return () => true;
  return Object.hasOwn(CHECKS, path) ? CHECKS[path] : undefined;
}
