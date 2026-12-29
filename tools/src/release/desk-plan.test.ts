import { expect, test } from "bun:test";
import { appChange } from "./desk-plan.ts";

test.each<[string, boolean]>([
  ["blood/desktop/app/main.blood", true],
  ["blood/client/state/core.blood", true],
  [".config/blood-toolchain.json", true],
  ["packaging/blood-desktop/bundle.sh", true],
  ["packaging/blood-desktop/PhuxMarks.ttf", true],
  ["clients/rune/assets/identity/LICENSE", true],
  ["packaging/sign-macos-desktop.sh", true],
  ["clients/rune/assets/fonts/JetBrainsMonoNLNerdFontMono-Regular.ttf", true],
  ["clients/rune/assets/fonts/Inter.ttf", false],
  ["blood/client/state/far_tests.blood", false],
  ["tools/src/blood/desk.ts", true],
  [".github/workflows/desk-build.yml", true],
  ["blood/desktop/GAPS.md", false],
  ["blood/README.md", false],
  ["crates/phux/src/main.rs", false],
])("%s makes a new app: %p", (path, isNew) => {
  expect(appChange(["docs/install.md", path])).toBe(isNew ? path : undefined);
});

test.each([
  ".github/workflows/desk-proof.yml",
  "packaging/blood-desktop/install-proof.sh",
  "packaging/blood-desktop/proof-phux.sh",
  "packaging/blood-desktop/mac-probe.swift",
  "tools/src/blood/desk-run.ts",
  "tools/src/blood/desk.test.ts",
  "blood/desktop/scripts/tabs.desk",
])("%s only tries the app: BLOOD builds none for it, a branch does", (path) => {
  expect(appChange([path])).toBeUndefined();
  expect(appChange([path], true)).toBe(path);
});
