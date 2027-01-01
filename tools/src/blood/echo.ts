// How long a typed letter takes to be drawn, and how often a flood is: a phux and its terminal client,
// next to other ones, in turn. The gate fails when one is slower than another differs from itself. What the flood
// writes meanwhile counts as well: a server could else win the letters by letting the flood wait.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { cpus } from "node:os";
import { join, resolve } from "node:path";
import { carries } from "./carried.ts";
import { Server } from "./live.ts";
import { detour, lateServer } from "./late.ts";
import { table } from "../lib/value.ts";

const WORK = "work";
export const A_LINE = 40;
/** Letters that no escape sequence and no number has, so that each is found where it is drawn. */
const LETTERS = Array.from("éøßñçåüþðæ");
/** Writes 800 kB again and again, and how often into a file. */
const FLOOD = 'i=0; while :; do seq 100000 199999; i=$((i+1)); echo $i >"$HOME/floods"; done';
const FLOOD_MB = 0.8;
/** So much longer a megabyte of a flood may take than with a server in Rust, which reads on a thread of its own. */
const FLOOD_ROOM = 0.25;
/** The least room beside a server in Blood. In a few rounds one can be as fast as itself by chance. */
const SAME_ROOM = 0.03;
const FRAME = "\x1b[?2026h";
const SHELL = ["/bin/sh", "-c", 'exec /bin/bash --noprofile --rcfile "$HOME/rc" -i'];
/** Takes back what is on the line, so that no command runs. The shell writes down what that was. */
const FORGET = "\x15";
/** The bash of a Mac is too old to know its own line, and writes nothing. */
const RC = `PS1='$ '
if ((BASH_VERSINFO[0] > 3)); then
  : >"$HOME/got"
  keeps() { printf '%s\\n' "$READLINE_LINE" >>"$HOME/got"; READLINE_LINE= READLINE_POINT=0; }
  bind 'set bind-tty-special-chars off'
  bind -x '"\\C-u": keeps'
fi
`;
/** Clock ticks a second, as `/proc/PID/stat` counts processor time. */
const TICKS = 100;

/** A phux, the client it attaches with unless that is the one it carries, and how many milliseconds
 * later than it says so it is heard. */
export interface Side {
  readonly phux: string;
  readonly client?: string | undefined;
  readonly late: number;
}

export function parseSide(said: string): Side {
  const [phux = "", client] = said.split("=");
  return {
    phux: resolve(phux),
    client: client === undefined ? undefined : resolve(client),
    late: 0,
  };
}

type Room = readonly [middle: number, slow: number];

interface Scene {
  readonly name: string;
  /** What is typed into. */
  readonly typed: readonly string[];
  readonly panes: number;
  readonly floods: number;
  /** In a flood of its own pane a letter can be gone before anything is drawn. */
  readonly lost?: boolean;
  /** What the gate allows here: how many milliseconds longer the middle letter, and the slowest of
   * twenty, may take than with the old phux. Nobody feels as much. */
  readonly room?: Room;
}

// On four cores of a machine with twice the work it can do, 2.0 took up to 0.35 and 0.46 longer at a
// prompt. Next to a flood the slow letters say only who got a core: 1.x differed from itself by 20.
const SCENES: readonly Scene[] = [
  { name: "at a prompt", typed: SHELL, panes: 1, floods: 0, room: [1, 5] },
  { name: "another pane floods", typed: SHELL, panes: 2, floods: 1, room: [1, Infinity] },
  { name: "at a prompt, twelve panes", typed: SHELL, panes: 12, floods: 0 },
  { name: "one of twelve floods", typed: SHELL, panes: 12, floods: 1 },
  {
    name: "the typed pane floods",
    typed: ["/bin/sh", "-c", `(${FLOOD}) & exec cat`],
    panes: 1,
    floods: 0,
    lost: true,
  },
];

export interface Measure {
  /** Milliseconds from a key to its letter, sorted. */
  readonly echo: readonly number[];
  /** Frames, bytes and processor share while nobody types. */
  readonly frames: number;
  readonly kilobytes: number;
  readonly busy: number;
  /** Frames a second while somebody types. */
  readonly typing: number;
  /** Milliseconds for a megabyte of the flood while somebody types. None where nothing floods. */
  readonly flood: number;
}

class Terminal {
  #child: Bun.Subprocess;
  #tail = Buffer.alloc(0);
  #found: (() => void) | undefined;
  #want: Buffer | undefined;
  #carry = "";
  frames = 0;
  bytes = 0;

  constructor(command: string[], env: Record<string, string>) {
    this.#child = Bun.spawn(command, {
      env: { ...env, TERM: "xterm-256color", COLORTERM: "truecolor" },
      terminal: { cols: 160, rows: 48, data: (_, bytes) => this.#take(Buffer.from(bytes)) },
    });
  }

  #take(bytes: Buffer): void {
    this.bytes += bytes.length;
    // A client that asks waits for the answer.
    if (bytes.includes("\x1b[c")) this.type("\x1b[?62;22c");
    const text = this.#carry + bytes.toString("latin1");
    this.frames += text.split(FRAME).length - 1;
    // A mark can be cut in two, and is not to be counted twice.
    this.#carry = text.slice(-(FRAME.length - 1));
    if (this.#want === undefined) return;
    this.#tail = Buffer.concat([this.#tail, bytes]);
    if (this.#tail.includes(this.#want)) {
      this.#want = undefined;
      this.#found?.();
    }
  }

  type(text: string): void {
    this.#child.terminal?.write(text);
  }

  /** Types a letter and answers how many milliseconds it took to be drawn, or nothing when it was not. */
  async echo(letter: string): Promise<number | undefined> {
    this.#tail = Buffer.alloc(0);
    this.#want = Buffer.from(letter);
    const drawn = new Promise<boolean>((done) => {
      this.#found = () => done(true);
      setTimeout(() => done(false), 2000);
    });
    const from = performance.now();
    this.type(letter);
    return (await drawn) ? performance.now() - from : undefined;
  }

  /** Processor time so far, in seconds. */
  spent(): number {
    // Only Linux tells it in files.
    if (process.platform !== "linux") return Number.NaN;
    // phux starts the client that it carries, and waits for it.
    const all = [this.#child.pid, ...children(this.#child.pid)];
    const ticks = all.map((pid) => {
      const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
      const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
      return Number(fields[11]) + Number(fields[12]);
    });
    return ticks.reduce((a, b) => a + b, 0) / TICKS;
  }

  async leave(): Promise<void> {
    this.type("\x01d");
    await Promise.race([this.#child.exited, Bun.sleep(3000)]);
    this.#child.kill();
    await this.#child.exited;
  }
}

const children = (pid: number): number[] =>
  readFileSync(`/proc/${pid}/task/${pid}/children`, "utf8").split(" ").filter(Boolean).map(Number);

const at = (sorted: readonly number[], share: number): number =>
  sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * share))] ?? Number.NaN;

/** Somebody who types into the first pane of a scene, on a server of their own. */
class Typist {
  readonly echo: number[] = [];
  #terminal: Terminal | undefined;
  #endWay: (() => void) | undefined;
  #pane = "";
  /** What was typed since the line was last cleared, and all lines before. */
  #line = "";
  readonly #lines: string[] = [];
  #from = { frames: 0, bytes: 0, spent: 0, floods: 0 };

  private constructor(readonly server: Server) {}

  static async at(side: Side, scene: Scene): Promise<Typist> {
    const typist = new Typist(new Server(side.phux));
    try {
      await typist.#open(side, scene);
      return typist;
    } catch (error) {
      await typist.close();
      throw error;
    }
  }

  async #open(side: Side, scene: Scene): Promise<void> {
    const server = this.server;
    // Readline takes a letter as one only where letters may be more than ASCII.
    server.env["LC_ALL"] = "C.UTF-8";
    if (side.client !== undefined) server.env["PHUX_BLOOD_TUI"] = side.client;
    writeFileSync(join(this.#home, "rc"), RC);
    await server.start();
    const made = (...args: string[]): string =>
      `@${String(table(JSON.parse(server.run(...args)))["terminal_id"])}`;
    const panes = [made("new", "--json", "-s", WORK, "--", ...scene.typed)];
    this.#pane = panes[0] ?? "";
    for (let i = 1; i < scene.panes; i++) {
      const program = i <= scene.floods ? ["/bin/sh", "-c", FLOOD] : ["/bin/cat"];
      const way = i % 2 === 1 ? "vertical" : "horizontal";
      // Always the first or a later one that has room.
      const beside = panes[i > 3 ? i - 3 : 0] ?? "";
      panes.push(made("spawn", "--json", "--target", beside, "--split", way, "--", ...program));
    }
    const way = detour(server.socket, join(server.dir, "late"));
    if (side.late > 0) this.#endWay = await lateServer(way, side.late);
    const socket = side.late > 0 ? way.socket : server.socket;
    const terminal = new Terminal([side.phux, "--socket", socket, "attach", WORK], server.env);
    this.#terminal = terminal;
    await Bun.sleep(2500);
    // The card of a first attach goes with a key.
    terminal.type("\r");
    await Bun.sleep(300);
    // The first pane is the one at the top left.
    terminal.type("\x1b[<0;30;6M\x1b[<0;30;6m");
    await Bun.sleep(500);
  }

  get terminal(): Terminal {
    if (this.#terminal === undefined) throw new Error("nobody has attached");
    return this.#terminal;
  }

  get #home(): string {
    return this.server.env["HOME"] ?? "";
  }

  /** Types a letter and waits until it is drawn. */
  async types(letter: string): Promise<void> {
    this.#line += letter;
    const took = await this.terminal.echo(letter);
    if (took !== undefined) {
      this.echo.push(took);
      return;
    }
    const screen = this.server.run("snapshot", this.#pane).trimEnd().split("\n").at(-1) ?? "";
    this.forgets();
    const got = (await this.#got())?.at(-1) ?? "nothing that it wrote down";
    throw new Error(
      `${letter} was not drawn in two seconds. Typed on this line: ${this.#lines.at(-1) ?? ""}. ` +
        `The shell got: ${got}. The server's screen: ${screen}`,
    );
  }

  /** Clears the line. */
  forgets(): void {
    this.terminal.type(FORGET);
    this.#lines.push(this.#line);
    this.#line = "";
  }

  /** The lines that the shell got, once it has as many as were typed. None from one that writes down none. */
  async #got(): Promise<readonly string[] | undefined> {
    const file = join(this.#home, "got");
    if (!existsSync(file)) return undefined;
    const read = (): string[] => readFileSync(file, "utf8").split("\n").slice(0, -1);
    for (let i = 0; i < 100 && read().length < this.#lines.length; i++) await Bun.sleep(100);
    return read();
  }

  /** Whether the shell got all that was typed, for a letter can be drawn and still be lost. */
  async checks(): Promise<void> {
    this.forgets();
    const got = await this.#got();
    if (got === undefined || got.join("\n") === this.#lines.join("\n")) return;
    const at = this.#lines.findIndex((line, i) => line !== got[i]);
    throw new Error(
      `the shell did not get what was typed. Line ${at} was ${this.#lines[at] ?? "none"}, and it got ${got[at] ?? "none"}`,
    );
  }

  /** From now on what is drawn counts. */
  begins(): void {
    const { frames, bytes } = this.terminal;
    this.#from = { frames, bytes, spent: this.terminal.spent(), floods: this.#floods() };
  }

  /** How often the flood was through. */
  #floods(): number {
    const file = join(this.#home, "floods");
    if (!existsSync(file)) return 0;
    // The shell empties the file before it writes, which takes it no time.
    for (const end = performance.now() + 2000; performance.now() < end;) {
      const often = readFileSync(file, "utf8").trim();
      if (often !== "") return Number(often);
    }
    throw new Error(`${file} stays empty`);
  }

  /** Milliseconds that a megabyte of the flood took. */
  flooded(seconds: number): number {
    return (seconds * 1000) / ((this.#floods() - this.#from.floods) * FLOOD_MB);
  }

  drew(seconds: number): { frames: number; kilobytes: number; busy: number } {
    return {
      frames: (this.terminal.frames - this.#from.frames) / seconds,
      kilobytes: (this.terminal.bytes - this.#from.bytes) / seconds / 1024,
      busy: (this.terminal.spent() - this.#from.spent) / seconds,
    };
  }

  async close(): Promise<void> {
    await this.#terminal?.leave();
    this.#endWay?.();
    await this.server.close();
  }
}

/** All sides at once, and a letter to each in turn: whatever else the machine does, it does to all. */
async function measure(
  sides: readonly Side[],
  scene: Scene,
  letters: number,
  unattended: number,
): Promise<Measure[]> {
  const typists: Typist[] = [];
  try {
    for (const side of sides) typists.push(await Typist.at(side, scene));
    for (const one of typists) one.begins();
    await Bun.sleep(unattended * 1000);
    const alone = typists.map((one) => one.drew(unattended));
    for (const one of typists) one.begins();
    const began = performance.now();
    for (let i = 0; i < letters; i++) await letterEach(typists, i, scene.lost === true);
    const seconds = (performance.now() - began) / 1000;
    const took = typists.map((one) => ({
      typing: one.drew(seconds).frames,
      flood: one.flooded(seconds),
    }));
    if (scene.lost !== true) for (const one of typists) await one.checks();
    return typists.map((one, nth) => ({
      ...(alone[nth] ?? one.drew(unattended)),
      echo: one.echo.toSorted((a, b) => a - b),
      typing: took[nth]?.typing ?? Number.NaN,
      flood: took[nth]?.flood ?? Number.NaN,
    }));
  } finally {
    for (const one of typists) await one.close();
  }
}

/** The `i`th one. No line has the letter of the line before in the same place: a client that learns only after a new
 * letter that the line was cleared has nothing to draw then, and the letter would seem lost. */
export const letterAt = (i: number): string =>
  LETTERS[(i + Math.floor(i / A_LINE)) % LETTERS.length] ?? "é";

/** The `i`th letter of each, who do not always come in the same order. */
async function letterEach(typists: readonly Typist[], i: number, lost: boolean): Promise<void> {
  const letter = letterAt(i);
  for (let k = 0; k < typists.length; k++) {
    const one = typists[(i + k) % typists.length];
    if (lost) one?.terminal.type(letter);
    else await one?.types(letter);
    // Not in step with anybody's frames.
    await Bun.sleep(20 + ((i * 7 + k * 5) % 23));
  }
  if (i % A_LINE !== A_LINE - 1) return;
  for (const one of typists) one.forgets();
  // Else a letter may come again where it still stands, and is not drawn.
  await Bun.sleep(100);
}

/** Every scene for each side, `rounds` times. */
export async function echoCheck(
  sides: readonly string[],
  rounds: number,
  letters: number,
  say: (line: string) => void,
): Promise<void> {
  for (const scene of SCENES) {
    const all: Measure[][] = [];
    for (let round = 0; round < rounds; round++)
      all.push(await measure(sides.map(parseSide), scene, letters, 3));
    for (const [nth, side] of sides.entries()) {
      const own = all.flatMap((round) => round[nth] ?? []);
      say(`${side} · ${scene.name} · ${summary(own)}`);
    }
  }
}

/** The old one twice, and the new one: the milliseconds for one share of the letters of a round. */
export type Round = readonly [was: number, again: number, is: number];

/** The new one is slower when, in the middle round, it takes longer than the old one by more than
 * `room` and by more than the old one differs from itself. */
export function verdict(
  rounds: readonly Round[],
  room: number,
): { extra: number; may: number; slower: boolean } {
  const extra = median(rounds.map(([was, again, is]) => is - (was + again) / 2));
  const may = Math.max(room, median(rounds.map(([was, again]) => Math.abs(was - again))));
  return { extra, may, slower: !(extra <= may) };
}

/** How much longer a megabyte of the flood may take. A server in Blood has to be as fast as the one in Blood before it,
 * as far as that one is as fast as itself, or a little would be lost each time. */
export function floodRoom(rounds: readonly Round[], inBlood: boolean): number {
  const middle = median(rounds.map(([was, again]) => (was + again) / 2));
  if (!inBlood) return FLOOD_ROOM * middle;
  return Math.max(SAME_ROOM * middle, ...rounds.map(([was, again]) => Math.abs(was - again)));
}

/** Whether somebody who types waits longer at `after` than at `before`, or a flood beside it does. */
export async function echoGate(
  before: Side,
  after: Side,
  { rounds, letters }: { rounds: number; letters: number },
  say: (line: string) => void,
): Promise<boolean> {
  let slower = false;
  // GitHub gives one or another, and a letter takes longer on some.
  say(`on ${cpus()[0]?.model ?? "an unknown processor"}`);
  const sides = [before, before, after];
  // Only such a phux has a place for an edge.
  const inBlood = carries("edge", before.phux) !== undefined;
  for (const scene of SCENES) {
    if (scene.room === undefined) continue;
    const [middle, slow] = scene.room;
    const all: Measure[][] = [];
    for (let round = 0; round < rounds; round++) all.push(await measure(sides, scene, letters, 1));
    say(`${scene.name}: ms of before, before again and after, in rounds of ${letters} letters`);
    for (const [share, room] of [
      [0.5, middle],
      [0.95, slow],
      [0.99, Infinity],
    ] as const) {
      const each = all.map((round): Round => {
        const [was, again, is] = round.map((one) => at(one.echo, share));
        return [was ?? Number.NaN, again ?? Number.NaN, is ?? Number.NaN];
      });
      const found = verdict(each, room);
      slower ||= found.slower;
      const lines = each.map((round) => round.map((ms) => ms.toFixed(2)).join(" "));
      const may = Number.isFinite(room) ? `, may be ${found.may.toFixed(2)}` : "";
      say(
        `  ${found.slower ? "SLOWER " : ""}p${share * 100} ${lines.join(" | ")} · ` +
          `${found.extra.toFixed(2)} more${may}`,
      );
    }
    if (scene.floods === 0) continue;
    const each = all.map((round): Round => {
      const [was, again, is] = round.map((one) => one.flood);
      return [was ?? Number.NaN, again ?? Number.NaN, is ?? Number.NaN];
    });
    const found = verdict(each, floodRoom(each, inBlood));
    slower ||= found.slower;
    const lines = each.map((round) => round.map((ms) => ms.toFixed(0)).join(" "));
    say(
      `  ${found.slower ? "SLOWER " : ""}ms for a megabyte of the flood ${lines.join(" | ")} · ` +
        `${found.extra.toFixed(0)} more, may be ${found.may.toFixed(0)}`,
    );
  }
  return slower;
}

const median = (values: readonly number[]): number =>
  at(
    values.toSorted((a, b) => a - b),
    0.5,
  );

/** All rounds in one line. Letters count together; of the rest the middle round does. */
function summary(rounds: readonly Measure[]): string {
  const letters = rounds.flatMap((m) => m.echo).toSorted((a, b) => a - b);
  const echo = (share: number): string => at(letters, share).toFixed(2);
  const each = (what: (m: Measure) => number): string => median(rounds.map(what)).toFixed(0);
  return [
    ...(letters.length > 0 ? [`echo p50 ${echo(0.5)} p95 ${echo(0.95)} p99 ${echo(0.99)} ms`] : []),
    `unattended ${each((m) => m.frames)} frames/s ${each((m) => m.kilobytes)} KiB/s`,
    `${each((m) => m.busy * 100)}% cpu`,
    `typing ${each((m) => m.typing)} frames/s`,
    ...(rounds.some((m) => Number.isFinite(m.flood))
      ? [`flood ${each((m) => m.flood)} ms/MB`]
      : []),
  ].join(" · ");
}
