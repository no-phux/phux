// What one person likes, or one tool needs, is a plugin and not a part of phux
// (docs/decisions.md, "Core or plugin"). A feature that belongs in a plugin
// shows itself in two places: a setting of its own, or a plugin's code
// compiled into `phux`. Both are listed here, so that a new one is a decision
// somebody reads in review and not a line in a large diff.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { Glob } from "bun";
import { repoPath, ROOT } from "../lib/repo.ts";

const REMEDY =
  "Does phux need this to hold, show or guard a tile of any kind? If not, it is a plugin " +
  "(docs/plugins.md), and a hook that plugins lack is the thing to add here. If so, add it to " +
  "this list and say why in the commit.";

/** Every row of the desktop's Settings. */
const SETTINGS = [
  "awake",
  "bell",
  "channels",
  "check-update",
  "copy",
  "cursor",
  "cursor-motion",
  "ended",
  "font",
  "icon",
  "interface-style",
  "keys",
  "laser",
  "laser-strength",
  "lightning",
  "login",
  "manage-plugins",
  "meta",
  "motion",
  "motion-style",
  "notes",
  "old",
  "padding",
  "pane-material",
  "plugin-agent-stats",
  "plugin-agent-tools",
  "plugin-browser",
  "plugin-continuum",
  "plugin-host-stats",
  "plugin-mission",
  "plugin-omarchy",
  "plugin-opencode-talk",
  "plugin-teleport",
  "plugin-usage",
  "quick",
  "repeat",
  "rounded",
  "scrollback",
  "size",
  "start",
  "theme",
  "updates",
];

/** Plugins whose code is built into `phux`. No more: these two are to move out. */
const BUILT_IN = ["plugins/agent-stats", "plugins/host-stats"];

test("a new desktop setting is a decision", () => {
  const sheet = readFileSync(repoPath("blood/desktop/settings/sheet.blood"), "utf8");
  const labels = sheet.match(/const LABELS[^=]*= \[\n([\s\S]*?)\n\]/)?.[1] ?? "";
  const names = [...labels.matchAll(/^ {4}\("([a-z-]+)",/gm)].map((row) => row[1] ?? "");
  expect(names.toSorted(), REMEDY).toEqual(SETTINGS);
});

test("no more plugins are compiled into phux", async () => {
  const found = new Set<string>();
  for await (const file of new Glob("crates/**/*.rs").scan({ cwd: ROOT })) {
    const source = readFileSync(repoPath(file), "utf8");
    for (const at of source.matchAll(/#\[path = "[^"]*(plugins\/[^/"]+)/g)) found.add(at[1] ?? "");
  }
  expect([...found].toSorted(), REMEDY).toEqual(BUILT_IN);
});
