import { writeFile } from "node:fs/promises";
import { join } from "node:path";

/**
 * The explicit scratch `binary` for the lifecycle smoke, never one from PATH,
 * an installation or a production server.
 *
 * The smoke's process stands in for OMP in the pane, and phux can tell it is
 * not there. The extension asks `status --json` for that, so this leaves the
 * question unanswered, as a phux older than the check does.
 */
export async function paneStandIn(root: string, binary: string): Promise<string> {
  const path = join(root, "phux-stand-in");
  await writeFile(path, `#!/bin/sh\n[ "$*" = "status --json" ] && exit 1\nexec '${binary}' "$@"\n`, { mode: 0o755 });
  return path;
}
