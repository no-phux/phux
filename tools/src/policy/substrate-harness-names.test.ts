// The substrate names no agent harness.
//
// phux is horizontal by composition: the substrate crates below carry a
// harness as data (a provider string on the wire, a rule file under
// crates/phux-agent-rules/rules/), and the apps and integrations above them
// know what `claude` or `codex` is. A harness name in substrate production
// code is a vertical leaking down: the next harness then needs a substrate
// change. crates/phux-resource/tests/substrate_boundary.rs holds the wider
// kind-neutral rule for that one crate; this holds the harness rule for all
// of them, from one scanner, in the compile-free `guards` lane.
//
// Production code is what ships: comments and doc comments, `#[cfg(test)]`
// items, and modules declared behind a test gate are not read
// (rust-production.ts). String literals are.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { basename } from "node:path";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";
import { productionFiles } from "./rust-production.ts";

/** Crates every app builds on. None may know which harness it is serving. */
const SUBSTRATE = [
  "phux-client-runtime",
  "phux-core",
  "phux-protocol",
  "phux-resource",
  "phux-terminal-api",
  "phux-vt",
];

/** Harnesses with an integration but no screen rule file. */
const OTHER_HARNESSES = ["muse"];

type Allowed = Readonly<Record<string, { names: readonly string[]; why: string }>>;

/**
 * Production files that may name a harness, and why. An entry is an
 * example in text a person reads, never a branch on the name; a branch
 * belongs in the app that serves the harness.
 */
const ALLOWED: Allowed = {
  "crates/phux-protocol/src/kinds/resource_catalog.rs": {
    names: ["claude"],
    why: "the catalog's description of the agent-session `producer` field gives one example provider",
  },
};

const REMEDY =
  "The substrate carries a harness as data and never names one. Move the harness-specific " +
  "code to the app that serves it (crates/phux-agent-rules, crates/phux-agent-session, " +
  "crates/phux-terminal, or its package under integrations/) and pass the substrate a " +
  "provider string. Only an example in text a person reads may stay: list the file under " +
  "ALLOWED in tools/src/policy/substrate-harness-names.test.ts with the reason.";

/** Every harness phux knows by name: one rule file each, plus the listed others. */
function harnesses(): string[] {
  const rules = [...new Glob("crates/phux-agent-rules/rules/*.toml").scanSync(ROOT)];
  return [...rules.map((path) => basename(path, ".toml")), ...OTHER_HARNESSES].sort();
}

function substrateSources(): Record<string, string> {
  const paths = [...new Glob(`crates/{${SUBSTRATE.join(",")}}/src/**/*.rs`).scanSync(ROOT)];
  return Object.fromEntries(
    paths.sort().map((path) => [path, readFileSync(repoPath(path), "utf8")]),
  );
}

/**
 * The lowercased words of `line`: each run of letters and digits, its
 * `CamelCase` pieces, and each two adjacent pieces joined, so `OpenCodeV2`,
 * `CLAUDE_CODE_SSE_PORT` and `"codex"` all yield their harness.
 */
function words(line: string): Set<string> {
  const found = new Set<string>();
  for (const run of line.match(/[A-Za-z0-9]+/g) ?? []) {
    found.add(run.toLowerCase());
    const pieces = (run.match(/[A-Z]?[a-z0-9]+|[A-Z]+(?![a-z])/g) ?? []).map((piece) =>
      piece.toLowerCase(),
    );
    pieces.forEach((piece, index) => {
      found.add(piece);
      found.add(piece + (pieces[index + 1] ?? ""));
    });
  }
  return found;
}

/** The harnesses `line` names. A hyphenated name matches joined or with `_` too. */
function named(line: string, names: readonly string[]): string[] {
  const lower = line.toLowerCase();
  const whole = words(line);
  return names.filter((name) =>
    name.includes("-")
      ? [name, name.replaceAll("-", "_"), name.replaceAll("-", "")].some((form) =>
          lower.includes(form),
        )
      : whole.has(name),
  );
}

/** One failure per harness name per line of production code, and per stale allowance. */
function failures(
  files: Readonly<Record<string, string>>,
  names: readonly string[],
  allowed: Allowed,
): string[] {
  const used = new Set<string>();
  const found = Object.entries(productionFiles(files)).flatMap(([path, text]) =>
    text.split("\n").flatMap((line, index) =>
      named(line, names).flatMap((name) => {
        if (allowed[path]?.names.includes(name) === true) {
          used.add(`${path} ${name}`);
          return [];
        }
        return [`${path}:${index + 1}: names the harness \`${name}\`. ${REMEDY}`];
      }),
    ),
  );
  const stale = Object.entries(allowed).flatMap(([path, { names: listed }]) =>
    listed
      .filter((name) => !used.has(`${path} ${name}`))
      .map((name) => `${path}: ALLOWED lists \`${name}\`, which it no longer names; remove it`),
  );
  return [...found, ...stale];
}

test("no substrate crate names an agent harness in production code", () => {
  const names = harnesses();
  expect(names).toContain("claude");
  expect(names).toContain("codex");
  const files = substrateSources();
  for (const crate of SUBSTRATE) {
    expect(Object.keys(files)).toContain(`crates/${crate}/src/lib.rs`);
  }
  expect(failures(files, names, ALLOWED)).toEqual([]);
});

test("every allowance says why", () => {
  for (const { names, why } of Object.values(ALLOWED)) {
    expect(names.length).toBeGreaterThan(0);
    expect(why.length).toBeGreaterThan(20);
  }
});

test("a harness name in production code is refused, by file and line, with the remedy", () => {
  const names = ["claude", "codex", "cursor-agent", "opencode", "pi"];
  const files = {
    "crates/s/src/lib.rs": [
      "//! Docs may say claude.",
      "pub mod spawn;",
      "#[cfg(test)]",
      "mod samples;",
      'pub const HELP: &str = "the provider, e.g. claude";',
    ].join("\n"),
    "crates/s/src/spawn.rs": [
      "/// Strips what codex sets.",
      'const STRIPPED: [&str; 1] = ["CLAUDE_CODE_SSE_PORT"]; // not pi',
      "fn branch(provider: &str) -> bool {",
      '    provider == "codex" || matches!(kind, Kind::OpenCodeV2 | Kind::CursorAgent)',
      "}",
      "/* a block comment about opencode */",
      'const URL: &str = "https://example.com/api"; // the // in a string is not a comment',
      "let pixels = capital * typing + spin; // pi inside a word is not the harness",
      "#[cfg(test)]",
      "mod tests {",
      "    fn fixture() -> &'static str { \"claude\" }",
      "}",
      '#[cfg(any(test, feature = "testing"))]',
      "pub fn sample() -> &'static str { \"codex\" }",
    ].join("\n"),
    "crates/s/src/samples.rs": "pub fn agent() -> &'static str { \"claude\" }",
    "crates/s/src/samples/more.rs": "pub fn agent() -> &'static str { \"codex\" }",
  };
  const found = failures(files, names, {});
  expect(found.map((failure) => failure.split(". ")[0])).toEqual([
    "crates/s/src/lib.rs:5: names the harness `claude`",
    "crates/s/src/spawn.rs:2: names the harness `claude`",
    "crates/s/src/spawn.rs:4: names the harness `codex`",
    "crates/s/src/spawn.rs:4: names the harness `cursor-agent`",
    "crates/s/src/spawn.rs:4: names the harness `opencode`",
  ]);
  expect(found[0]).toContain("pass the substrate a provider string");
  expect(found[0]).toContain("ALLOWED");
});

test("an allowance covers its file and name only, and a stale one is refused", () => {
  const files = {
    "crates/s/src/lib.rs": 'const HELP: &str = "e.g. claude, or codex";',
    "crates/s/src/other.rs": 'const HELP: &str = "e.g. claude";',
  };
  const allowed = {
    "crates/s/src/lib.rs": { names: ["claude"], why: "an example in help text" },
    "crates/s/src/gone.rs": { names: ["codex"], why: "an example that was removed" },
  };
  expect(failures(files, ["claude", "codex"], allowed).map((f) => f.split(". ")[0])).toEqual([
    "crates/s/src/lib.rs:1: names the harness `codex`",
    "crates/s/src/other.rs:1: names the harness `claude`",
    "crates/s/src/gone.rs: ALLOWED lists `codex`, which it no longer names; remove it",
  ]);
});
