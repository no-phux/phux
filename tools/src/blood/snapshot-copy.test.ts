import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dir, "../../..");

/** What the client does otherwise on purpose: its bytes are in memory, and it has no `Term`. */
const OWN = new Set([
  "enum SnapError",
  "struct SnapSource",
  "fn pull",
  "struct Restored",
  "struct Declared",
  "fn read_dynamic",
  "fn read_terminal",
  "fn read_rgb",
  "fn read_screen",
  "fn set_mode",
  "fn settle_cursor",
  "fn pen_link",
]);

/** Each top-level definition of the Blood files in `folder`, without what may differ. */
function definitions(folder: string): Map<string, string> {
  const dir = join(root, folder);
  const found = new Map<string, string>();
  for (const name of readdirSync(dir)) {
    // The compiler keeps a folder called `.blood`.
    if (!name.endsWith(".blood") || name === ".blood" || name.endsWith("_tests.blood")) continue;
    const text = readFileSync(join(dir, name), "utf8").replaceAll(/ needs \{[^}]*\}/g, "");
    for (const m of text.matchAll(/^(?:pub |priv )?((?:fn|struct|enum|const) [\w.]+)/gm)) {
      const rest = text.slice(m.index);
      const line = rest.slice(0, rest.indexOf("\n"));
      const whole = /[{([]$/.test(line) ? rest.slice(0, rest.search(/\n[)}\]]/) + 2) : line;
      found.set(m[1] ?? "", whole.replace(/^(?:pub|priv) /, ""));
    }
  }
  return found;
}

test("the Blood client reads snapshots with the engine's own code", () => {
  const theirs = definitions("blood/ghostty");
  const shared = [...definitions("blood/client/snap")].filter(
    ([name]) => theirs.has(name) && !OWN.has(name),
  );
  expect(shared.length).toBeGreaterThan(40);
  for (const [name, ours] of shared) expect(ours).toBe(theirs.get(name) ?? "");
});
