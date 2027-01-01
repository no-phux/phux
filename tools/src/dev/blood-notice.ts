// phux ships Blood's licence text with its engine. The text is copied from the pinned commit into
// THIRD-PARTY-NOTICES.md, so a build of a new pin checks that the copy still holds.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";

const NOTICES = "THIRD-PARTY-NOTICES.md";

/** Sections of Blood's own notices that cover files the engine compiles, and the licences they use. */
const IN_ENGINE = [
  "Unicode License V3",
  "Zstandard — BSD License",
  "libdeflate — MIT License",
  "Ghostty — MIT License",
  "MIT License",
  "BSD License (Zstandard)",
];
/** Sections for files the engine does not compile. */
const NOT_IN_ENGINE = [
  "notcurses — Apache License 2.0",
  "Project Wycheproof — Apache License 2.0",
  "musl — MIT License",
  "FDLIBM — LicenseRef-FDLIBM",
  "Brotli - MIT License",
  "image-rs — MIT License or Apache License 2.0",
  "tree-sitter-javascript — MIT License",
  "jsdiff — BSD 3-Clause License",
  "OpenCode — MIT License",
  "OpenTUI — MIT License",
  "Żmij — MIT License",
  "Dragonbox — Apache License 2.0 with LLVM Exceptions or Boost Software License 1.0",
  "1BRC — Apache License 2.0",
  "Zoekt — Apache License 2.0",
  "wayland-protocols — MIT License",
  "wayland-protocols (text-input-unstable-v3) - HPND-sell-variant",
  "wlr-protocols (wlr-layer-shell) — HPND-sell-variant",
  "Apache License 2.0",
  "LLVM Exceptions to the Apache 2.0 License",
  "BSD 3-Clause License (jsdiff)",
];

/** Fail unless ROOT's notices hold what the Blood checkout at SOURCE says about the engine. */
export function checkBloodNotice(source: string, root = ROOT): void {
  const ours = readFileSync(join(root, NOTICES), "utf8");
  const theirs = (name: string): string => readFileSync(join(source, name), "utf8").trim();
  const holds = (what: string, text: string): void => {
    if (!ours.includes(text))
      throw new Failure(`${NOTICES}: Blood's ${what} is not the pinned commit's; copy it again`);
  };
  holds("LICENSE", theirs("LICENSE"));
  holds("UNICODE-LICENSE.txt", theirs("UNICODE-LICENSE.txt"));
  const [, ...sections] = theirs(NOTICES).split(/^## /m);
  const found = sections.map((text) => text.split("\n", 1)[0] ?? "");
  for (const [at, title] of found.entries()) {
    if (IN_ENGINE.includes(title)) holds(`"${title}"`, `### ${sections[at]?.trim() ?? ""}`);
    else if (!NOT_IN_ENGINE.includes(title))
      throw new Failure(
        `Blood's notices have a new section, "${title}": say in blood-notice.ts whether the engine uses it`,
      );
  }
  const gone = IN_ENGINE.find((title) => !found.includes(title));
  if (gone !== undefined) throw new Failure(`Blood's notices no longer have "${gone}"`);
}
