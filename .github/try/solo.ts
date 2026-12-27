import { measure, SCENES, parseSide } from "./echo.ts";
import { capture } from "../../tools/src/lib/process.ts";
const [letters = "150", ...sides] = process.argv.slice(2);
const scene = SCENES.find((s) => s.name === "another pane floods")!;
const queues: number[] = [];
const timer = setInterval(async () => {
  const p = Bun.spawn(["ss", "-xpnH"], { stdout: "pipe", stderr: "ignore" });
  const text = await new Response(p.stdout).text();
  for (const line of text.split("\n")) {
    const c = line.trim().split(/\s+/);
    if (line.includes("/bphux-") || line.includes("bphux")) queues.push(Number(c[2]) + Number(c[3]));
  }
}, 50);
for (const side of sides) {
  queues.length = 0;
  const [m] = await measure([parseSide(side)], scene, Number(letters), 2);
  const at = (s: number) => m!.echo[Math.floor(m!.echo.length * s)]!.toFixed(2);
  queues.sort((a, b) => a - b);
  const big = queues.slice(-Math.ceil(queues.length / 4));
  console.log(side.split("/").slice(-2).join("/"), "p10", at(0.1), "p50", at(0.5), "p90", at(0.9), "| frames/s", m!.frames.toFixed(0), "client cpu", m!.busy.toFixed(2), "| queue p50 of the busiest quarter", big[big.length >> 1], "max", queues.at(-1), "n", queues.length);
}
clearInterval(timer);
