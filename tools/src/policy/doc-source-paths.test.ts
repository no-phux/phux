// Backticked source-file paths cited in prose under docs/ and clients/rune/
// must name files that actually exist in the tree. Catches stale architecture
// and developer docs whose cited modules or scripts were moved or deleted.
import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";

const SOURCE_PATH =
  /`((?:crates\/phux-[a-z0-9-]+\/(?:src|tests)|tools\/src|scripts|packaging|clients\/rune\/(?:src|tests|xtask\/src|ios\/Sources)|xtask\/src|ios\/Sources)\/[A-Za-z0-9_./-]+\.(?:rs|ts|swift|sh|py))`/g;

function missingPathsInMarkdown(
  rel: string,
  text: string,
  exists: (repoRel: string) => boolean,
): string[] {
  const missing: string[] = [];
  let fence = false;
  for (const [index, line] of text.split("\n").entries()) {
    if (/^\s*```/.test(line)) {
      fence = !fence;
      continue;
    }
    if (fence) continue;
    for (const match of line.matchAll(SOURCE_PATH)) {
      const cited = match[1];
      if (cited === undefined) continue;
      const target =
        cited.startsWith("xtask/") || cited.startsWith("ios/") ? `clients/rune/${cited}` : cited;
      if (!exists(target)) missing.push(`${rel}:${index + 1}: missing ${cited}`);
    }
  }
  return missing;
}

test("backticked source paths in docs/ and clients/rune/ markdown exist", () => {
  const files = [
    ...new Glob("docs/**/*.md").scanSync(ROOT),
    ...new Glob("clients/rune/**/*.md").scanSync(ROOT),
  ]
    .filter((rel) => !rel.startsWith("docs/reference/"))
    .toSorted();
  const missing = files.flatMap((rel) =>
    missingPathsInMarkdown(rel, readFileSync(repoPath(rel), "utf8"), (target) =>
      existsSync(repoPath(target)),
    ),
  );
  expect(missing).toEqual([]);
});

test("scanner flags missing source paths outside code fences and resolves Rune-relative prefixes", () => {
  const sample = [
    "See `xtask/src/ios/build/app.rs` and `xtask/src/ios/build/gone.rs`.",
    "Also `scripts/missing.sh`.",
    "```sh",
    "echo `scripts/ignored-in-fence.sh`",
    "```",
  ].join("\n");
  const known = new Set(["clients/rune/xtask/src/ios/build/app.rs"]);
  expect(missingPathsInMarkdown("clients/rune/DOC.md", sample, (p) => known.has(p))).toEqual([
    "clients/rune/DOC.md:1: missing xtask/src/ios/build/gone.rs",
    "clients/rune/DOC.md:2: missing scripts/missing.sh",
  ]);
});
