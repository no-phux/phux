// Tests make their temporary folders in one that goes when they end, and so leave none behind: thousands of them
// once used up every file that /tmp can hold.
import { afterAll } from "bun:test";
import { mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Short, since the path of a socket may have about a hundred letters.
const folder = mkdtempSync(join(realpathSync(tmpdir()), "pt-"));
process.env["TMPDIR"] = folder;
afterAll(() => {
  rmSync(folder, { recursive: true, force: true });
});
