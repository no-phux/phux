// Library crate rules CONTRIBUTING.md used to state in prose: only
// phux-protocol is published, library crates forbid `unsafe`, and their
// public items carry doc comments. Crates that predate a rule are listed
// here; the lists only shrink (a listed crate that now complies fails until
// it is removed).
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const PUBLISHED = new Set(["phux-protocol"]);

/** Crates that do not `forbid`/`deny(unsafe_code)` at the crate root yet. */
const UNSAFE_ALLOWED = new Set([
  "phux-agent-session",
  "phux-beneath",
  "phux-client-ffi",
  "phux-crash",
  "phux-design",
  "phux-frozen",
  "phux-git",
  "phux-plugin",
  "phux-resource",
  "phux-server",
  "phux-server-testkit",
  "phux-terminal",
  "phux-terminal-api",
  "phux-usage",
  "phux-wire-fixtures",
]);

/** Crates that do not `deny(missing_docs)` at the crate root yet. */
const DOCS_OPTIONAL = new Set([
  "phux",
  "phux-agent-host",
  "phux-agent-session",
  "phux-client-core",
  "phux-client-ffi",
  "phux-crash",
  "phux-design",
  "phux-frozen",
  "phux-git",
  "phux-perf",
  "phux-plugin",
  "phux-producer",
  "phux-resource",
  "phux-server-testkit",
  "phux-terminal",
  "phux-terminal-api",
  "phux-usage",
  "phux-wire-fixtures",
]);

const crates = readdirSync(repoPath("crates")).filter((name) =>
  existsSync(repoPath(`crates/${name}/Cargo.toml`)),
);

function libRoot(name: string): string | undefined {
  const path = repoPath(`crates/${name}/src/lib.rs`);
  return existsSync(path) ? readFileSync(path, "utf8") : undefined;
}

const UNSAFE = /^#!\[(forbid|deny)\([^)]*\bunsafe_code\b/m;
const DOCS = /^#!\[(forbid|deny)\([^)]*\bmissing_docs\b/m;

test("only phux-protocol is published", () => {
  const published = crates.filter(
    (name) =>
      !/^publish = false$/m.test(readFileSync(repoPath(`crates/${name}/Cargo.toml`), "utf8")),
  );
  expect(published).toEqual([...PUBLISHED]);
});

test("library crates forbid unsafe code unless listed", () => {
  const libs = crates.filter((name) => libRoot(name) !== undefined);
  const missing = libs.filter((n) => !UNSAFE.test(libRoot(n) ?? "") && !UNSAFE_ALLOWED.has(n));
  const stale = [...UNSAFE_ALLOWED].filter(
    (n) => !libs.includes(n) || UNSAFE.test(libRoot(n) ?? ""),
  );
  expect({ missing, stale }).toEqual({ missing: [], stale: [] });
});

test("library crates deny missing docs unless listed", () => {
  const libs = crates.filter((name) => libRoot(name) !== undefined);
  const missing = libs.filter((n) => !DOCS.test(libRoot(n) ?? "") && !DOCS_OPTIONAL.has(n));
  const stale = [...DOCS_OPTIONAL].filter((n) => !libs.includes(n) || DOCS.test(libRoot(n) ?? ""));
  expect({ missing, stale }).toEqual({ missing: [], stale: [] });
});
