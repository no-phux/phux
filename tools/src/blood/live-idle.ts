// A client that has nothing to do hardly wakes, and still takes another size of its window at once.
import { readFileSync } from "node:fs";
import { Server } from "./live.ts";
import { clientCommand, comes } from "./outer.ts";
import { Glass } from "./soak.ts";

/** Longer than a client goes on looking around after something happened. */
const QUIET_MS = 8000;
const WATCH_S = 3;
/** The bar has a clock, which is looked at once a second. */
const MOST_WAKES = 2;

function wakes(pid: number): number {
  const status = readFileSync(`/proc/${pid}/status`, "utf8");
  return Number(/^voluntary_ctxt_switches:\s+(\d+)/m.exec(status)?.[1] ?? Number.NaN);
}

export async function idleCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  if (process.platform !== "linux") return;
  const server = new Server(phux);
  try {
    await server.start();
    server.run("new", "--json", "-s", "idle", "--", "/bin/sh", "-c", "echo ready; exec cat");
    const glass = new Glass(
      "blood",
      clientCommand("blood", client, server, "idle"),
      server.env,
      80,
      24,
    );
    try {
      if (!(await comes(() => glass.shows("ready")))) throw new Error("idle: never drew the pane");
      // The card of a first attach goes with a key.
      glass.type("\r");
      await Bun.sleep(QUIET_MS);
      const before = wakes(glass.pid);
      await Bun.sleep(WATCH_S * 1000);
      const each = (wakes(glass.pid) - before) / WATCH_S;
      if (!(each <= MOST_WAKES)) throw new Error(`idle: woke ${each.toFixed(1)} times a second`);
      say(`ok   idle: wakes ${each.toFixed(1)} times a second`);
      glass.forget();
      const from = performance.now();
      glass.resize(100, 30);
      if (!(await comes(() => glass.words().trim() !== "", 500)))
        throw new Error("idle: another size was not drawn in half a second");
      say(`ok   idle: another size is drawn after ${Math.round(performance.now() - from)} ms`);
    } finally {
      await glass.leave();
    }
  } finally {
    await server.close();
  }
}
