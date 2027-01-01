// Which assets of a channel's release an older build left there.
import { TARGETS, type CommitChannel } from "./manifest.ts";

/** The prefixes of the assets that one publish of a channel replaces: the CLI's, or the desktop app's. */
export const CLI_FAMILIES = ["phux-", "phux-server-"];
export const DESKTOP_FAMILIES = ["phux-desktop-"];

/**
 * The assets of `channel` among `names`, of `families`, that belong to no commit in `keep`. Those of the desktop app
 * before Phux Blood are called `phux-desktop-next.` too, for other targets. They are not ours to drop.
 */
export function staleAssets(
  channel: CommitChannel,
  names: readonly string[],
  keep: readonly string[],
  families: readonly string[] = CLI_FAMILIES,
): string[] {
  const prefixes = families.map((family) => `${family}${channel}.`);
  return names.filter((name) => {
    const family = prefixes.find((prefix) => name.startsWith(prefix));
    if (!TARGETS.some((target) => name.includes(`-${target}.`))) return false;
    return family !== undefined && !keep.some((sha) => name.startsWith(`${family}${sha}-`));
  });
}
