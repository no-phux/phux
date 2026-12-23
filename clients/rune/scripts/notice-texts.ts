/**
 * Rune's crates, and OpenCode's in the shipping `opencode-view`
 * feature, inherit the license at the root of their pinned checkout.
 */
import { resolve } from "node:path";
import { readFileSync } from "node:fs";
import {
  type CanonicalLicenses,
  type Crate,
  licenseTexts,
  noticeTexts,
} from "./third-party.ts";

/** Fixed, compiled-in identity assets ship their actual license on every platform. */
export function identityNotices(
  licensePath = resolve(import.meta.dir, "../assets/identity/LICENSE"),
): string {
  const license = readFileSync(licensePath, "utf8").trim();
  if (!license) throw new Error("Identity asset LICENSE is empty");
  return `\n@lobehub/icons — Claude, Codex and OpenCode identity marks\nhttps://github.com/lobehub/lobe-icons\n\n${license}\n`;
}

/**
 * The notice for phux's Blood engine, from the repository's own. Only for a
 * build that links it: Android and Windows link libghostty.
 */
export function engineNotice(
  noticesPath = resolve(import.meta.dir, "../../../THIRD-PARTY-NOTICES.md"),
): string {
  const start = "\n## Blood (MIT)\n";
  const [, after] = readFileSync(noticesPath, "utf8").split(start);
  const section = after?.split("\n---\n")[0]?.trim();
  if (!section) throw new Error(`${noticesPath} has no Blood notice`);
  return `${start}\n${section}\n`;
}

/** The git workspaces whose crates carry no license of their own: each named by a crate in it. */
const WORKSPACES: { crate: string; what: string; required: boolean }[] = [
  { crate: "rune", what: "Rune", required: true },
  { crate: "session-view", what: "opencode", required: false },
];

export function runeNoticeReader(crates: Crate[], canonical: CanonicalLicenses) {
  const roots: { root: string; texts: Map<string, string> }[] = [];
  for (const { crate: name, what, required } of WORKSPACES) {
    const member = crates.find((crate) => crate.name === name);
    if (member === undefined) {
      if (required) throw new Error(`${what} is missing from the shipping graph`);
      continue;
    }
    const root = resolve(member.dir, "../..");
    const texts = licenseTexts(root);
    if (!texts.has("LICENSE")) throw new Error(`${what}'s workspace LICENSE is missing`);
    roots.push({ root, texts });
  }
  return (crate: Crate): Map<string, string> => {
    const workspace = roots.find(({ root }) => crate.dir === resolve(root, "crates", crate.name));
    if (workspace === undefined) return noticeTexts(crate, canonical);
    // Keep crate-local notices too; don't replace actual attribution with a canonical fallback.
    const notices = new Map([
      ...[...workspace.texts].map(([name, body]): [string, string] => [`workspace/${name}`, body]),
      ...licenseTexts(crate.dir),
    ]);
    if (crate.name === "rune-text-fonts") {
      for (const font of ["Inter", "IBMPlexMono"]) {
        const name = `assets/${font}-LICENSE.txt`;
        const body = readFileSync(resolve(crate.dir, name), "utf8").trim();
        if (!body) throw new Error(`Empty font license: ${name}`);
        notices.set(name, body);
      }
    }
    return notices;
  };
}
