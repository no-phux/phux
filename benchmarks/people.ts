// What a person pays: builds in turn, each round on a server of its own. bun people.ts ROUNDS NAME=PHUX...
import { mkdtempSync, mkdirSync, writeFileSync, existsSync, rmSync, readdirSync, statSync } from "node:fs";
const [rounds, ...builds] = process.argv.slice(2);
const at = new Map<string, number[]>();
const row = (name: string, what: string, v: number) => { const k = `${what} ${name}`; at.set(k, [...(at.get(k) ?? []), v]); };
const mid = (v: number[]) => v.toSorted((a, b) => a - b)[Math.floor(v.length / 2)]!;
const lines = Array.from({ length: 50000 }, (_, i) => `line ${String(i).padStart(6, "0")} of the log, ok\n`).join("");
for (let r = 0; r < Number(rounds); r++) for (const each of r % 2 ? builds.toReversed() : builds) {
  const [name, phux] = each.split("=") as [string, string];
  const home = mkdtempSync("/tmp/ab.");
  mkdirSync(`${home}/.config/phux`, { recursive: true }); mkdirSync(`${home}/run`, { mode: 0o700 }); mkdirSync(`${home}/tmp`);
  writeFileSync(`${home}/.config/phux/config.toml`, "[defaults]\nhistory-bytes = 200000000\n"); writeFileSync(`${home}/fifty`, lines);
  const env = { PATH: "/usr/bin:/bin", HOME: home, XDG_CONFIG_HOME: `${home}/.config`, XDG_RUNTIME_DIR: `${home}/run`, TMPDIR: `${home}/tmp`, SHELL: "/bin/bash", TERM: "xterm-256color", LANG: "en_US.UTF-8", PHUX_SOCKET: `${home}/s.sock` };
  const run = (...a: string[]) => { const t = performance.now(); const p = Bun.spawnSync([phux, ...a], { env, stdin: "ignore", stdout: "pipe", stderr: "pipe" }); const ms = performance.now() - t; if (p.exitCode !== 0) throw new Error(`${name} ${a.join(" ")}: ${p.stderr}`); return { ms, out: p.stdout.toString() }; };
  const times = (n: number, ...a: string[]) => mid(Array.from({ length: n }, () => run(...a).ms));
  row(name, "size_MB", statSync(phux).size / 1e6);
  run("--version"); row(name, "start_ms", times(40, "--version"));
  const server = Bun.spawn([phux, "server", "--session", "seed"], { env, stdin: "ignore", stdout: "ignore", stderr: "ignore" });
  try {
    for (let i = 0; i < 100 && !existsSync(`${home}/s.sock`); i++) await Bun.sleep(100);
    run("new", "-s", "hist", "--json", "--", "/bin/bash", "-c", `cat ${home}/fifty; touch ${home}/ready; exec cat`);
    while (!existsSync(`${home}/ready`)) await Bun.sleep(50);
    await Bun.sleep(1000);
    const got = run("snapshot", "--scrollback", "hist").out.split("\n").length;
    if (got < 50000) throw new Error(`${name}: ${got} lines`);
    row(name, "snapshot50k_ms", times(15, "snapshot", "--scrollback", "--json", "hist"));
    row(name, "attach50k_ms", times(15, "snapshot", "--rendered", "hist"));
    const cpu = () => { const t = Bun.spawnSync(["ps", "-o", "time=", "-p", String(server.pid)]).stdout.toString().trim().split(":").map(Number); return t.reduce((a, b) => a * 60 + b, 0); };
    const c = cpu(), t = performance.now();
    await Promise.all(Array.from({ length: 20 }, (_, i) => Bun.spawn([phux, "new", "-s", `p${i}`, "--json", "--", "/bin/bash", "-c", `for k in {1..12}; do cat ${home}/fifty; done; touch ${home}/d${i}; exec cat`], { env, stdin: "ignore", stdout: "ignore", stderr: "ignore" }).exited));
    while (readdirSync(home).filter((f) => /^d\d+$/.test(f)).length < 20) await Bun.sleep(20);
    row(name, "panes20_wall_ms", performance.now() - t); row(name, "panes20_cpu_s", cpu() - c);
  } finally { server.kill(); await server.exited; rmSync(home, { recursive: true, force: true }); }
}
for (const [k, v] of [...at].toSorted(([a], [b]) => (a < b ? -1 : 1))) console.log(k, "median", mid(v).toFixed(2), "|", v.map((x) => x.toFixed(1)).join(" "));
// Each round by itself: the second build against the first, in percent.
const [a, b] = builds.map((x) => x.split("=")[0]!);
for (const what of new Set([...at.keys()].map((k) => k.split(" ")[0]!))) {
  const x = at.get(`${what} ${a}`)!, y = at.get(`${what} ${b}`)!;
  const d = x.map((v, i) => (y[i]! / v - 1) * 100);
  console.log("pairs", what, "median", mid(d).toFixed(1) + "%", "slower in", d.filter((v) => v > 0).length, "of", d.length, "|", d.map((v) => v.toFixed(0)).join(" "));
}
