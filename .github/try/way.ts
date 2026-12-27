// The way of each letter next to a flood, between the hand-overs, for one phux while two others do the same.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { measure, SCENES, parseSide } from "./echo.ts";
const [which = "", ...sides] = process.argv.slice(2);
const scene = SCENES.find((s) => s.name === "another pane floods")!;
const pids = (): { server: number; client: number } | undefined => {
  let server = 0, client = 0;
  for (const d of readdirSync("/proc")) if (/^\d+$/.test(d)) try {
    const cmd = readFileSync(`/proc/${d}/cmdline`, "utf8").split("\0");
    const under = (pid: number): number => Number(readFileSync(`/proc/${pid}/task/${pid}/children`, "utf8").split(" ")[0] ?? 0);
    if (cmd[0] !== which) continue;
    if (cmd.includes("server")) server = Number(d);
    if (cmd.includes("attach")) client = under(Number(d)) || Number(d);
  } catch {}
  return server && client ? { server, client } : undefined;
};
const typed: { at: number; letter: string; took: number }[] = [];
// Bun's clock against the one of the kernel, which is what bpftrace says.
const mono = (): number => Number(process.hrtime.bigint());
const who = new Map<unknown, number>();
(globalThis as { onLetter?: unknown }).onLetter = (one: unknown, letter: string, took: number) => {
  if (!who.has(one)) who.set(one, who.size);
  if (sides[who.get(one)!] === which) typed.push({ at: mono() - took * 1e6, letter, took });
};
let trace: Bun.Subprocess | undefined, log = "";
const wait = setInterval(() => {
  const at = pids(); if (!at || trace) return;
  const P = `(pid == ${at.server} || pid == ${at.client})`;
  const bt = `
tracepoint:syscalls:sys_enter_read /${P}/ { @f[tid] = args.fd; @p[tid] = (uint64)args.buf; }
tracepoint:syscalls:sys_enter_recvfrom /${P}/ { @f[tid] = args.fd; @p[tid] = (uint64)args.ubuf; }
tracepoint:syscalls:sys_exit_read,tracepoint:syscalls:sys_exit_recvfrom /${P} && args.ret > 0 && @p[tid]/ { printf("%llu %d %s r %d %d %r\\n", nsecs, pid, comm, @f[tid], args.ret, buf(@p[tid], args.ret < 24 ? args.ret : 24)); }
tracepoint:syscalls:sys_enter_write /${P}/ { printf("%llu %d %s w %d %d %r\\n", nsecs, pid, comm, args.fd, args.count, buf(args.buf, args.count < 24 ? args.count : 24)); }
tracepoint:syscalls:sys_enter_sendto /${P}/ { printf("%llu %d %s w %d %d %r\\n", nsecs, pid, comm, args.fd, args.len, buf(args.buff, args.len < 24 ? args.len : 24)); }
tracepoint:syscalls:sys_enter_writev /${P}/ { printf("%llu %d %s w %d -1 v\\n", nsecs, pid, comm, args.fd); }
tracepoint:syscalls:sys_enter_sendmsg /${P}/ { printf("%llu %d %s w %d -2 m\\n", nsecs, pid, comm, args.fd); }`;
  log = `${process.env["RUNNER_TEMP"]}/${which.split("/").at(-2)}`;
  writeFileSync(`${log}.pids`, JSON.stringify(at));
  trace = Bun.spawn(["sudo", "timeout", "60", "bpftrace", "-e", bt], { stdout: Bun.file(`${log}.trace`), stderr: Bun.file(`${log}.err`) });
}, 200);
const all = await measure(sides.map(parseSide), scene, 120, 6);
clearInterval(wait);
await trace?.exited;
writeFileSync(`${log}.typed`, JSON.stringify(typed));
all.forEach((m, i) => console.log(sides[i]!.split("/").at(-2), "p50", m.echo[m.echo.length >> 1]!.toFixed(2)));
