// A real Chrome page in the desktop app: a person's click, letters, key and wheel arrive in the page.
import {
  appendFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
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

/** The port that Chrome chose for its DevTools, which it writes into its profile. */
async function devtools(chrome: Bun.Subprocess, profile: string): Promise<string> {
  const file = join(profile, "DevToolsActivePort");
  const until = Date.now() + 30_000;
  while (Date.now() < until && chrome.exitCode === null) {
    const port = existsSync(file) ? /^\d+$/m.exec(readFileSync(file, "utf8"))?.[0] : undefined;
    if (port !== undefined) return port;
    await Bun.sleep(100);
  }
  throw new Failure("Chrome did not start; what it said is above");
}

/** What a run has: the browser, a folder of its own, and the address of the page. */
type Run = { readonly browser: string; readonly folder: string; readonly site: string };

/** Starts Chrome on the page, and has a 1.x server mirror it. */
async function mirrored({ browser, folder, site }: Run): Promise<number> {
  const profile = join(folder, "profile");
  // Its sandbox stays on. Where it cannot start with it, this fails.
  const chrome = Bun.spawn(
    [
      browser,
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--window-size=1280,900",
      site,
    ],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
  try {
    const port = await devtools(chrome, profile);
    return await deskRun([script(folder, "chrome.desk", { PORT: port })]);
  } finally {
    chrome.kill();
    await chrome.exited;
  }
}

/** Has a 2.0 server open the page as a tile. `CHROME_ARGS` is what else the browser needs here. */
async function asTile({ browser, folder, site }: Run): Promise<number> {
  const command = `${browser} ${process.env["CHROME_ARGS"] ?? ""}`.trim();
  return await deskRun([script(folder, "two.desk", { BROWSER: command, SITE: site })]);
}

/**
 * Serves the page and runs the script that uses it, on a server of the line `DESK_LINE`.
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
  const opens = process.env["DESK_LINE"] === "2.0" ? asTile : mirrored;
  try {
    const code = await opens({ browser, folder, site: site.url.href });
    process.stdout.write(`the page said:\n${readFileSync(said, "utf8")}`);
    return code;
  } finally {
    await site.stop(true);
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
  }
}
