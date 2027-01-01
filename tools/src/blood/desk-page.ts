// A real Chrome page in the desktop app: a person's click, letters, key and wheel arrive in the page.
import { appendFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { deskRun } from "./desk-run.ts";

const PAGE = join(ROOT, "blood/desktop/scripts/page");

/** Fills in what a script does not know. */
function script(folder: string, name: string, known: Record<string, string>): string {
  let text = readFileSync(join(PAGE, name), "utf8").replaceAll("@SAID@", join(folder, "said"));
  for (const [word, value] of Object.entries(known)) text = text.replaceAll(`@${word}@`, value);
  const path = join(folder, name);
  writeFileSync(path, text);
  return path;
}

/** What a run has: the browser, a folder of its own, and the address of the page. */
type Run = { readonly browser: string; readonly folder: string; readonly site: string };

/** Has the server open the page as a tile. `CHROME_ARGS` is what else the browser needs here. */
async function asTile({ browser, folder, site }: Run): Promise<number> {
  const command = `${browser} ${process.env["CHROME_ARGS"] ?? ""}`.trim();
  const known = { BROWSER: command, SITE: site };
  return await deskRun(["shop.desk", "find.desk"].map((name) => script(folder, name, known)));
}

/**
 * Serves the page and runs the script that uses it.
 * `CHROME` names another browser.
 */
export async function deskPage(): Promise<number> {
  const browser = process.env["CHROME"] ?? Bun.which("google-chrome");
  if (browser === null) throw new Failure("no google-chrome; set CHROME");
  const folder = mkdtempSync(join(tmpdir(), "desk-page-"));
  const said = join(folder, "said");
  writeFileSync(said, "");
  const site = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(request) {
      if (new URL(request.url).pathname !== "/said")
        return new Response(Bun.file(join(PAGE, "shop.html")));
      appendFileSync(said, `${await request.text()}\n`);
      return new Response("");
    },
  });
  try {
    const code = await asTile({ browser, folder, site: site.url.href });
    process.stdout.write(`the page said:\n${readFileSync(said, "utf8")}`);
    return code;
  } finally {
    await site.stop(true);
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
  }
}
