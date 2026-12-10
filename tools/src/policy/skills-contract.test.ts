// Mechanical contracts for shipped skills, helper libraries, and asset digests
// that previously lived only as prose or went unchecked for drift.
import { expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";

function allowlistedSkills(): string[] {
  return readFileSync(repoPath("packaging/skills/allowlist"), "utf8")
    .split("\n")
    .map((line) => line.replace(/#.*$/, "").trim())
    .filter(Boolean);
}

function backtickedTools(markdown: string): string[] {
  const names = new Set<string>();
  for (const match of markdown.matchAll(/`(phux_[a-z0-9_]+)(?:\([^`]*\))?`/g)) {
    const name = match[1];
    if (name !== undefined && !name.endsWith("_")) names.add(name);
  }
  return [...names].toSorted();
}

test("every allowlisted product skill is listed in packaging/skills/package/README.md", () => {
  const readme = readFileSync(repoPath("packaging/skills/package/README.md"), "utf8");
  const missing = allowlistedSkills().filter((name) => !readme.includes(`**${name}.**`));
  expect(missing).toEqual([]);
});

function mcpCatalogTools(): Set<string> {
  const lines = readFileSync(repoPath("crates/phux-mcp/tests/golden/catalog.json"), "utf8")
    .split("\n")
    .filter(Boolean);
  return new Set(lines.map((line) => (JSON.parse(line) as { readonly name: string }).name));
}

test("every MCP tool cited in using-phux-mcp/SKILL.md exists in the catalog golden", () => {
  const skill = readFileSync(repoPath(".agents/skills/using-phux-mcp/SKILL.md"), "utf8");
  const known = mcpCatalogTools();
  // Explicit contrast warning against native integration's `phux_list`.
  const contrastOnly = new Set(["phux_list"]);
  const unknown = backtickedTools(skill).filter(
    (name) => !known.has(name) && !contrastOnly.has(name),
  );
  expect(unknown).toEqual([]);
});

test("every native tool cited in using-phux-tools/SKILL.md exists in integrations or MCP", () => {
  const skill = readFileSync(repoPath(".agents/skills/using-phux-tools/SKILL.md"), "utf8");
  const sources = [
    ...new Glob("integrations/runtime/src/**/*.ts").scanSync(ROOT),
    ...new Glob("integrations/pi/src/**/*.ts").scanSync(ROOT),
    ...new Glob("integrations/omp/src/**/*.ts").scanSync(ROOT),
    ...new Glob("integrations/opencode-v2/src/**/*.ts").scanSync(ROOT),
  ];
  const defined = new Set<string>(mcpCatalogTools());
  for (const rel of sources) {
    const text = readFileSync(repoPath(rel), "utf8");
    for (const match of text.matchAll(/["'](phux_[a-z0-9_]+)["']/g)) {
      if (match[1] !== undefined) defined.add(match[1]);
    }
  }
  const unknown = backtickedTools(skill).filter((name) => !defined.has(name));
  expect(unknown).toEqual([]);
});

test("every shell helper documented in integrations/muse/SKILL.md is defined in .agents/lib/phux-agent.sh", () => {
  const skill = readFileSync(repoPath("integrations/muse/SKILL.md"), "utf8");
  const lib = readFileSync(repoPath(".agents/lib/phux-agent.sh"), "utf8");
  const defined = new Set<string>();
  for (const match of lib.matchAll(/^(phux_[a-z0-9_]+)\s*\(\)/gm)) {
    if (match[1] !== undefined) defined.add(match[1]);
  }
  expect(defined.size).toBeGreaterThan(0);
  const cited = [...new Set([...skill.matchAll(/\b(phux_[a-z0-9_]+)\b/g)].map((m) => m[1] ?? ""))];
  const unknown = cited.filter((name) => !defined.has(name)).toSorted();
  expect(unknown).toEqual([]);
});

test("integrations/grok/skills/using-phux/SKILL.md states the --yes rule accurately", () => {
  const skill = readFileSync(repoPath("integrations/grok/skills/using-phux/SKILL.md"), "utf8");
  expect(skill).not.toMatch(/refuses\s+`--yes`/i);
  expect(skill).toContain("without `--yes`");
});

test("clients/rune/assets/fonts/README.md SHA-256 digests match the committed font binaries", () => {
  const readme = readFileSync(repoPath("clients/rune/assets/fonts/README.md"), "utf8");
  const expected: Record<string, string> = {
    "Inter.ttf": /`Inter\.ttf`[\s\S]*?SHA-256:\s*`([0-9a-f]{64})`/i.exec(readme)?.[1] ?? "",
    "PaperMono-Regular.ttf": /`([0-9a-f]{64})`\s*\(Regular\)/i.exec(readme)?.[1] ?? "",
    "PaperMono-Medium.ttf": /`([0-9a-f]{64})`\s*\(Medium\)/i.exec(readme)?.[1] ?? "",
    "PaperMono-SemiBold.ttf": /`([0-9a-f]{64})`\s*\(SemiBold\)/i.exec(readme)?.[1] ?? "",
  };
  for (const [file, digest] of Object.entries(expected)) {
    expect(digest).toMatch(/^[0-9a-f]{64}$/);
    const actual = createHash("sha256")
      .update(readFileSync(repoPath(`clients/rune/assets/fonts/${file}`)))
      .digest("hex");
    expect(actual).toBe(digest);
  }
});
