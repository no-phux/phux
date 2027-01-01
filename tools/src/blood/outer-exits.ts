// What each way of leaving makes of the outer terminal: its modes, its settings, and what is left
// for the shell to read.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Server } from "./live.ts";
import { clientCommand, comes, Outer, type Kind } from "./outer.ts";

const KINDS: Record<string, Kind> = {
  kitty: { kitty: true, delay: 0 },
  xterm: { kitty: false, delay: 0 },
  slow: { kitty: true, delay: 150 },
};

/** Turns on in the pane whatever a client may hand on to the terminal it is in. */
const LOUD = String.raw`\033]2;loud\007\033]12;#ff0000\007\033[3 q\033[?1003h\033[?1006h\033[?2004h\033[?1004h\033[>5u`;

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
  client: string,
  phux: string,
  kind: Kind,
  leave: Leave,
  early: boolean,
): Promise<string> {
  const server = new Server(phux);
  try {
    await server.start();
    server.run("new", "--json", "-s", "loud", "--", "/bin/sh", "-c", `printf '${LOUD}ready'; cat`);
    const script = join(server.dir, "shell");
    writeFileSync(script, SHELL);
    const command = ["/bin/sh", script, server.dir, ...clientCommand(client, server, "loud")];
    const outer = new Outer(command, server.env, kind);
    try {
      const there = (): boolean => outer.written.includes(early ? "\x1b[?1049h" : "ready");
      if (!(await comes(there))) return "never came up";
      if (!early) await Bun.sleep(400 + 2 * kind.delay);
      // The card of a first attach hides the cursor until a key.
      if (!early) await outer.send("\r");
      if (!early) await Bun.sleep(300 + 2 * kind.delay);
      const on = `${[...outer.modes].toSorted((a, b) => a - b).join(",")} ${outer.cursorColour} ${outer.cursorShape}`;
      const began = performance.now();
      await leave(outer, server, () => childOf(outer.pid));
      if (!(await comes(() => existsSync(join(server.dir, "end")), 30_000))) return "never left";
      const took = Math.round((performance.now() - began) / 1000);
      await Bun.sleep(100 + kind.delay);
      const same = text(join(server.dir, "before")) === text(join(server.dir, "after"));
      return [
        outer.changed().join("; ") || "as before",
        same ? "same settings" : "OTHER SETTINGS",
        `left to read ${JSON.stringify(text(join(server.dir, "typed")))}`,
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

/** Every way to leave, in every kind of terminal. Answers how often the client left a trace. */
export async function exitCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<number> {
  let traces = 0;
  const each = Object.entries(KINDS).flatMap(([kindName, kind]) =>
    [false, true].map(async (early) => {
      for (const [leaveName, leave] of Object.entries(LEAVES)) {
        // Too early there is no session yet to leave.
        if (early && /detach|program/.test(leaveName)) continue;
        const how = await leaving(client, phux, kind, leave, early);
        // Nothing is left that could wait for an answer after a crash.
        const crashed = leaveName === "a crash" || leaveName === "an abort";
        const answers = crashed ? "" : ' | left to read ""';
        const clean = how.startsWith(`as before | same settings${answers}`);
        if (!clean) traces += 1;
        const what = `${kindName} · ${leaveName}${early ? " · early" : ""}`;
        say(`${clean ? "clean" : "TRACE"} ${what}: ${how}`);
      }
    }),
  );
  await Promise.all(each);
  return traces;
}
