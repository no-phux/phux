// What each way of leaving makes of the outer terminal: its modes, its settings, and what is left
// for the shell to read.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Server } from "./live.ts";
import { clientCommand, comes, shown, WAYS, type Way } from "./outer.ts";
import { Outer } from "./outer-terminal.ts";

/** Turns on in the pane whatever a client may hand on to the terminal it is in. */
export const LOUD = String.raw`\033]2;loud\007\033]12;#ff0000\007\033[3 q\033[?1003h\033[?1006h\033[?2004h\033[?1004h\033[>5u`;

/** Runs a client and then writes down how it left things, as the shell it returns to finds them. */
const SHELL = `
dir=$1; shift
stty -g >$dir/before
"$@" 2>$dir/said
echo $? >$dir/status
stty -g >$dir/after
stty raw -echo min 0 time 6
cat >$dir/typed
echo done >$dir/end
`;

type Leave = (outer: Outer, server: Server, pid: () => number) => Promise<void>;

const signal =
  (name: NodeJS.Signals): Leave =>
  async (_, __, pid) => {
    process.kill(pid(), name);
  };

const LEAVES: Record<string, Leave> = {
  detach: async (outer) => {
    await outer.send("\x01");
    await Bun.sleep(60);
    await outer.send("d");
  },
  "detach at once": async (outer) => outer.send("\x01d"),
  "the program ends": async (_, server) => {
    server.run("kill", "--yes", "loud");
  },
  "the server stops": async (_, server) => server.stop(),
  "the server is killed": async (_, server) => server.stop("SIGKILL"),
  SIGTERM: signal("SIGTERM"),
  SIGHUP: signal("SIGHUP"),
  SIGINT: signal("SIGINT"),
  "a crash": signal("SIGSEGV"),
  "an abort": signal("SIGABRT"),
};

const text = (file: string): string => (existsSync(file) ? readFileSync(file, "latin1") : "");

/** The process the shell runs now. */
function childOf(pid: number): number {
  return Number(readFileSync(`/proc/${pid}/task/${pid}/children`, "utf8").trim().split(" ")[0]);
}

async function leaving(
  name: string,
  path: string,
  phux: string,
  way: Way,
  leave: Leave,
  early: boolean,
): Promise<string> {
  const server = new Server(phux);
  try {
    await server.start();
    server.run("new", "--json", "-s", "loud", "--", "/bin/sh", "-c", `printf '${LOUD}ready'; cat`);
    const script = join(server.dir, "shell");
    writeFileSync(script, SHELL);
    const command = ["/bin/sh", script, server.dir, ...clientCommand(name, path, server, "loud")];
    const outer = new Outer(command, server.env, way.kind);
    try {
      const there = (): boolean => outer.written.includes(early ? "\x1b[?1049h" : "ready");
      if (!(await comes(there))) return "never came up";
      if (!early) await Bun.sleep(400 + 2 * way.kind.delay);
      // The card of a first attach hides the cursor until a key.
      if (!early) await outer.send("\r");
      if (!early) await Bun.sleep(300 + 2 * way.kind.delay);
      const on = `${[...outer.modes].toSorted((a, b) => a - b).join(",")} ${outer.cursorColour} ${outer.cursorShape}`;
      const began = performance.now();
      await leave(outer, server, () => childOf(outer.pid));
      if (!(await comes(() => existsSync(join(server.dir, "end")), 30_000))) return "never left";
      const took = Math.round((performance.now() - began) / 1000);
      await Bun.sleep(100 + way.kind.delay);
      const same = text(join(server.dir, "before")) === text(join(server.dir, "after"));
      return [
        outer.changed().join("; ") || "as before",
        same ? "same settings" : "OTHER SETTINGS",
        `left to read ${shown(Buffer.from(text(join(server.dir, "typed")), "latin1"))}`,
        `status ${text(join(server.dir, "status")).trim()}`,
        `${took} s`,
        `said ${JSON.stringify(text(join(server.dir, "said")).trim())}`,
        `had ${on}`,
      ].join(" | ");
    } finally {
      outer.close();
    }
  } finally {
    await server.close();
  }
}

/** Every way to leave, for both clients. Answers how often Blood left a trace. */
export async function exitCheck(
  clients: { readonly rust: string; readonly blood: string },
  say: (line: string) => void,
): Promise<number> {
  let traces = 0;
  const each = ["kitty", "xterm", "slow"].flatMap((wayName) =>
    [false, true].map(async (early) => {
      const way = WAYS[wayName];
      if (way === undefined) return;
      for (const [leaveName, leave] of Object.entries(LEAVES)) {
        // Too early there is no session yet to leave.
        if (early && /detach|program/.test(leaveName)) continue;
        const what = `${wayName} · ${leaveName}${early ? " · early" : ""}`;
        for (const [name, path] of Object.entries(clients)) {
          const how = await leaving(name, path, clients.rust, way, leave, early);
          // Nothing is left that could wait for an answer after a crash.
          const answers =
            leaveName === "a crash" || leaveName === "an abort" ? "" : ' | left to read ""';
          const clean = how.startsWith(`as before | same settings${answers}`);
          if (!clean && name === "blood") traces += 1;
          say(`${clean ? "clean" : "TRACE"} ${what} · ${name}: ${how}`);
        }
      }
    }),
  );
  await Promise.all(each);
  return traces;
}
