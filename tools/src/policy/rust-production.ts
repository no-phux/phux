// The production part of a Rust source file, for policies that read what
// ships: comments blanked, and every item behind `#[cfg(test)]` or
// `#[cfg(any(test, ..))]` blanked with them. Offsets and line numbers hold,
// and string literals stay, since a string is shipped text.

const WORD = /[A-Za-z0-9_]/;
const TEST_GATE = /#\[cfg\(\s*(?:test\s*\)|any\(\s*test\b)/g;

/** The index after a `"..."` string opening at `at`, escapes honoured. */
function stringEnd(source: string, at: number): number {
  let i = at + 1;
  while (i < source.length) {
    const char = source[i];
    i += char === "\\" ? 2 : 1;
    if (char === '"') break;
  }
  return Math.min(i, source.length);
}

/** The index after an `r#"..."#` string whose `r` is at `at`, if it is one. */
function rawStringEnd(source: string, at: number): number | undefined {
  let hashes = 0;
  while (source[at + 1 + hashes] === "#") hashes += 1;
  if (source[at + 1 + hashes] !== '"') return undefined;
  const close = source.indexOf(`"${"#".repeat(hashes)}`, at + 2 + hashes);
  return close === -1 ? source.length : close + 1 + hashes;
}

/** The index after a char literal opening at `at`; undefined for a lifetime. */
function charEnd(source: string, at: number): number | undefined {
  if (source[at + 1] === "\\") {
    const close = source.indexOf("'", at + 3);
    return close === -1 || close > at + 12 ? undefined : close + 1;
  }
  const wide = (source.codePointAt(at + 1) ?? 0) > 0xffff ? 2 : 1;
  return source[at + 1 + wide] === "'" ? at + 2 + wide : undefined;
}

/** The index after the block comment opening at `at`; block comments nest. */
function blockCommentEnd(source: string, at: number): number {
  let depth = 0;
  let i = at;
  while (i < source.length) {
    const two = source.slice(i, i + 2);
    if (two === "/*") depth += 1;
    if (two === "*/") depth -= 1;
    i += two === "/*" || two === "*/" ? 2 : 1;
    if (depth === 0) break;
  }
  return i;
}

type Span = { from: number; to: number; kind: "comment" | "literal" };

/** The comment or literal starting at `at`, if one does. */
function spanAt(source: string, at: number): Span | undefined {
  const char = source[at];
  const next = source[at + 1];
  const literal = (to: number | undefined): Span | undefined =>
    to === undefined ? undefined : { from: at, to, kind: "literal" };
  if (char === "/" && next === "/") {
    const end = source.indexOf("\n", at);
    return { from: at, to: end === -1 ? source.length : end, kind: "comment" };
  }
  if (char === "/" && next === "*") {
    return { from: at, to: blockCommentEnd(source, at), kind: "comment" };
  }
  if (char === '"') return literal(stringEnd(source, at));
  if (char === "'") return literal(charEnd(source, at));
  const before = source[at - 1] ?? "";
  const prefixed = (before === "b" || before === "c") && !WORD.test(source[at - 2] ?? "");
  const starts = !WORD.test(before) || prefixed;
  return char === "r" && starts ? literal(rawStringEnd(source, at)) : undefined;
}

function blank(chars: string[], from: number, to: number): void {
  for (let i = from; i < to; i += 1) if (chars[i] !== "\n") chars[i] = " ";
}

/** `source` twice: comments blanked, and comments and literals blanked. */
function masked(source: string): { kept: string[]; bare: string } {
  const kept = source.split("");
  const bare = source.split("");
  let at = 0;
  while (at < source.length) {
    const span = spanAt(source, at);
    if (span === undefined) {
      at += 1;
      continue;
    }
    if (span.kind === "comment") blank(kept, span.from, span.to);
    blank(bare, span.from, span.to);
    at = Math.max(span.to, at + 1);
  }
  return { kept, bare: bare.join("") };
}

/** Rust with comments and literals blanked, including test code. */
export function rustCode(source: string): string {
  return masked(source).bare;
}

/** The index after the bracket group opening at `at` in `bare`. */
function groupEnd(bare: string, at: number): number {
  let depth = 0;
  for (let i = at; i < bare.length; i += 1) {
    const char = bare[i] ?? "";
    if ("([{".includes(char)) depth += 1;
    if (")]}".includes(char)) depth -= 1;
    if (depth === 0) return i + 1;
  }
  return bare.length;
}

/** The index after the item whose attributes start at `at`: its `;` or closing `}`. */
function itemEnd(bare: string, at: number): number {
  let i = at;
  for (;;) {
    while (/\s/.test(bare[i] ?? "")) i += 1;
    if (bare[i] !== "#") break;
    i = groupEnd(bare, i + 1);
  }
  let depth = 0;
  for (; i < bare.length; i += 1) {
    const char = bare[i] ?? "";
    if ("([{".includes(char)) depth += 1;
    if (")]".includes(char)) depth -= 1;
    if (char === "}") {
      depth -= 1;
      if (depth <= 0) return i + 1;
    }
    if (char === ";" && depth === 0) return i + 1;
  }
  return bare.length;
}

export type Production = {
  /** The source with comments and test-only items blanked. */
  text: string;
  /** Modules declared out of line behind a test gate: `#[cfg(test)] mod name;`. */
  testModules: string[];
};

export function production(source: string): Production {
  const { kept, bare } = masked(source);
  const testModules: string[] = [];
  // A file that is test-only as a whole.
  if (/#!\[cfg\(\s*test\s*\)\s*\]/.test(bare)) blank(kept, 0, kept.length);
  let done = 0;
  for (const gate of bare.matchAll(TEST_GATE)) {
    if (gate.index < done) continue;
    done = itemEnd(bare, gate.index);
    const declared = /\bmod\s+(\w+)\s*;$/.exec(bare.slice(gate.index, done));
    if (declared?.[1] !== undefined) testModules.push(declared[1]);
    blank(kept, gate.index, done);
  }
  return { text: kept.join(""), testModules };
}

/** The directory a file's child modules live in: `a/b.rs` -> `a/b`, `a/mod.rs` -> `a`. */
function moduleDir(path: string): string {
  const dir = path.slice(0, path.lastIndexOf("/"));
  const stem = path.slice(path.lastIndexOf("/") + 1).replace(/\.rs$/, "");
  return ["mod", "lib", "main"].includes(stem) ? dir : `${dir}/${stem}`;
}

/**
 * The production text of each file in `files` (path -> source), without the
 * files of a module some other file declares behind a test gate.
 */
export function productionFiles(files: Readonly<Record<string, string>>): Record<string, string> {
  const parsed = Object.entries(files).map(([path, source]) => ({ path, ...production(source) }));
  const tests = parsed.flatMap(({ path, testModules }) =>
    testModules.map((name) => `${moduleDir(path)}/${name}`),
  );
  const isTest = (path: string): boolean =>
    tests.some((module) => path === `${module}.rs` || path.startsWith(`${module}/`));
  return Object.fromEntries(
    parsed.filter(({ path }) => !isTest(path)).map(({ path, text }) => [path, text]),
  );
}
