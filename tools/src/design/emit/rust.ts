/** tokens/rust/phux_tokens.rs for phux-design: plain const data, no dependencies, wasm-clean. */
import { FINISH_SIZES, type CatalogTheme, type Finishes } from "../sources.ts";
import type { Resolved, Sources } from "../tokens.ts";
import {
  HEADER,
  build,
  float,
  forPlatform,
  iosRoots,
  quote,
  rgbaHex,
  tokenRoots,
  type Model,
  type Ty,
} from "./model.ts";
import { literalPrinter, scalarLiterals, typePrinter } from "./render.ts";

const KEYWORDS = new Set([
  "as",
  "break",
  "const",
  "continue",
  "crate",
  "else",
  "enum",
  "extern",
  "false",
  "fn",
  "for",
  "if",
  "impl",
  "in",
  "let",
  "loop",
  "match",
  "mod",
  "move",
  "mut",
  "pub",
  "ref",
  "return",
  "self",
  "Self",
  "static",
  "struct",
  "super",
  "trait",
  "true",
  "type",
  "unsafe",
  "use",
  "where",
  "while",
  "async",
  "await",
  "dyn",
  "abstract",
  "become",
  "box",
  "do",
  "final",
  "macro",
  "override",
  "priv",
  "typeof",
  "unsized",
  "virtual",
  "yield",
  "try",
  "gen",
]);
const field = (k: string) => (KEYWORDS.has(k) ? `r#${k}` : k);
/** `0x141619FF` -> `0x1416_19FF` (clippy::unreadable_literal). */
const grouped = (h: string) => `0x${h.slice(2).replace(/\B(?=(?:[0-9A-F]{4})+$)/g, "_")}`;

/** Roots no Rust client reads: the reader look is the web's (CSS), haptics the mobile apps'. */
const UNREAD = new Set(["reader", "haptic"]);

/** The theme catalog and the ids older clients stored, as `phux_design::catalog` wraps them. */
function catalog({ themes, aliases, legacy }: Resolved["catalog"]): string[] {
  const rgb = (c: string) => `h(${grouped(`0x${c.slice(1)}`)})`;
  const maybe = (c: string | null | undefined) => (c ? `Some(${rgb(c)})` : "None");
  const theme = (t: CatalogTheme) =>
    [
      `    CatalogTheme { id: ${quote(t.id)}, name: ${quote(t.name)}, dark: ${t.dark}, icon: ${t.icon}, ships: &[${t.ships.map(quote).join(", ")}],`,
      `        bg: ${rgb(t.bg)}, fg: ${rgb(t.fg)}, cursor: ${rgb(t.cursor)}, accent: ${maybe(t.accent)}, selection_bg: ${maybe(t.selection_bg)},`,
      `        good: ${maybe(t.good)}, quiet: ${maybe(t.quiet)},`,
      `        ansi: [${t.ansi.map(rgb).join(", ")}] },`,
    ].join("\n");
  const pairs = (name: string, doc: string, m: Record<string, string>) => [
    `/// ${doc}`,
    `pub const ${name}: &[(&str, &str)] = &[`,
    ...Object.entries(m).map(([k, v]) => `    (${quote(k)}, ${quote(v)}),`),
    "];",
    "",
  ];
  return [
    "use crate::catalog::CatalogTheme;",
    "const fn h(rgb: u32) -> crate::Rgb8 {",
    "    crate::Rgb8::hex(rgb)",
    "}",
    "",
    "/// The theme catalog (`tokens/src/themes.json`), the house terminal first.",
    "pub const CATALOG: &[CatalogTheme] = &[",
    ...themes.map(theme),
    "];",
    "",
    ...pairs("CATALOG_ALIASES", "Old id to catalog id, for stored preferences.", aliases),
    ...pairs("CATALOG_LEGACY_MOBILE", "Mobile's own older ids.", legacy?.mobile ?? {}),
  ];
}

function finishRegistry(finishes: Finishes): string[] {
  return [
    "/// Corner radii and depth from 0 to 1.",
    "#[derive(Debug, Clone, Copy, PartialEq)]",
    "pub struct Finish {",
    ...FINISH_SIZES.map((k) => `    pub ${k}: f32,`),
    "}",
    "",
    "/// Classic and unknown finish ids use the client's defaults.",
    "#[must_use]",
    "pub fn finish(id: &str) -> Option<Finish> {",
    "    match id {",
    ...Object.entries(finishes).flatMap(([id, finish]) => [
      `        ${quote(id)} => Some(Finish {`,
      ...FINISH_SIZES.map((k) => `            ${k}: ${float(finish[k])},`),
      "        }),",
    ]),
    "        _ => None,",
    "    }",
    "}",
    "",
  ];
}

/** Bars the solver compares in f64 (Swift's Double), so they are not widened from f32. */
const F64_FIELDS = new Set(["Identity.host_bar", "Identity.host_ease_max"]);

/** Whether a type holds a float anywhere, so it can't derive Eq. */
function floaty(t: Ty, model: Model): boolean {
  if (t.kind === "scalar") return t.scalar === "float" || t.scalar === "double";
  if (t.kind === "array") return floaty(t.of, model);
  return model.structs.find((s) => s.name === t.name)!.fields.some((f) => floaty(f.ty, model));
}

const ty = typePrinter(
  {
    color: "Rgba",
    string: "&'static str",
    bool: "bool",
    int: "u32",
    float: "f32",
    double: "f64",
    u64: "u64",
  },
  (element) => `&'static [${element}]`,
);

export function emitRust({ R, S, sha }: { R: Resolved; S: Sources; sha: string }): string {
  const roots = tokenRoots(R, S, sha).filter((r) => !UNREAD.has(r.key));
  const model = build([
    ...roots.map((r) => ({ ...r, value: forPlatform(r.value, "desktop") })),
    ...iosRoots(R),
  ]);
  // `phux_design::Roles` composites the flat forms itself (`solve::flatten`), as for any theme.
  const roles = model.structs.find((s) => s.name === "Roles")!;
  roles.fields = roles.fields.filter((f) => f.key !== "flat");
  const value = literalPrinter(model, {
    scalar: {
      ...scalarLiterals,
      color: (v) => `Rgba::hex(${grouped(rgbaHex(v))})`,
      u64: (v) => grouped(`0x${v}`),
    },
    array: { open: "&[", close: "]", empty: "&[]" },
    struct: { open: " {", close: "}", field: (key) => `${field(key)}: ` },
    trailingComma: true,
  });
  const out = [
    `// ${HEADER}`,
    `//! phux design tokens ${S.version} (house look: ${R.doc.house}).`,
    "//!",
    "//! Plain `const` data. `phux-design` wraps it with the solver, `tone_of`, `plural` and `catalog`.",
    "",
    "/// An sRGB colour with straight (unmultiplied) alpha.",
    "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]",
    "pub struct Rgba {",
    "    /// Red, 0-255.",
    "    pub r: u8,",
    "    /// Green, 0-255.",
    "    pub g: u8,",
    "    /// Blue, 0-255.",
    "    pub b: u8,",
    "    /// Alpha, 0-255; 255 is opaque.",
    "    pub a: u8,",
    "}",
    "",
    "impl Rgba {",
    "    /// The colour `0xRRGGBBAA`.",
    "    #[must_use]",
    "    pub const fn hex(rgba: u32) -> Self {",
    "        let [r, g, b, a] = rgba.to_be_bytes();",
    "        Self { r, g, b, a }",
    "    }",
    "}",
    "",
  ];
  for (const s of model.structs) {
    const eq = floaty({ kind: "struct", name: s.name }, model) ? "" : ", Eq";
    out.push(`#[derive(Debug, Clone, Copy, PartialEq${eq})]`, `pub struct ${s.name} {`);
    for (const f of s.fields) {
      const type = F64_FIELDS.has(`${s.name}.${f.key}`) ? "f64" : ty(f.ty);
      out.push(`    pub ${field(f.key)}: ${type},`);
    }
    out.push("}", "");
  }
  for (const r of model.roots) {
    out.push(
      `/// ${r.doc}`,
      `pub const ${r.key.toUpperCase()}: ${ty(r.ty).replace("&'static ", "&")} = ${value(r.ty, r.value, 0)};`,
      "",
    );
  }
  out.push(...catalog(R.catalog));
  out.push(...finishRegistry(R.finishes));
  return out.join("\n").replace(/\n+$/, "\n");
}
