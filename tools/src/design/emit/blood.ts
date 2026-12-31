/** The catalog themes of the terminal client and the desktop app, which are written in Blood. */
import { FINISH_SIZES, type CatalogTheme, type Finishes } from "../sources.ts";
import { HEADER, float } from "./model.ts";

const str = (s: string) => JSON.stringify(s);
const hex = (c: string) => c.slice(1, 7);

/**
 * A line a theme: its colours are background, foreground, cursor, accent, the sixteen of a terminal,
 * and the selection where it has one.
 */
export function emitBloodThemes(themes: CatalogTheme[]): string {
  const colors = (t: CatalogTheme) =>
    [
      t.bg,
      t.fg,
      t.cursor,
      t.accent ?? t.cursor,
      ...t.ansi,
      ...(t.selection_bg ? [t.selection_bg] : []),
    ]
      .map(hex)
      .join(" ");
  const line = (t: CatalogTheme) =>
    `    (${str(t.id)}, ${str(t.name)}, ${t.dark}, ${str(colors(t))}),`;
  return [
    `// ${HEADER}`,
    "/// The themes that phux has itself, from crates/phux-design/tokens/src/themes.json.",
    "namespace bphux.screen",
    "",
    "/// The name in a file, the title, whether it is dark, and its colours: the ground, the text, the cursor,",
    "/// the accent, the sixteen of a terminal, and what is selected if it says so.",
    `pub const CATALOG: [(str, str, bool, str); ${themes.length}] = [`,
    ...themes.map(line),
    "]",
    "",
  ].join("\n");
}

/** What only the desktop app has of them: older names, inks for its chrome, and finishes. */
export function emitBloodChrome(
  themes: CatalogTheme[],
  aliases: Record<string, string>,
  finishes: Finishes,
): string {
  const maybe = (c?: string | null) => (c ? `.Some(0x${hex(c)})` : ".None");
  const old = Object.entries(aliases).sort(([a], [b]) => (a < b ? -1 : 1));
  return [
    `// ${HEADER}`,
    "/// What the app has for the themes of `bphux.screen.CATALOG`, from crates/phux-design/tokens/src.",
    "namespace desk.settings",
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
