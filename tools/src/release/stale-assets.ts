// Which assets of a channel's release an older build left there.
import type { CommitChannel } from "./manifest.ts";

/** The prefixes of the assets that one publish of a channel replaces: the CLI's, or the desktop app's. */
export const CLI_FAMILIES = ["phux-", "phux-server-"];
export const DESKTOP_FAMILIES = ["phux-desktop-"];

/** The assets of `channel` among `names`, of `families`, that belong to no commit in `keep`. */
export function staleAssets(
  channel: CommitChannel,
  names: readonly string[],
  keep: readonly string[],
  families: readonly string[] = CLI_FAMILIES,
): string[] {
  const prefixes = families.map((family) => `${family}${channel}.`);
  return names.filter((name) => {
    const family = prefixes.find((prefix) => name.startsWith(prefix));
    return family !== undefined && !keep.some((sha) => name.startsWith(`${family}${sha}-`));
  });
}
