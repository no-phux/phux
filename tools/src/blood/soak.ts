// Both clients attached for hours to the same work on one server: what they hold and what they cost,
// every minute. Growth is judged by the slope, since a client that fills its history grows and stops.
import { appendFileSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Server } from "./live.ts";
import { clientCommand, comes } from "./outer.ts";

const SIZES = [
  [160, 48],
  [100, 30],
  [201, 60],
  [80, 24],
] as const;
const CONFIG = `[defaults]
shell = "/bin/sh"
[keybindings.global]
"F2" = { action = "popup", command = "seq 1 400; sleep 1" }
`;
const F2 = "\x1bOQ";
/** Letters that no number and no escape sequence has. */
export const LETTERS = Array.from("éøßñçåüþðæ");
/** Clock ticks a second, as `/proc/PID/stat` counts processor time. */
const TICKS = 100;
/** How long the panes are silent in each minute, for what a client costs that has nothing to do. */
const QUIET_MS = 10_000;

/** What a client answers a terminal with, and no more of what it draws than the end. */
export class Glass {
  readonly #child: Bun.Subprocess;
  #tail = "";
  exited = false;

  constructor(
    readonly name: string,
    command: string[],
    env: Record<string, string>,
    cols: number,
    rows: number,
  ) {
    this.#child = Bun.spawn(["nice", "-n", "10", ...command], {
      env: { ...env, TERM: "xterm-256color", COLORTERM: "truecolor" },
      terminal: {
        cols,
        rows,
        data: (_, bytes) => {
          this.#take(Buffer.from(bytes).toString("utf8"));
        },
      },
      onExit: () => {
        this.exited = true;
      },
    });
  }

  #take(text: string): void {
    if (text.includes("\x1b[?u")) this.type("\x1b[?5u");
    if (text.includes("\x1bP$q q")) this.type("\x1bP1$r2 q\x1b\\");
    if (text.includes("]10;?")) this.type("\x1b]10;rgb:ffff/ffff/ffff\x1b\\");
    if (text.includes("]11;?")) this.type("\x1b]11;rgb:0000/0000/0000\x1b\\");
    if (text.includes("\x1b[5n")) this.type("\x1b[0n");
    this.#tail = (this.#tail + text).slice(-200_000);
  }

  get pid(): number {
    return this.#child.pid;
  }

  type(text: string): void {
    this.#child.terminal?.write(text);
  }

  resize(cols: number, rows: number): void {
    this.#child.terminal?.resize(cols, rows);
  }

  /** Whether it drew `text` since `forget`. */
  shows(text: string): boolean {
    return this.#tail.includes(text);
  }

  forget(): void {
    this.#tail = "";
  }

  /** Milliseconds until a typed letter is drawn, or nothing when it is not in two seconds. */
  async echo(letter: string): Promise<number | undefined> {
    this.#tail = "";
    const from = performance.now();
    this.type(letter);
    while (performance.now() - from < 2000) {
      if (this.#tail.includes(letter)) return performance.now() - from;
      await Bun.sleep(0);
    }
    return undefined;
  }

  /** The end of what it drew, without the control sequences. */
  words(): string {
    const plain = this.#tail.replace(
      // oxlint-disable-next-line no-control-regex -- it is control sequences that are left out
      /\x1b(?:\[[<-?]?[\d:;]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|.)/g,
      " ",
    );
    return plain.replace(/\s+/g, " ").slice(-900);
  }

  async leave(): Promise<boolean> {
    this.type("\x01d");
    const left = await comes(() => this.exited, 5000);
    if (!left) this.#child.kill("SIGKILL");
    await this.#child.exited;
    this.#child.terminal?.close();
    return left;
  }
}

interface Sample {
  readonly rss: number;
  /** What only this process holds, in KiB, swapped out or not: the growth that counts. */
  readonly own: number;
  readonly files: number;
  readonly threads: number;
  readonly spent: number;
}

export function sample(pid: number): Sample {
  const rollup = readFileSync(`/proc/${pid}/smaps_rollup`, "utf8");
  const of = (name: string): number =>
    Number(new RegExp(`^${name}:\\s+(\\d+)`, "m").exec(rollup)?.[1] ?? Number.NaN);
  const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  return {
    rss: of("Rss"),
    own: of("Private_Dirty") + of("Swap"),
    files: readdirSync(`/proc/${pid}/fd`).length,
    threads: Number(fields[17]),
    spent: (Number(fields[11]) + Number(fields[12])) / TICKS,
  };
}

/** The steepness of the straight line through `points`, by least squares. */
export function slope(points: readonly (readonly [number, number])[]): number {
  const n = points.length;
  const mx = points.reduce((sum, [x]) => sum + x, 0) / n;
  const my = points.reduce((sum, [, y]) => sum + y, 0) / n;
  const over = points.reduce((sum, [x, y]) => sum + (x - mx) * (y - my), 0);
  return over / points.reduce((sum, [x]) => sum + (x - mx) ** 2, 0);
}

export interface Row {
  readonly hours: number;
  readonly client: string;
  /** How often this client had to be started, so that one that ended is not taken for one that grew. */
  readonly life: number;
  readonly own: number;
  readonly rss: number;
  readonly files: number;
  readonly threads: number;
  /** Processor share while the panes are silent, and over the whole minute before. */
  readonly idle: number;
  readonly busy: number;
  readonly echo: number;
  readonly lost: number;
}

/** The work: a pane to type into, a steady one, one with bursts, and a tab with colours. All but
 * the first begin with more lines than anybody keeps, and are silent while `quiet` exists. */
function work(server: Server, session: string, quiet: string): void {
  const pane = (loop: string): string[] => [
    "/bin/sh",
    "-c",
    `seq 1 60000; while :; do if [ -e '${quiet}' ]; then sleep .1; else ${loop}; fi; done`,
  ];
  // A server that was killed keeps its sessions, without a pane in them.
  if (server.run("ls", "-q").split("\n").includes(session)) {
    server.run("spawn", "--json", "--session", session, "--", "/bin/cat");
  } else server.run("new", "--json", "-s", session, "--", "/bin/cat");
  const first = server.panes(session)[0] ?? "";
  const spawn = (where: string[], loop: string): void => {
    server.run("spawn", "--json", "--target", first, ...where, "--", ...pane(loop));
  };
  spawn(["--split", "vertical"], "date +%N; sleep .05");
  spawn(["--split", "horizontal"], "seq 1 20000; sleep 7");
  const colours = String.raw`printf '\033[3%dm漢字 é %s\033[0m\n' $(($$ % 7)) "$(date +%N)"; sleep .1`;
  server.run("spawn", "--json", "--session", session, "--", ...pane(colours));
}

export interface Plan {
  readonly minutes: number;
  /** The server is killed and started again after every so many minutes. */
  readonly restart: number;
  readonly file: string;
}

export async function soak(
  clients: Record<string, string>,
  phux: string,
  plan: Plan,
  say: (line: string) => void,
): Promise<Row[]> {
  const server = new Server(phux);
  writeFileSync(join(server.env["XDG_CONFIG_HOME"] ?? "", "phux/config.toml"), CONFIG);
  const quiet = join(server.dir, "quiet");
  const rows: Row[] = [];
  const names = Object.keys(clients);
  const start = (name: string, cols: number, rowCount: number): Glass =>
    new Glass(
      name,
      clientCommand(name, clients[name] ?? "", server, name),
      server.env,
      cols,
      rowCount,
    );
  const all = new Map<string, { glass: Glass; life: number; before: Sample; at: number }>();
  const attach = async (name: string, life: number): Promise<void> => {
    const glass = start(name, ...SIZES[0]);
    await Bun.sleep(3000);
    // The card of a first attach goes with a key.
    glass.type("\r");
    all.set(name, { glass, life, before: sample(glass.pid), at: performance.now() });
  };
  const everywhere = async (act: (glass: Glass) => void, then: number): Promise<void> => {
    for (const { glass } of all.values()) if (!glass.exited) act(glass);
    await Bun.sleep(then);
  };
  const began = performance.now();
  try {
    await server.start();
    for (const name of names) work(server, name, quiet);
    for (const name of names) await attach(name, 1);
    for (let minute = 0; minute < plan.minutes; minute++) {
      const until = began + (minute + 1) * 60_000;
      // A tab made and closed, popups, and other sizes, while the panes are busy.
      await everywhere((glass) => glass.type("\x01c"), 1500);
      await everywhere((glass) => glass.type("seq 1 3000\r"), 1500);
      await everywhere((glass) => glass.type("\x01p"), 1000);
      await everywhere((glass) => glass.type("\x01n"), 1000);
      await everywhere((glass) => glass.type("exit\r"), 1500);
      await everywhere((glass) => glass.type(F2), 3000);
      for (const [cols, count] of [...SIZES.slice(1), SIZES[0]])
        await everywhere((glass) => {
          glass.resize(cols, count);
        }, 700);
      for (const name of names) {
        const visitor = start(name, 120, 40);
        await Bun.sleep(1500);
        if (!(await visitor.leave())) say(`minute ${minute} · a second ${name} did not detach`);
      }
      if (minute % plan.restart === plan.restart - 1) {
        await server.stop("SIGKILL");
        await Bun.sleep(1000);
        await server.start();
        await Bun.sleep(12_000);
        say(`minute ${minute} · the server was killed and started`);
        for (const name of names) if (server.panes(name).length === 0) work(server, name, quiet);
        await Bun.sleep(3000);
      }
      for (const [name, one] of all) {
        if (!one.glass.exited) continue;
        say(`minute ${minute} · ${name} had ended and is started again`);
        await attach(name, one.life + 1);
      }
      // Now nobody has anything to do.
      writeFileSync(quiet, "");
      await Bun.sleep(2500);
      const from = [...all.values()].map((one) => sample(one.glass.pid).spent);
      await Bun.sleep(QUIET_MS);
      for (const [i, [name, one]] of [...all].entries()) {
        const now = sample(one.glass.pid);
        const idle = ((now.spent - (from[i] ?? 0)) * 1000) / QUIET_MS;
        const at = performance.now();
        const busy = ((now.spent - one.before.spent) * 1000) / (at - one.at);
        one.before = now;
        one.at = at;
        // The first pane is the one at the top left of the first tab.
        one.glass.type("\x010");
        await Bun.sleep(300);
        one.glass.type("\x1b[<0;30;6M\x1b[<0;30;6m");
        await Bun.sleep(300);
        const echo: number[] = [];
        let lost = 0;
        for (let k = 0; k < 20; k++) {
          const took = await one.glass.echo(LETTERS[k % LETTERS.length] ?? "é");
          if (took === undefined) lost += 1;
          else echo.push(took);
          await Bun.sleep(30 + ((k * 7) % 23));
        }
        one.glass.type("\r");
        if (echo.length === 0)
          say(`minute ${minute} · ${name} drew no letter but: ${one.glass.words()}`);
        const row = {
          hours: (at - began) / 3_600_000,
          client: name,
          life: one.life,
          own: now.own,
          rss: now.rss,
          files: now.files,
          threads: now.threads,
          idle,
          busy,
          echo: echo.toSorted((a, b) => a - b)[echo.length >> 1] ?? Number.NaN,
          lost,
        };
        rows.push(row);
        appendFileSync(plan.file, `${JSON.stringify(row)}\n`);
      }
      rmSync(quiet, { force: true });
      await Bun.sleep(Math.max(0, until - performance.now()));
    }
  } finally {
    for (const { glass } of all.values()) await glass.leave();
    await server.close();
  }
  return rows;
}

/** Each half hour of each client in a line, and what grew in an hour over the last half. */
export function report(rows: readonly Row[]): string[] {
  const out: string[] = [];
  const mean = (of: readonly Row[], what: (row: Row) => number): number =>
    of.reduce((sum, row) => sum + what(row), 0) / of.length;
  for (const client of new Set(rows.map((row) => row.client))) {
    const mine = rows.filter((row) => row.client === client);
    for (let half = 0; half * 0.5 < (mine.at(-1)?.hours ?? 0); half++) {
      const part = mine.filter((row) => Math.floor(row.hours * 2) === half);
      if (part.length === 0) continue;
      out.push(
        `${client} · from ${half * 30} min · own ${(mean(part, (r) => r.own) / 1024).toFixed(1)} MiB` +
          ` · files ${mean(part, (r) => r.files).toFixed(1)} · threads ${mean(part, (r) => r.threads).toFixed(1)}` +
          ` · idle ${(mean(part, (r) => r.idle) * 100).toFixed(2)}% · busy ${(mean(part, (r) => r.busy) * 100).toFixed(1)}%` +
          ` · echo ${mean(part, (r) => r.echo).toFixed(2)} ms · lost ${part.reduce((sum, r) => sum + r.lost, 0)}`,
      );
    }
    const life = mine.at(-1)?.life;
    const last = mine.filter(
      (row) => row.life === life && row.hours * 2 >= (mine.at(-1)?.hours ?? 0),
    );
    const grew = (what: (row: Row) => number): number =>
      slope(last.map((row) => [row.hours, what(row)]));
    out.push(
      `${client} · each hour of the last half: own ${(grew((r) => r.own) / 1024).toFixed(2)} MiB` +
        ` · files ${grew((r) => r.files).toFixed(2)} · idle ${(grew((r) => r.idle) * 100).toFixed(3)} points` +
        ` · echo ${grew((r) => r.echo).toFixed(3)} ms · started ${life} times`,
    );
  }
  return out;
}
