// No emoji in committed prose, config, scripts or workflows. Source code and
// its fixtures keep them only as data: wide-glyph, grapheme and agent-output
// test strings, and pane-icon examples.
import { expect, test } from "bun:test";
import { trackedText } from "../lib/git.ts";

const EMOJI = /\p{Emoji_Presentation}|\p{Extended_Pictographic}️/u;

/** Paths where an emoji is data, each with why. */
const DATA: [RegExp, string][] = [
  [/\.(rs|ts|swift)$/, "source: wide-glyph and grapheme test strings"],
  [/^crates\/[^/]+\/src\/fixtures\//, "captured agent screens"],
  [/^blood\/shipped\/agents\//, "the same glyphs"],
  [/^crates\/phux-agent-rules\/rules\/[^/]+\.toml$/, "glyphs the agents themselves print"],
  [/^crates\/phux-config\/src\/default\/[^/]+\.toml$/, "pane-icon defaults"],
  [/^blood\/config\/(shipped|told)\//, "pane-icon defaults, and configs with an icon"],
  [/^docs\/reference\/config\.md$/, "generated from the config defaults"],
  [/^docs\/program-sequences\.md$/, "a pane-icon example"],
  [/^\.beads\//, "written by bd"],
];

function emojiFailures(files: Record<string, string>): string[] {
  return Object.entries(files)
    .filter(([path, text]) => !DATA.some(([re]) => re.test(path)) && EMOJI.test(text))
    .map(([path, text]) => {
      const line = text.split("\n").findIndex((l) => EMOJI.test(l)) + 1;
      return `${path}:${line}: emoji in a committed file`;
    });
}

test("tracked prose, config, scripts and workflows carry no emoji", () => {
  expect(emojiFailures(trackedText())).toEqual([]);
});

test("the check flags emoji outside data paths and ignores plain symbols", () => {
  expect(
    emojiFailures({
      "README.md": "Ship it \u{1F680}\n",
      "docs/a.md": "ok ⚠️\n",
      "docs/b.md": "arrows → ✓ © ●\n",
      "crates/x/src/lib.rs": '"\u{1F980}"',
    }),
  ).toEqual(["README.md:1: emoji in a committed file", "docs/a.md:1: emoji in a committed file"]);
});
