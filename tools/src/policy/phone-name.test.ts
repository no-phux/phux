import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";

test("the phone's 2.0 view keeps the name that its store check looks for", () => {
  // phux-mobile's scripts/ios-build.sh refuses an app of BLOOD without this name.
  // Whoever renames it changes it there too.
  const view = readFileSync(repoPath("clients/rune/src/ui/phone/navigation/two.rs"), "utf8");
  expect(view).toContain('"phone-two-session-head-');
});
