import { describe, expect, test } from "bun:test";
import { ROOT } from "../lib/repo.ts";
import { icuForms } from "./emit/plurals.ts";
import { tokenExports } from "./exports.ts";
import { loadSources } from "./sources.ts";
import { resolveTokens } from "./tokens.ts";

const S = await loadSources(ROOT);
const R = resolveTokens(S);

describe("plurals", () => {
  test("an exact case stays out of the platform plurals", () => {
    expect(icuForms("{count, plural, =0 {none} one {# x} other {# xs}}", "%d")).toEqual([
      ["one", "%d x"],
      ["other", "%d xs"],
    ]);
    const ex = Object.fromEntries(tokenExports(R, S).map((e) => [e.path, e.bytes]));
    expect(ex["android/values/phux_plurals.xml"]).not.toMatch(/quantity="[^a-z"]/);
    const xc = JSON.parse(ex["swift/Localizable.xcstrings"]!);
    expect(Object.keys(xc.strings["count.panes"].localizations.en.variations.plural)).toEqual([
      "one",
      "other",
    ]);
  });
});
