/** tokens/kotlin/PhuxTokens.kt and tokens/kotlin/PhuxThemes.kt for phux-mobile Android. */
import { FINISH_SIZES, type CatalogTheme, type Finishes } from "../sources.ts";
import type { Resolved, Sources } from "../tokens.ts";
import { HEADER, argbHex, float, lowerCamel, modelFor } from "./model.ts";
import { literalPrinter, scalarLiterals, typePrinter } from "./render.ts";

const KEYWORDS = new Set([
  "as",
  "break",
  "class",
  "continue",
  "do",
  "else",
  "false",
  "for",
  "fun",
  "if",
  "in",
  "interface",
  "is",
  "null",
  "object",
  "package",
  "return",
  "super",
  "this",
  "throw",
  "true",
  "try",
  "typealias",
  "typeof",
  "val",
  "var",
  "when",
  "while",
]);
const field = (k: string) => {
  const c = lowerCamel(k);
  return KEYWORDS.has(c) ? `\`${c}\`` : c;
};
const str = (s: string) => JSON.stringify(s).replaceAll("$", "\\$");

const ty = typePrinter(
  {
    color: "PhuxArgb",
    string: "String",
    bool: "Boolean",
    int: "Int",
    float: "Float",
    double: "Double",
    u64: "Long",
  },
  (element) => `List<${element}>`,
);

const SUPPRESS =
  '@file:Suppress("ktlint", "MagicNumber", "LargeClass", "LongMethod", "MaxLineLength", "TooManyFunctions")';

export function emitKotlin({ R, S, sha }: { R: Resolved; S: Sources; sha: string }): string {
  const model = modelFor(R, S, sha, "android");
  const value = literalPrinter(model, {
    scalar: {
      ...scalarLiterals,
      color: (v) => `PhuxArgb(${argbHex(v)}L)`,
      string: str,
      float: (v) => `${float(v)}f`,
      u64: (v) => `0x${v}L`,
    },
    array: { open: "listOf(", close: ")", empty: "emptyList()" },
    struct: { open: "(", close: ")", field: (key) => `${field(key)} = ` },
    trailingComma: true,
  });
  const out = [
    `// ${HEADER}`,
    `// phux design tokens ${S.version} (house look: ${R.doc.house}).`,
    SUPPRESS,
    "",
    "package dev.phux.mobile.ui.generated",
    "",
    "/** An sRGB colour with straight alpha as `0xAARRGGBB`, the shape Compose's `Color(Long)` takes. */",
    "@JvmInline",
    "value class PhuxArgb(val argb: Long) {",
    "    val alpha: Int get() = ((argb ushr 24) and 0xFF).toInt()",
    "    val red: Int get() = ((argb ushr 16) and 0xFF).toInt()",
    "    val green: Int get() = ((argb ushr 8) and 0xFF).toInt()",
    "    val blue: Int get() = (argb and 0xFF).toInt()",
    "}",
    "",
    "object PhuxTokens {",
  ];
  for (const s of model.structs) {
    out.push(`    data class ${s.name}(`);
    for (const f of s.fields) out.push(`        val ${field(f.key)}: ${ty(f.ty)},`);
    out.push("    )", "");
  }
  // One builder function per root keeps every JVM method far below the 64 KB limit.
  for (const r of model.roots)
    out.push(
      `    /** ${r.doc} */`,
      `    val ${field(r.key)}: ${ty(r.ty)} = ${lowerCamel(`build_${r.key}`)}()`,
      "",
    );
  for (const r of model.roots)
    out.push(
      `    private fun ${lowerCamel(`build_${r.key}`)}(): ${ty(r.ty)} = ${value(r.ty, r.value, 1)}`,
      "",
    );
  out.push(...springConversion(), "}");
  return out.join("\n") + "\n";
}

/** Compose takes (dampingRatio, stiffness); spec §1.8 fixes the conversion from (duration, bounce). */
function springConversion(): string[] {
  return [
    "    /** Compose `spring(dampingRatio, stiffness)` for a SwiftUI-style (duration, bounce) spring, mass 1. */",
    "    fun dampingRatio(spring: Spring): Float = if (spring.bounce >= 0f) 1f - spring.bounce else 1f / (1f + spring.bounce)",
    "",
    "    fun stiffness(spring: Spring): Float {",
    "        val omega = 2.0 * Math.PI / spring.duration",
    "        return (omega * omega).toFloat()",
    "    }",
  ];
}

const rgb = (c: string) => `0x${c.slice(1)}`;

export function emitKotlinThemes(
  themes: CatalogTheme[],
  catalog: { aliases: Record<string, string>; legacy: any },
  finishes: Finishes,
): string {
  const entry = (t: CatalogTheme) =>
    [
      "        Entry(",
      `            id = ${str(t.id)}, name = ${str(t.name)}, dark = ${t.dark},`,
      "            ansi16 = intArrayOf(",
      ...[0, 4, 8, 12].map(
        (i) =>
          `                ${t.ansi
            .slice(i, i + 4)
            .map(rgb)
            .join(", ")},`,
      ),
      "            ),",
      `            foreground = ${rgb(t.fg)}, background = ${rgb(t.bg)}, cursor = ${rgb(t.cursor)},`,
      `            accent = ${t.accent ? rgb(t.accent) : "null"}, selectionBackground = ${t.selection_bg ? rgb(t.selection_bg) : "null"},`,
      `            icon = ${t.icon},`,
      `            good = ${t.good ? rgb(t.good) : "null"}, quiet = ${t.quiet ? rgb(t.quiet) : "null"},`,
      "        ),",
    ].join("\n");
  const map = (m: Record<string, string>) =>
    `mapOf(\n${Object.entries(m)
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([k, v]) => `        ${str(k)} to ${str(v)},`)
      .join("\n")}\n    )`;
  return [
    `// ${HEADER}`,
    "// The unified theme catalog (crates/phux-design/tokens/src/themes.json), entries that ship on mobile.",
    SUPPRESS,
    "",
    "package dev.phux.mobile.terminal.rendering.generated",
    "",
    "object PhuxThemes {",
    "    /** Corner radii in dp and depth from 0 to 1. */",
    "    data class Finish(",
    ...FINISH_SIZES.map((k) => `        val ${k}: Float,`),
    "    )",
    "",
    "    fun finish(id: String): Finish? = when (id) {",
    ...Object.entries(finishes).map(
      ([id, f]) =>
        `        ${str(id)} -> Finish(${FINISH_SIZES.map((k) => `${k} = ${float(f[k])}f`).join(", ")})`,
    ),
    "        else -> null",
    "    }",
    "",
    "    /** One catalog theme: palette entries 0..15 and the defaults, each 0xRRGGBB. */",
    "    class Entry(",
    "        val id: String,",
    "        val name: String,",
    "        val dark: Boolean,",
    "        val ansi16: IntArray,",
    "        val foreground: Int,",
    "        val background: Int,",
    "        val cursor: Int,",
    "        val accent: Int?,",
    "        val selectionBackground: Int?,",
    "        /** Whether an alternate app icon exists for it. */",
    "        val icon: Boolean,",
    "        val good: Int? = null,",
    "        val quiet: Int? = null,",
    "    )",
    "",
    "    val bundled: List<Entry> = listOf(",
    themes.map(entry).join("\n"),
    "    )",
    "",
    "    /** Old ids kept for stored preferences, on every client. */",
    `    val aliases: Map<String, String> = ${map(catalog.aliases)}`,
    "",
    "    /** Ids this app stored before the catalog was unified. */",
    `    val legacy: Map<String, String> = ${map(catalog.legacy?.mobile ?? {})}`,
    "",
    "    /** The bundled theme for an id, following aliases. */",
    "    fun entry(id: String?): Entry? {",
    "        if (id == null) return null",
    "        val canonical = legacy[id] ?: aliases[id] ?: id",
    "        return bundled.firstOrNull { it.id == canonical }",
    "    }",
    "}",
    "",
  ].join("\n");
}
