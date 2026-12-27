/** tokens/swift/PhuxTokens.swift (PhuxUI) and tokens/swift/PhuxThemes.swift (PhuxProtocol). */
import { FINISH_SIZES, type CatalogTheme, type Finishes } from "../sources.ts";
import type { Resolved, Sources } from "../tokens.ts";
import { HEADER, float, lowerCamel, modelFor, quote, rgbaHex } from "./model.ts";
import { literalPrinter, scalarLiterals, typePrinter } from "./render.ts";

const KEYWORDS = new Set([
  "associatedtype",
  "class",
  "deinit",
  "enum",
  "extension",
  "fileprivate",
  "func",
  "import",
  "init",
  "inout",
  "internal",
  "let",
  "open",
  "operator",
  "private",
  "precedencegroup",
  "protocol",
  "public",
  "rethrows",
  "static",
  "struct",
  "subscript",
  "typealias",
  "var",
  "break",
  "case",
  "catch",
  "continue",
  "default",
  "defer",
  "do",
  "else",
  "fallthrough",
  "for",
  "guard",
  "if",
  "in",
  "repeat",
  "return",
  "throw",
  "switch",
  "where",
  "while",
  "Any",
  "as",
  "await",
  "false",
  "is",
  "nil",
  "self",
  "Self",
  "super",
  "throws",
  "true",
  "try",
]);
const field = (k: string) => {
  const c = lowerCamel(k);
  return KEYWORDS.has(c) ? `\`${c}\`` : c;
};

const ty = typePrinter(
  {
    color: "PhuxRGBA",
    string: "String",
    bool: "Bool",
    int: "Int",
    float: "Double",
    double: "Double",
    u64: "UInt64",
  },
  (element) => `[${element}]`,
);

export function emitSwift({ R, S, sha }: { R: Resolved; S: Sources; sha: string }): string {
  const model = modelFor(R, S, sha, "ios");
  const value = literalPrinter(model, {
    scalar: { ...scalarLiterals, color: (v) => `PhuxRGBA(${rgbaHex(v)})`, u64: (v) => `0x${v}` },
    array: { open: "[", close: "]", empty: "[]" },
    struct: { open: "(", close: ")", field: (key) => `${field(key).replaceAll("`", "")}: ` },
    trailingComma: false,
  });
  const out = [
    `// ${HEADER}`,
    `// phux design tokens ${S.version} (house look: ${R.doc.house}).`,
    "// swiftlint:disable all",
    "",
    "/// An sRGB colour with straight (unmultiplied) alpha.",
    "public struct PhuxRGBA: Equatable, Hashable, Sendable {",
    "    public let r: UInt8",
    "    public let g: UInt8",
    "    public let b: UInt8",
    "    public let a: UInt8",
    "",
    "    /// The colour `0xRRGGBBAA`.",
    "    public init(_ rgba: UInt32) {",
    "        r = UInt8(truncatingIfNeeded: rgba >> 24)",
    "        g = UInt8(truncatingIfNeeded: rgba >> 16)",
    "        b = UInt8(truncatingIfNeeded: rgba >> 8)",
    "        a = UInt8(truncatingIfNeeded: rgba)",
    "    }",
    "}",
    "",
    "public enum PhuxTokens {",
  ];
  for (const s of model.structs) {
    out.push(`    public struct ${s.name}: Equatable, Sendable {`);
    for (const f of s.fields) out.push(`        public let ${field(f.key)}: ${ty(f.ty)}`);
    out.push("    }", "");
  }
  for (const r of model.roots)
    out.push(
      `    /// ${r.doc}`,
      `    public static let ${field(r.key)}: ${ty(r.ty)} = ${value(r.ty, r.value, 1)}`,
      "",
    );
  out.push("}");
  return out.join("\n") + "\n";
}

const u32 = (c: string) => `0x${c.slice(1)}`;

/** The catalog entries that ship on mobile, as plain data the app maps onto `TerminalTheme`. */
export function emitSwiftThemes(
  themes: CatalogTheme[],
  catalog: { aliases: Record<string, string>; legacy: any },
  finishes: Finishes,
): string {
  const entry = (t: CatalogTheme) =>
    [
      "        Entry(",
      `            id: ${quote(t.id)}, name: ${quote(t.name)}, dark: ${t.dark},`,
      "            ansi16: [",
      ...[0, 4, 8, 12].map(
        (i) =>
          `                ${t.ansi
            .slice(i, i + 4)
            .map(u32)
            .join(", ")}${i < 12 ? "," : ""}`,
      ),
      "            ],",
      `            foreground: ${u32(t.fg)}, background: ${u32(t.bg)}, cursor: ${u32(t.cursor)},`,
      `            accent: ${t.accent ? u32(t.accent) : "nil"}, selectionBackground: ${t.selection_bg ? u32(t.selection_bg) : "nil"},`,
      `            good: ${t.good ? u32(t.good) : "nil"}, quiet: ${t.quiet ? u32(t.quiet) : "nil"},`,
      `            icon: ${t.icon}`,
      "        )",
    ].join("\n");
  const map = (m: Record<string, string>) =>
    `[\n${Object.entries(m)
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([k, v]) => `        ${quote(k)}: ${quote(v)}`)
      .join(",\n")}\n    ]`;
  return [
    `// ${HEADER}`,
    "// The unified theme catalog (crates/phux-design/tokens/src/themes.json), entries that ship on mobile.",
    "// swiftlint:disable all",
    "",
    "public enum PhuxThemes {",
    "    /// Corner radii in points and depth from 0 to 1.",
    "    public struct Finish: Equatable, Sendable {",
    ...FINISH_SIZES.map((k) => `        public let ${k}: Double`),
    "    }",
    "",
    "    public static func finish(id: String) -> Finish? {",
    "        switch id {",
    ...Object.entries(finishes).map(
      ([id, f]) =>
        `        case ${quote(id)}: return Finish(${FINISH_SIZES.map((k) => `${k}: ${float(f[k])}`).join(", ")})`,
    ),
    "        default: return nil",
    "        }",
    "    }",
    "",
    "    /// One catalog theme: palette entries 0..15 and the defaults, each 0xRRGGBB.",
    "    public struct Entry: Equatable, Sendable {",
    "        public let id: String",
    "        public let name: String",
    "        public let dark: Bool",
    "        public let ansi16: [UInt32]",
    "        public let foreground: UInt32",
    "        public let background: UInt32",
    "        public let cursor: UInt32",
    "        public let accent: UInt32?",
    "        public let selectionBackground: UInt32?",
    "        public let good: UInt32?",
    "        public let quiet: UInt32?",
    "        /// Whether an alternate app icon exists for it.",
    "        public let icon: Bool",
    "    }",
    "",
    "    public static let bundled: [Entry] = [",
    themes.map(entry).join(",\n"),
    "    ]",
    "",
    "    /// Old ids kept for stored preferences, on every client.",
    `    public static let aliases: [String: String] = ${map(catalog.aliases)}`,
    "",
    "    /// Ids this app stored before the catalog was unified.",
    `    public static let legacy: [String: String] = ${map(catalog.legacy?.mobile ?? {})}`,
    "",
    "    /// The bundled theme for an id, following aliases.",
    "    public static func entry(id: String?) -> Entry? {",
    "        guard let id else { return nil }",
    "        let canonical = legacy[id] ?? aliases[id] ?? id",
    "        return bundled.first { $0.id == canonical }",
    "    }",
    "}",
    "",
  ].join("\n");
}
