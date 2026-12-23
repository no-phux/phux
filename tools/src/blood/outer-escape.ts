// How far apart an Escape and the rest of its sequence may arrive before a client, a tmux, an editor
// or a shell takes them for two keys; and how long each holds back an Escape that is a key.
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Server } from "./live.ts";
import { Outer, type Kind } from "./outer-terminal.ts";
import { clientCommand, comes, inTmux, read, recorder } from "./outer.ts";

const GAPS = [0, 5, 8, 12, 15, 30, 45, 60, 90, 120, 150, 600];
const TIMES = 20;
const OLD: Kind = { kitty: false, sgr: true, delay: 0 };
const KITTY: Kind = { kitty: true, sgr: true, delay: 0 };
/** The same environment with a login over ssh in it, or with none. */
function reached(env: Record<string, string>, ssh: boolean): Record<string, string> {
  const { SSH_CONNECTION: _, SSH_TTY: __, ...rest } = env;
  return ssh ? { ...rest, SSH_CONNECTION: "192.0.2.1 50000 192.0.2.2 22" } : rest;
}

/** The pane asks for the kitty keyboard, where an Escape and an arrow cannot be taken for another. */
const NAMED = String.raw`\033[>1u`;

/** Writes `first`, and `rest` once `gap` ms are over; answers how long that really was. */
async function apart(outer: Outer, first: string, rest: string, gap: number): Promise<number> {
  outer.raw(Buffer.from(first));
  const from = performance.now();
  // A write leaves when this gives way, and a sleep of a whole gap is not exact enough.
  while (performance.now() - from < gap) await Bun.sleep(0);
  outer.raw(Buffer.from(rest));
  return performance.now() - from;
}

const middle = (all: number[]): number =>
  all.toSorted((a, b) => a - b)[Math.floor(all.length / 2)] ?? 0;

/** What one try with a gap came to: whether the arrow came whole. */
type Try = (gap: number) => Promise<{ readonly whole: boolean; readonly real: number }>;

async function gaps(
  name: string,
  once: Try,
  say: (line: string) => void,
  times = 5,
): Promise<void> {
  const out: string[] = [];
  for (const gap of GAPS) {
    let broken = 0;
    let most = 0;
    for (let n = 0; n < times; n += 1) {
      const { whole, real } = await once(gap);
      if (!whole) broken += 1;
      most = Math.max(most, real);
    }
    out.push(`${gap} ms ${broken}/${times}${most > gap + 2 ? ` (up to ${most.toFixed(0)})` : ""}`);
  }
  say(`${name}: broken at ${out.join(", ")}`);
}

/** Tries in a pane whose program writes down what it gets. */
async function recorded(
  name: string,
  outer: Outer,
  file: string,
  say: (line: string) => void,
  arrow = "\x1b[A",
): Promise<void> {
  if (!(await comes(() => outer.written.includes("ready")))) throw new Error(`${name}: no pane`);
  await Bun.sleep(500);
  await outer.send("\r");
  await Bun.sleep(200);
  await gaps(
    name,
    async (gap) => {
      const from = read(file).length;
      const real = await apart(outer, "\x1b", "[A", gap);
      await comes(() => read(file).length >= from + 3, 2000);
      await Bun.sleep(60);
      return { whole: read(file).subarray(from).toString("latin1") === arrow, real };
    },
    say,
    TIMES,
  );
  await gaps(
    `${name}, after "ESC ["`,
    async (gap) => {
      const from = read(file).length;
      const real = await apart(outer, "\x1b[", "A", gap);
      await comes(() => read(file).length >= from + 3, 2000);
      await Bun.sleep(60);
      return { whole: read(file).subarray(from).toString("latin1") === arrow, real };
    },
    say,
    TIMES,
  );
  const wait = async (key: string): Promise<number> => {
    const all: number[] = [];
    for (let n = 0; n < TIMES; n += 1) {
      const size = read(file).length;
      const from = performance.now();
      outer.raw(Buffer.from(key));
      while (read(file).length === size && performance.now() - from < 2000) await Bun.sleep(0);
      all.push(performance.now() - from);
      await Bun.sleep(60);
    }
    return middle(all);
  };
  const flags = outer.flags[outer.screen].at(-1) ?? 0;
  const letter = await wait("x");
  const escape = await wait(flags === 0 ? "\x1b" : "\x1b[27u");
  const up = await wait("\x1b[A");
  const times = [letter, up, escape].map((ms) => `${ms.toFixed(1)} ms`);
  say(`${name}: a letter takes ${times[0]}, an arrow ${times[1]}, Escape ${times[2]}`);
}

/** An editor in insert mode: a whole arrow goes up a line and goes on inserting. */
async function editor(
  name: string,
  command: string[],
  env: Record<string, string>,
  folder: string,
  say: (line: string) => void,
  kind = OLD,
): Promise<void> {
  const file = join(folder, "edited");
  writeFileSync(file, "");
  const outer = new Outer(command, env, kind);
  try {
    await Bun.sleep(1500);
    await gaps(
      name,
      async (gap) => {
        // Two empty lines, inserting on the second.
        await outer.send("\x1b");
        await Bun.sleep(700);
        await outer.send("\x1b");
        await Bun.sleep(700);
        await outer.send(":%d\rione\rtwo");
        await Bun.sleep(100);
        const real = await apart(outer, "\x1b", "[A", gap);
        await Bun.sleep(700);
        await outer.send("X");
        await Bun.sleep(50);
        await outer.send("\x1b");
        await Bun.sleep(700);
        rmSync(file, { force: true });
        await outer.send(`:w! ${file}\r`);
        await comes(() => read(file).length > 0, 3000);
        return { whole: read(file).toString() === "oneX\ntwo\n", real };
      },
      say,
    );
  } finally {
    outer.close();
  }
}

/** A shell: a whole arrow brings back the command before. */
async function shell(
  name: string,
  setup: string,
  server: Server,
  say: (line: string) => void,
): Promise<void> {
  const file = join(server.dir, "said");
  const outer = new Outer(["bash", "--norc", "--noprofile", "-i"], server.env, OLD);
  try {
    await Bun.sleep(400);
    await outer.send(`${setup}\r`);
    await Bun.sleep(100);
    await gaps(
      name,
      async (gap) => {
        await outer.send(`\x03`);
        await Bun.sleep(50);
        writeFileSync(file, "");
        await outer.send(`echo hit >>'${file}'\r`);
        await comes(() => read(file).length > 0, 2000);
        const before = read(file).length;
        const real = await apart(outer, "\x1b", "[A", gap);
        await Bun.sleep(700);
        await outer.send("\r");
        const whole = await comes(() => read(file).length > before, 300);
        return { whole, real };
      },
      say,
    );
  } finally {
    outer.close();
  }
}

/** Every measurement, one after another: a second program at work would be measured too. */
export async function escapeGaps(
  clients: { readonly rust: string; readonly blood: string },
  only: readonly string[],
  say: (line: string) => void,
): Promise<void> {
  const server = new Server(clients.rust);
  const wanted = (name: string): boolean =>
    only.length === 0 || only.some((part) => name.includes(part));
  let n = 0;
  try {
    await server.start();
    for (const [name, path] of Object.entries(clients)) {
      for (const [terminal, kind, ssh] of [
        ["an old terminal", OLD, false],
        ["an old terminal over ssh", OLD, true],
        ["a kitty terminal", KITTY, false],
        ["a kitty terminal over ssh", KITTY, true],
      ] as const) {
        const what = `${name} in ${terminal}`;
        if (!wanted(what)) continue;
        n += 1;
        const file = join(server.dir, `${n}.got`);
        server.run("new", "--json", "-s", `e${n}`, "--", ...recorder(file, NAMED));
        const command = clientCommand(name, path, server, `e${n}`);
        const outer = new Outer(command, reached(server.env, ssh), kind);
        try {
          await recorded(what, outer, file, say);
        } finally {
          outer.close();
          server.run("kill", "--yes", `e${n}`);
        }
      }
      const what = `nvim in ${name} in an old terminal over ssh`;
      if (!wanted(what)) continue;
      server.run("new", "--json", "-s", `v${name}`, "--", "nvim", "--clean", "-n");
      await editor(
        what,
        clientCommand(name, path, server, `v${name}`),
        reached(server.env, true),
        server.dir,
        say,
      );
    }
    if (wanted("tmux, escape-time 10")) {
      const file = join(server.dir, "tmux.got");
      const outer = new Outer(
        inTmux(recorder(file, String.raw`\033[?1h`), server.dir, "gap"),
        server.env,
        OLD,
      );
      try {
        // With application keys on, tmux writes an arrow it knew another way than it came.
        await recorded("tmux, escape-time 10", outer, file, say, "\x1bOA");
      } finally {
        outer.close();
        Bun.spawnSync(["tmux", "-S", join(server.dir, "gap.tmux"), "kill-server"]);
      }
    }
    if (wanted("nvim alone")) {
      await editor("nvim alone", ["nvim", "--clean", "-n"], server.env, server.dir, say);
    }
    if (wanted("bash, emacs keys")) await shell("bash, emacs keys", "set -o emacs", server, say);
    if (wanted("bash, vi keys")) await shell("bash, vi keys", "set -o vi", server, say);
  } finally {
    await server.close();
  }
}
