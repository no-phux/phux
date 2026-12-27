import { describe, expect, test } from "bun:test";
import { ROOT } from "../lib/repo.ts";
import { tokenExports } from "./exports.ts";
import { loadSources, validateCatalog, validateDensity, validateFinishes } from "./sources.ts";
import { resolveTokens } from "./tokens.ts";

const S = await loadSources(ROOT);
const R = resolveTokens(S);
const doc = JSON.parse(JSON.stringify(R.doc));

describe("catalog", () => {
  test("Cyber Terminal colours and Angular geometry ship independently", () => {
    const cyber = R.catalog.themes.find((t) => t.id === "cyber-terminal")!;
    expect(cyber.ships).toContain("rune");
    expect(cyber.ships).toContain("mobile");
    expect(cyber).toMatchObject({ accent: cyber.cursor, good: "#78FFAB", quiet: "#83BCAB" });
    expect(R.finishes.angular).toEqual({
      control: 0,
      panel: 0,
      pill: 0,
      icon: 0,
      depth: 0,
    });
    const ex = Object.fromEntries(tokenExports(R, S).map((e) => [e.path, e.bytes]));
    expect(ex["blood/catalog.blood"]).toContain('"angular" => desk.base.Finish {');
    expect(ex["blood/catalog.blood"]).toContain(
      '"cyber-terminal" => (.Some(0x26FF82), .Some(0x78FFAB), .Some(0x83BCAB))',
    );
    expect(ex["swift/PhuxThemes.swift"]).toContain('case "angular": return Finish(');
    expect(ex["swift/PhuxThemes.swift"]).toContain("good: 0x78FFAB, quiet: 0x83BCAB");
    expect(ex["kotlin/PhuxThemes.kt"]).toContain('"angular" -> Finish(');
    expect(ex["kotlin/PhuxThemes.kt"]).toContain("good = 0x78FFAB, quiet = 0x83BCAB");
  });
  test("finishes accept only geometry and reserve classic for platform defaults", () => {
    const finish = { control: 1, panel: 2, pill: 3, icon: 4, depth: 0.5 };
    const check = (override: object) => validateFinishes({ test: { ...finish, ...override } });
    expect(check({}).test).toEqual(finish);
    expect(() => validateFinishes({ classic: finish })).toThrow("reserved");
    for (const invalid of [
      { depth: 1.1 },
      { depth: -1 },
      { panel: -1 },
      { icon: undefined },
      { quiet: "#123456" },
      { good: "#123456" },
      { accent: "#123456" },
      { typo: 0 },
    ])
      expect(() => check(invalid)).toThrow("finishes.json");
  });
  test("palettes reject finishes and translucent chrome overrides", () => {
    for (const extra of [{ finish: R.finishes.angular }, { quiet: "#123456FF" }, { good: null }])
      expect(() =>
        validateCatalog({ schema: 1, themes: [{ ...S.catalog.themes[0], ...extra }] }),
      ).toThrow("themes.json");
  });
  test("one id namespace with the collision fixes and icon flags", () => {
    const ids = R.catalog.themes.map((t) => t.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const id of [
      "rose-pine",
      "rose-pine-dawn",
      "gruvbox-material",
      "gruvbox-dark",
      "catppuccin-mocha",
      "windows-98",
      "phux",
      "phux-light",
    ])
      expect(ids).toContain(id);
    expect(R.catalog.themes.find((t) => t.id === "rose-pine")!.dark).toBe(true);
    expect(R.catalog.themes.find((t) => t.id === "rose-pine-dawn")!.dark).toBe(false);
    expect(
      R.catalog.themes
        .filter((t) => t.icon)
        .map((t) => t.id)
        .sort(),
    ).toEqual([
      "catppuccin-latte",
      "catppuccin-mocha",
      "everforest-dark",
      "flexoki-light",
      "gruvbox-material",
      "kanagawa",
      "nord",
      "rose-pine-dawn",
      "tokyo-night",
      "windows-98",
    ]);
    for (const [from, to] of Object.entries({ ...R.catalog.aliases, ...R.catalog.legacy.mobile }))
      expect({ from, found: ids.includes(to as string) }).toEqual({ from, found: true });
  });
  test("every theme mobile bundled before still ships on mobile", () => {
    const mobile = new Set(
      R.catalog.themes.filter((t) => t.ships.includes("mobile")).map((t) => t.id),
    );
    for (const id of [
      "catppuccin",
      "catppuccin-latte",
      "everforest",
      "flexoki-light",
      "gruvbox",
      "kanagawa",
      "nord",
      "rose-pine",
      "tokyo-night",
      "windows-98",
    ])
      expect(mobile.has(R.catalog.legacy.mobile[id] ?? R.catalog.aliases[id] ?? id)).toBe(true);
  });
});

describe("density", () => {
  test("compact is never roomier than comfortable", () => {
    const { comfortable, compact } = doc.variants.density;
    for (const k of ["row_h", "row_py", "gap"])
      expect(compact.list[k]).toBeLessThanOrEqual(comfortable.list[k]);
    expect(compact.pane_header_h).toBeLessThanOrEqual(comfortable.pane_header_h);
  });
  test("a density off the grid or missing a key is refused", () => {
    const at = (row_h: number) => ({ list: { row_h, row_py: 0, gap: 0 }, pane_header_h: 24 });
    expect(() => validateDensity({ comfortable: at(31), compact: at(28) })).toThrow("even");
    expect(() => validateDensity({ comfortable: at(32) })).toThrow("exactly");
    expect(
      validateDensity({ source: "x", comfortable: at(32), compact: at(28) }),
    ).not.toHaveProperty("source");
  });
});
