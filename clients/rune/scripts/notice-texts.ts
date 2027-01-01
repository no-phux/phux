/** Notices for what the phone apps carry beside their crates. */
import { resolve } from "node:path";
import { readFileSync } from "node:fs";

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
