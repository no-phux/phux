// Where a letter waits next to a flood: the way of each through one phux, while others do the same beside it.
import { readdirSync, readFileSync } from "node:fs";
import { measure, SCENES, parseSide } from "./echo.ts";
const [which = "", ...sides] = process.argv.slice(2);
const scene = SCENES.find((s) => s.name === (process.env["SCENE"] ?? "another pane floods"))!;
const read = (p: string): string => { try { return readFileSync(p, "utf8"); } catch { return ""; } };
const kids = (pid: number): number[] => readdirSync(`/proc/${pid}/task`).flatMap((t) => read(`/proc/${pid}/task/${t}/children`).split(" ").filter(Boolean).map(Number));
const find = (): [number, number, number] | undefined => {
  let server = 0, client = 0, shell = 0;
  for (const d of readdirSync("/proc")) if (/^\d+$/.test(d)) try {
    const cmd = read(`/proc/${d}/cmdline`).split("\0"); if (cmd[0] !== which) continue;
    if (cmd.includes("server")) server = Number(d);
    if (cmd.includes("attach")) client = kids(Number(d)).find((k) => read(`/proc/${k}/cmdline`).includes("blood-ui/")) ?? (which.includes("/v1") ? Number(d) : 0);
  } catch {}
  if (server) shell = kids(server).find((k) => read(`/proc/${k}/cmdline`).includes("--norc")) ?? 0;
  return server && client && shell ? [server, client, shell] : undefined;
};
const bt = ([S, C, B]: readonly number[]): string => `
BEGIN { @a = (uint64)0; }
tracepoint:syscalls:sys_enter_write /comm == "bun" && args.count == 2/ { @a = nsecs; }
tracepoint:syscalls:sys_enter_read /pid == ${S} || pid == ${C} || pid == ${B}/ { @p[tid] = (uint64)args.buf; }
tracepoint:syscalls:sys_enter_recvfrom /pid == ${S} || pid == ${C}/ { @p[tid] = (uint64)args.ubuf; }
tracepoint:syscalls:sys_exit_read,tracepoint:syscalls:sys_exit_recvfrom /@p[tid] && args.ret > 0/ {
  $c = *(uint8*)uptr(@p[tid]); $n = args.ret; $r = strncmp(comm, "phux-pty", 8) == 0;
  if (pid == ${C} && $c == 0xc3 && $n <= 4) {
    printf("L %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %d\\n", @a0, @t1, @t2, @t3, @t4, @t5, @t6, @t7, @t8, @t9, @t10, @n8);
    @a0 = @a; @t1 = nsecs; @t2 = (uint64)0; @t3 = (uint64)0; @t4 = (uint64)0; @t5 = (uint64)0; @t6 = (uint64)0; @t7 = (uint64)0; @t8 = (uint64)0; @t9 = (uint64)0; @t10 = (uint64)0; @n8 = (uint64)0;
  } else if (pid == ${S} && !$r && @t2 && !@t3 && $n > 8 && $n < 200) { @t3 = nsecs; }
  else if (pid == ${B} && $c == 0xc3 && !@t5) { @t5 = nsecs; }
  else if (pid == ${S} && $r && $c == 0xc3 && @t5 && !@t7) { @t7 = nsecs; }
  else if (pid == ${C} && @t8 && !@t9 && $n > 20) { @t9 = nsecs; }
}
tracepoint:syscalls:sys_enter_write /pid == ${S} || pid == ${C} || pid == ${B}/ {
  $c = *(uint8*)uptr(args.buf); $r = strncmp(comm, "phux-pty", 8) == 0;
  if (pid == ${C} && @t1 && !@t2 && args.count > 8 && args.count < 200 && $c != 0x1b) { @t2 = nsecs; }
  else if (pid == ${C} && @t9 && !@t10 && $c == 0x1b && args.count > 20) { @t10 = nsecs; }
  else if (pid == ${S} && $c == 0xc3 && args.count == 2 && !@t4) { @t4 = nsecs; if (!@t3) { @t3 = nsecs; } }
  else if (pid == ${B} && $c == 0xc3 && !@t6) { @t6 = nsecs; }
  else if (pid == ${S} && !$r && @t7 && args.count > 20) { if (!@t8) { @t8 = nsecs; @n8 = (uint64)args.count; } }
}
tracepoint:syscalls:sys_enter_sendto,tracepoint:syscalls:sys_enter_sendmsg,tracepoint:syscalls:sys_enter_writev /pid == ${S} || pid == ${C}/ {
  if (pid == ${C} && @t1 && !@t2) { @t2 = nsecs; }
  if (pid == ${S} && @t7 && !@t8 && strncmp(comm, "phux-pty", 8) != 0) { @t8 = nsecs; }
}
END { printf("L %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %llu %d\\n", @a0, @t1, @t2, @t3, @t4, @t5, @t6, @t7, @t8, @t9, @t10, @n8); clear(@p); }`;
const took: number[] = []; const who = new Map<unknown, number>();
(globalThis as { onLetter?: unknown }).onLetter = (one: unknown, _: string, ms: number) => { if (!who.has(one)) who.set(one, who.size); if (sides[who.get(one)!] === which) took.push(ms); };
let trace: Bun.Subprocess<"ignore", "pipe", "pipe"> | undefined;
const wait = setInterval(() => { const at = find(); if (!at || trace) return; trace = Bun.spawn(["sudo", "timeout", "-s", "INT", process.env["FOR"] ?? "75", "bpftrace", "-e", bt(at)], { stdout: "pipe", stderr: "pipe" }); }, 200);
const all = await measure(sides.map(parseSide), scene, Number(process.env["LETTERS"] ?? 200), 8);
clearInterval(wait);
const said = trace ? await new Response(trace.stdout).text() : ""; if (!said.includes("L ")) console.log(trace ? await new Response(trace.stderr).text() : "no trace");
const rows = said.split("\n").filter((l) => l.startsWith("L ")).map((l) => l.split(" ").slice(1).map(Number)).filter((r) => r[1]! > 0);
const names = ["terminal reads it", "client sends it", "server has it", "server writes to pty", "shell has it", "shell writes it", "server's reader has it", "server sends", "client has it", "client draws", "seen"];
console.log(which.split("/").at(-2), "rows", rows.length, "letters", took.length);
const steps: number[][] = names.map(() => []);
rows.forEach((r, i) => { const t = [...r.slice(0, 11), rows.length === took.length ? r[0]! + took[i]! * 1e6 : 0]; for (let k = 0; k < 11; k++) if (t[k]! > 0 && t[k + 1]! >= t[k]!) steps[k]!.push((t[k + 1]! - t[k]!) / 1e6); });
const q = (v: number[], s: number): string => ([...v].sort((a, b) => a - b)[Math.floor(v.length * s)] ?? Number.NaN).toFixed(2);
names.forEach((n, k) => console.log(n.padEnd(24), "p50", q(steps[k]!, .5), "p75", q(steps[k]!, .75), "p90", q(steps[k]!, .9), "mean", (steps[k]!.reduce((a, b) => a + b, 0) / steps[k]!.length).toFixed(2), "n", steps[k]!.length));
all.forEach((m, i) => console.log(i, "p50", q(m.echo, .5), "p90", q(m.echo, .9)));
