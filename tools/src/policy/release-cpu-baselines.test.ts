// Every public native build surface selects its portable CPU floor. This is
// the static half; packaging/test-release-cpu-baselines.sh runs the real
// release builder against a fake cargo.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

const REQUIRED: Record<string, string[]> = {
  ".github/workflows/build-edge.yml": [
    'bash packaging/build-release-binaries.sh "$TARGET" phux-edge',
  ],
};

function baselineFailures(read: (path: string) => string): string[] {
  return Object.entries(REQUIRED).flatMap(([path, needles]) => {
    const text = read(path);
    return needles
      .filter((needle) => !text.includes(needle))
      .map((needle) => `release CPU baseline drift: ${path} is missing ${needle}`);
  });
}

test("the release build selects its portable CPU floor", () => {
  expect(baselineFailures((path) => readFileSync(repoPath(path), "utf8"))).toEqual([]);
});

test("a build surface that drops its floor is named", () => {
  const real = (path: string) => readFileSync(repoPath(path), "utf8");
  const build = ".github/workflows/build-edge.yml";
  const read = (path: string) => real(path).replaceAll("build-release-binaries.sh", "build.sh");
  expect(baselineFailures(read)).toEqual([
    `release CPU baseline drift: ${build} is missing bash packaging/build-release-binaries.sh "$TARGET" phux-edge`,
  ]);
});
