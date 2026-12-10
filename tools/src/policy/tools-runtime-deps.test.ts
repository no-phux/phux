// tools/ runtime code stays dependency-free: nothing needs `bun install` to
// run `bun tools/main.ts`. Enforces the rule tools/README.md used to state in
// prose.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";

const IMPORT_FROM = /\b(?:import|export)\s+(?:type\s+)?[\s\S]*?\bfrom\s+["']([^"']+)["']/g;
const SIDE_EFFECT_IMPORT = /^\s*import\s+["']([^"']+)["']/gm;

function isAllowedRuntimeSpecifier(spec: string): boolean {
  return (
    spec.startsWith("./") ||
    spec.startsWith("../") ||
    spec === "bun" ||
    spec.startsWith("bun:") ||
    spec.startsWith("node:")
  );
}

function externalImports(source: string): string[] {
  const specs = new Set<string>();
  for (const match of source.matchAll(IMPORT_FROM)) {
    const spec = match[1];
    if (spec !== undefined && !isAllowedRuntimeSpecifier(spec)) specs.add(spec);
  }
  for (const match of source.matchAll(SIDE_EFFECT_IMPORT)) {
    const spec = match[1];
    if (spec !== undefined && !isAllowedRuntimeSpecifier(spec)) specs.add(spec);
  }
  return [...specs].toSorted();
}

test("tools/package.json declares no runtime dependencies", () => {
  const pkg = JSON.parse(readFileSync(repoPath("tools/package.json"), "utf8")) as {
    readonly dependencies?: Record<string, string>;
    readonly optionalDependencies?: Record<string, string>;
  };
  expect(pkg.dependencies ?? {}).toEqual({});
  expect(pkg.optionalDependencies ?? {}).toEqual({});
});

test("tools runtime TypeScript imports only relative modules, Bun, and node: built-ins", () => {
  const paths = ["tools/main.ts", ...new Glob("tools/src/**/*.ts").scanSync(ROOT)]
    .filter((path) => !path.endsWith(".test.ts") && !path.endsWith(".fixture.ts"))
    .toSorted();
  expect(paths.length).toBeGreaterThan(10);
  const violations: string[] = [];
  for (const path of paths) {
    const bad = externalImports(readFileSync(repoPath(path), "utf8"));
    for (const spec of bad) violations.push(`${path}: imports ${spec}`);
  }
  expect(violations).toEqual([]);
});

test("external runtime specifier scanner catches bare package imports and allows built-ins", () => {
  const sample = [
    'import { readFileSync } from "node:fs";',
    'import { Glob } from "bun";',
    'import { expect } from "bun:test";',
    'import { ROOT } from "../lib/repo.ts";',
    'import chalk from "chalk";',
    'export { foo } from "lodash-es";',
    'import "reflect-metadata";',
  ].join("\n");
  expect(externalImports(sample)).toEqual(["chalk", "lodash-es", "reflect-metadata"]);
});
