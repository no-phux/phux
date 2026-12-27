// The three stacks of a gate at once, on the cores this runs on: who uses how much, and how long a letter waits.
import { readdirSync, readFileSync } from "node:fs";
import { measure, SCENES, parseSide } from "./echo.ts";
const [letters = "100", ...sides] = process.argv.slice(2);
const scene = SCENES.find((s) => s.name === "another pane floods")!;
const seen = new Map<number, { what: string; first: number; last: number; wait0: number; wait: number; t0: number; t: number }>();
const mine = (): void => {
  const all = new Map<number, number>();
  for (const d of readdirSync("/proc")) if (/^\d+$/.test(d)) try {
    const s = readFileSync(`/proc/${d}/stat`, "utf8"); all.set(Number(d), Number(s.slice(s.lastIndexOf(")") + 2).split(" ")[1]));
  } catch {}
  for (const pid of all.keys()) {
    let up: number | undefined = pid; while (up && up !== process.pid) up = all.get(up);
    if (up !== process.pid || pid === process.pid) continue;
    try {
      for (const t of readdirSync(`/proc/${pid}/task`)) {
        const [run = 0, wait = 0] = readFileSync(`/proc/${pid}/task/${t}/schedstat`, "utf8").split(" ").map(Number);
        const cmd = readFileSync(`/proc/${pid}/cmdline`, "utf8").replaceAll("\0", " ").slice(0, 400);
        const side = sides.findIndex((x) => cmd.includes(x.split("=")[0]!));
        const what = `${side} ${readFileSync(`/proc/${pid}/task/${t}/comm`, "utf8").trim()} ${cmd.includes(" server") ? "server" : cmd.includes("attach") ? "attach" : cmd.slice(0, 20)}`;
        const now = performance.now(); const had = seen.get(Number(t));
        if (had) { had.last = run; had.wait = wait; had.t = now; } else seen.set(Number(t), { what, first: run, last: run, wait0: wait, wait, t0: now, t: now });
      }
    } catch {}
  }
};
const timer = setInterval(mine, 1000);
const all = await measure(sides.map(parseSide), scene, Number(letters), 1);
clearInterval(timer);
all.forEach((m, i) => { const at = (s: number) => m.echo[Math.floor(m.echo.length * s)]!.toFixed(2); console.log(i, "p10", at(.1), "p25", at(.25), "p50", at(.5), "p75", at(.75), "p90", at(.9)); });
const sum = new Map<string, number[]>();
for (const s of seen.values()) { const d = s.t - s.t0; if (d < 1500) continue; const cpu = (s.last - s.first) / 1e6 / d, w = (s.wait - s.wait0) / 1e6 / d; const had = sum.get(s.what) ?? [0, 0]; sum.set(s.what, [had[0]! + cpu, had[1]! + w]); }
for (const [k, [c, w]] of [...sum].filter(([, v]) => v[0]! > 0.01).sort()) console.log(k.padEnd(60), "cpu", c!.toFixed(2), "waits for a core", w!.toFixed(2));
