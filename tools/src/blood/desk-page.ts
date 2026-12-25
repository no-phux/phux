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

/** Serves the page, starts Chrome on it, and runs the script. `CHROME` names another browser. */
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
      site.url.href,
    ],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
  try {
    const port = await devtools(chrome, profile);
    const text = readFileSync(join(PAGE, "chrome.desk"), "utf8");
    const script = join(folder, "chrome.desk");
    writeFileSync(script, text.replaceAll("@PORT@", port).replaceAll("@SAID@", said));
    const code = await deskRun([script]);
    process.stdout.write(`the page said:\n${readFileSync(said, "utf8")}`);
    return code;
  } finally {
    chrome.kill();
    await chrome.exited;
    await site.stop(true);
    rmSync(folder, { recursive: true, force: true, maxRetries: 5 });
  }
}
