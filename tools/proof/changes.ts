// What a change costs the one who asks for it, and what others wait meanwhile. usage: changes.ts NAME PHUX
import { mkdtempSync, rmSync } from "node:fs";
const [name, phux] = process.argv.slice(2) as [string, string];
const home = mkdtempSync("/tmp/ch.");
const env: Record<string, string> = { HOME: home, XDG_RUNTIME_DIR: home, XDG_STATE_HOME: home + "/state", XDG_CONFIG_HOME: home + "/config", PATH: "/usr/bin:/bin", SHELL: "/bin/sh", LC_ALL: "C" };
if (process.env["SLOW"]) env["LD_PRELOAD"] = process.env["SLOW"];
const plain = { ...env }; delete plain["LD_PRELOAD"];
const at = ["--socket", home + "/p.sock"];
const server = Bun.spawn([phux, ...at, "server"], { env, stdout: "ignore", stderr: "ignore" });
async function run(...words: string[]): Promise<number> {
  const from = performance.now();
  const p = Bun.spawn([phux, ...at, ...words], { env: plain, stdout: "pipe", stderr: "pipe" });
  const code = await p.exited;
  if (code !== 0) throw new Error(words.join(" ") + ": " + (await new Response(p.stderr).text()));
  return performance.now() - from;
}
const say = (what: string, all: number[]) => { all.sort((a, b) => a - b); console.log(`${name} | ${what} | middle ${all[all.length >> 1]!.toFixed(1)} ms | worst ${all.at(-1)!.toFixed(1)} ms | of ${all.length}`); };
const many = async (n: number, f: (i: number) => Promise<number>) => { const all: number[] = []; for (let i = 0; i < n; i++) all.push(await f(i)); return all; };
for (let i = 0; i < 600; i++) { try { await run("status", "--json"); break; } catch { await Bun.sleep(100); } }
try {
  await run("new", "--json", "-s", "w", "--", "/bin/cat");
  const pane = /"at":\s*"(@\d+)"/.exec(await new Response(Bun.spawn([phux, ...at, "ls", "--json", "w"], { env: plain, stdout: "pipe", stderr: "ignore" }).stdout).text())?.[1] ?? "@2";
  say("only asks (ls)", await many(30, () => run("ls")));
  say("rename", await many(40, (i) => run("rename", pane, "n" + i)));
  say("new session", await many(15, (i) => run("new", "--json", "-s", "s" + i, "--", "/bin/cat")));
  let on = true;
  const busy = (async () => { for (let i = 0; on; i++) await run("rename", pane, "b" + i); })();
  say("send-keys while another renames", await many(30, () => run("send-keys", pane, "x")));
  say("ls while another renames", await many(30, () => run("ls")));
  on = false; await busy;
} finally { server.kill(); await server.exited; rmSync(home, { recursive: true, force: true }); }
