// The vocabulary gates over the pages a user reads first.
//
//   words   start, agents, everyday, connect, customize and automate pages, and the Rune
//           README, say tab and pane: the retired names (window and group
//           for a tab, member and a capitalised Terminal for a pane) come
//           from the `retired` block of the design vocabulary, the list the
//           CLI help, MCP tool text and action table are tested against
//   jargon  start, agents, everyday and connect pages explain instead of naming internals
//           (courier, adapter, receipt, qualify, ADR numbers, ...)
//
// Both read prose only: fenced blocks and inline code spans are syntax. A
// page written for extension authors opts out with `audience: authors` in
// its frontmatter; internals and build pages are never checked.
import { readFileSync } from "node:fs";
import { prose, withoutCode } from "./markdown.ts";

/** The design vocabulary, relative to the repository root. */
export const VOCABULARY = "crates/phux-design/tokens/src/vocabulary.json";

/** Pages outside docs/ the words gate reads too. */
export const WORD_PAGES = ["clients/rune/README.md"];

/** Nav groups each gate reads. */
export const WORD_GROUPS = ["start", "agents", "everyday", "connect", "customize", "automate"];
export const JARGON_GROUPS = ["start", "agents", "everyday", "connect"];

/** The `retired` block of the vocabulary. */
export interface Retired {
  readonly words: Record<string, string>;
  readonly exact: Record<string, string>;
  readonly phrases: Record<string, string>;
  readonly proper: readonly string[];
  readonly allowed: readonly string[];
}

/** The retired names, or undefined when the vocabulary is missing or has no block. */
export function loadRetired(root: string): Retired | undefined {
  try {
    const vocabulary = JSON.parse(readFileSync(`${root}/${VOCABULARY}`, "utf8")) as {
      readonly retired?: Partial<Retired>;
    };
    const retired = vocabulary.retired;
    return retired?.words === undefined ? undefined : (retired as Retired);
  } catch {
    return undefined;
  }
}

/** Internal terms a user page explains instead of naming. */
const JARGON =
  /(?<![A-Za-z0-9_-])(couriers?|captured|adapters?|receipts?|incarnations?|qualif[a-z]*|generations?|settle[ds]?|epochs?|ADR-[0-9]+)(?![A-Za-z0-9_-])/gi;

/** `line` with each proper name (as written) and allowed phrase (any case) blanked, offsets kept. */
function masked(line: string, retired: Retired): string {
  let text = line;
  for (const name of retired.proper) {
    const word = new RegExp(`(?<![A-Za-z0-9-])${name}(?![A-Za-z0-9-])`, "g");
    text = text.replace(word, " ".repeat(name.length));
  }
  const lower = text.toLowerCase();
  const chars = text.split("");
  // A letter whose lowercase changes length would shift every offset.
  if (chars.length !== lower.length) return text;
  for (const phrase of retired.allowed) {
    for (let at = lower.indexOf(phrase); at >= 0; at = lower.indexOf(phrase, at + 1)) {
      chars.fill(" ", at, at + phrase.length);
    }
  }
  return chars.join("");
}

/** Words split as the Rust check splits them: on anything but letters, digits, `_`, `-`. */
function words(text: string): string[] {
  return text.split(/[^\p{L}\p{N}_-]+/u).filter((w) => w !== "");
}

/** The retired names in one prose line, as `"old" (say new)`. */
export function oldNames(line: string, retired: Retired): string[] {
  const text = masked(withoutCode(line), retired);
  const lower = text.toLowerCase();
  const found: string[] = [];
  for (const word of words(lower)) {
    const say = retired.words[word];
    if (say !== undefined) found.push(`"${word}" (say ${say})`);
  }
  for (const word of words(text)) {
    const say = retired.exact[word];
    if (say !== undefined) found.push(`"${word}" (say ${say})`);
  }
  for (const [old, say] of Object.entries(retired.phrases)) {
    if (lower.includes(old)) found.push(`"${old}" (say ${say})`);
  }
  return found;
}

/** The internal terms in one prose line. */
export function jargon(line: string): string[] {
  return [...withoutCode(line).matchAll(JARGON)].map((m) => m[0]);
}

/** Each `[line, problem]` of `text` that `check` finds in its prose, frontmatter skipped. */
export function proseProblems(text: string, check: (line: string) => string[]): [number, string][] {
  const found: [number, string][] = [];
  const end = text.startsWith("---\n") ? text.indexOf("\n---", 3) : -1;
  const body = end < 0 ? 0 : text.slice(0, end + 4).split("\n").length;
  for (const [line, content] of prose(text)) {
    if (line <= body) continue;
    for (const problem of check(content)) found.push([line, problem]);
  }
  return found;
}

/** Whether a page in `group` with `audience` is read by a gate over `groups`. */
export function inScope(
  group: string | undefined,
  audience: string | undefined,
  groups: readonly string[],
): boolean {
  return audience !== "authors" && group !== undefined && groups.includes(group);
}
