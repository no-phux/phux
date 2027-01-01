import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { git } from "../lib/git.ts";
import { repoPath } from "../lib/repo.ts";
import { needsBuild, reason } from "./next-plan.ts";

test.each<[string[], boolean]>([
  [["packaging/pack-release.sh"], true],
  [["packaging/make-server-app.sh"], true],
  [["blood/server/main.blood"], true],
  [["packaging/linux-sysroot.sh"], true],
  [["blood/client/main.blood"], true],
  [["crates/phux-pairing/src/main.rs"], true],
  [[".github/workflows/build-edge.yml"], true],
  [["tools/src/blood/edge-build.ts"], true],
  [["tools/src/dev/blood.ts"], true],
  [["tools/src/release/build-name.ts"], true],
  [["THIRD-PARTY-NOTICES.md"], true],
  [["blood/engine/grid/grid.blood"], true],
  // The page for a browser is in it.
  [["blood/web/page/draw.ts"], true],
  [["clients/rune/assets/fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf"], true],
  [["blood/README.md"], false],
  [["crates/phux/tests/server/devices.rs"], false],
  [["blood/client/app/app_tests.blood", "blood/web/page/page.test.ts"], false],
  [["crates/phux/tests/server/devices.rs", "crates/phux/src/main.rs"], true],
  [[".config/blood-toolchain.json"], true],
  // The desktop app has builds of its own.
  [["blood/desktop/main.blood", "packaging/blood-desktop/Info.plist"], false],
  [["clients/rune/src/main.rs"], false],
])("phux for %p rebuilds: %p", (paths, rebuild) => {
  expect(reason(paths) !== undefined).toBe(rebuild);
});

test("each of our packages in phux makes a new phux", () => {
  const files = git(["ls-files", "blood/**/package.blood", "blood/*/package.blood"]).split("\n");
  const folders = new Map(
    files.filter(Boolean).map((file) => {
      const [, name = ""] = /^\s*name: "([^"]+)"/m.exec(readFileSync(repoPath(file), "utf8")) ?? [];
      return [name, dirname(file)];
    }),
  );
  const seen = new Set<string>();
  const add = (name: string): void => {
    const folder = folders.get(name);
    // The others are Blood's own, which the pin names.
    if (folder === undefined || seen.has(folder)) return;
    seen.add(folder);
    const text = readFileSync(repoPath(join(folder, "package.blood")), "utf8");
    for (const [, dep = ""] of text.matchAll(/Dep \{\s*name: "([^"]+)"/g)) add(dep);
  };
  add("phux");
  expect(seen.size).toBeGreaterThan(10);
  expect([...seen].filter((folder) => reason([`${folder}/a.blood`]) === undefined)).toEqual([]);
});

test("out-of-order main CI cannot move next backwards or onto divergent history", () => {
  const root = mkdtempSync(join(tmpdir(), "phux-next-history-"));
  try {
    git(["init", "--quiet", "--initial-branch=main"], root);
    git(["config", "user.name", "Next Test"], root);
    git(["config", "user.email", "next@example.invalid"], root);
    git(["config", "core.hooksPath", "/dev/null"], root);
    git(["config", "commit.gpgsign", "false"], root);
    git(["commit", "--quiet", "--allow-empty", "-m", "chore: base"], root);
    const base = git(["rev-parse", "HEAD"], root).trim();
    mkdirSync(join(root, "crates/phux/src"), { recursive: true });
    writeFileSync(join(root, "crates/phux/src/main.rs"), "changed product\n");
    git(["add", "."], root);
    git(["commit", "--quiet", "-m", "fix: product"], root);
    const newer = git(["rev-parse", "HEAD"], root).trim();
    expect(needsBuild(base, newer, root)).toBe(true);
    expect(needsBuild(newer, base, root)).toBe(false);
    expect(needsBuild(newer, newer, root)).toBe(false);
    git(["checkout", "--quiet", "-b", "other", base], root);
    git(["commit", "--quiet", "--allow-empty", "-m", "fix: other history"], root);
    const divergent = git(["rev-parse", "HEAD"], root).trim();
    expect(needsBuild(newer, divergent, root)).toBe(false);
    expect(needsBuild("f".repeat(40), newer, root)).toBe(true);
    // BLOOD's builds come before main's, though main has them in other commits.
    git(["update-ref", "refs/remotes/origin/BLOOD", divergent], root);
    expect(needsBuild(divergent, newer, root)).toBe(true);
    expect(needsBuild(newer, divergent, root)).toBe(false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
