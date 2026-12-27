/** The catalog themes of the desktop app that is written in Blood. */
import { FINISH_SIZES, type CatalogTheme, type Finishes } from "../sources.ts";
import { HEADER, float } from "./model.ts";

const str = (s: string) => JSON.stringify(s);
const hex = (c: string) => c.slice(1, 7);

/** A line a theme: its colours are background, foreground, cursor, accent and the sixteen of a terminal. */
export function emitBloodThemes(
  themes: CatalogTheme[],
  aliases: Record<string, string>,
  finishes: Finishes,
): string {
  const maybe = (c?: string | null) => (c ? `.Some(0x${hex(c)})` : ".None");
  const colors = (t: CatalogTheme) =>
    [t.bg, t.fg, t.cursor, t.accent ?? t.cursor, ...t.ansi].map(hex).join(" ");
  const line = (t: CatalogTheme) =>
    `    (${str(t.id)}, ${str(t.name)}, ${t.dark}, ${str(colors(t))}),`;
  const old = Object.entries(aliases).sort(([a], [b]) => (a < b ? -1 : 1));
  return [
    `// ${HEADER}`,
    "/// The themes that the app has, from crates/phux-design/tokens/src/themes.json.",
    "namespace desk.settings",
    "",
    "/// The name in a file, the title, whether it is dark, and its colours: the ground, the text, the cursor,",
    "/// the accent, and the sixteen of a terminal.",
    `priv const CATALOG: [(str, str, bool, str); ${themes.length}] = [`,
    ...themes.map(line),
    "]",
    "",
    "/// Names that a theme had before.",
    `priv const FORMER: [(str, str); ${old.length}] = [${old.map(([a, b]) => `(${str(a)}, ${str(b)})`).join(", ")}]`,
    "",
    "/// Explicit chrome colours (accent, good, quiet) for palettes that override the default inks.",
    "priv fn palette_overrides(id: str) -> (Option<u32>, Option<u32>, Option<u32>) {",
    "    match id {",
    ...themes
      .filter((t) => t.good || t.quiet)
      .map(
        (t) => `        ${str(t.id)} => (${maybe(t.accent)}, ${maybe(t.good)}, ${maybe(t.quiet)}),`,
      ),
    "        _ => (.None, .None, .None),",
    "    }",
    "}",
    "",
    "priv fn finish_of(id: str) -> desk.base.Finish {",
    "    match id {",
    ...Object.entries(finishes).flatMap(([id, finish]) => [
      `        ${str(id)} => desk.base.Finish {`,
      ...FINISH_SIZES.map((k) => `            ${k}: ${float(finish[k])},`),
      "        },",
    ]),
    "        _ => desk.base.Finish {},",
    "    }",
    "}",
    "",
  ].join("\n");
}
