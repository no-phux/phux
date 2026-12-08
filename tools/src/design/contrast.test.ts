import { describe, expect, test } from "bun:test";
import { ROOT } from "../lib/repo.ts";
import { derive } from "./derive.ts";
import { loadSources } from "./sources.ts";
import { resolveTokens } from "./tokens.ts";
import { solveContrastMore } from "./variants.ts";
import { verify } from "./verify.ts";

const S = await loadSources(ROOT);
const R = resolveTokens(S);

// Increase Contrast draws `contrast_more` of whatever theme the window shows, so
// it is held to its bars over the whole catalog (Nord, Dracula), not only phux's
// own look; crates/phux-design/tests/vectors.rs checks the Rust solver alike.
describe("contrast_more", () => {
  test("Increase Contrast holds its bars over every catalog theme, not only the house", () => {
    const bars = {
      ...R.params,
      bars: {
        ...R.params.bars,
        text_floor: 7,
        control: 4.5,
        border_strong: 3,
        base_floor: 4.5,
      },
    };
    expect(R.catalog.themes.length).toBeGreaterThanOrEqual(40);
    for (const t of R.catalog.themes) {
      const base = derive(t, R.params);
      const r = solveContrastMore(S, base.mode, base, R.params, t.ansi);
      const errors = verify(r, bars, { context: "derived", warn: ["V3"] }).filter(
        (v) => v.severity === "error",
      );
      expect({ id: t.id, errors }).toEqual({ id: t.id, errors: [] });
    }
  });
});
