// How long a typed letter takes to be drawn, and how often a flood is: the Blood client and the
// Rust one in turn, on one server, each on a terminal of ours.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { Server, until } from "./live.ts";

const WORK = "work";
/** Letters that no escape sequence and no number has, so that each is found where it is drawn. */
const LETTERS = Array.from("éøßñçåüþðæ");
const FLOOD = "while :; do seq 100000 199999; done";
const FRAME = "\x1b[?2026h";
/** The pane that is typed into floods, and no other. */
const OWN = -1;
/** A letter is too slow only when it takes both this many times what it takes in the Rust client and this
 * many milliseconds more. Either alone fails on a busy machine: of 360 letters each, taken in turns in
 * one idle pane, the p50 was 0.65 ms in Rust and 0.83 in Blood, but the p50 of a round of 40 went from
 * 0.42 to 0.84 and from 0.71 to 0.95, and those of three rounds of `blood-echo` from 0.62 to 0.65 and
 * from 0.65 to 1.54. */
const SLOWER = 1.5;
const LATER_MS = 1;
/** A flood may take this many times the frames it takes in the Rust client. */
const OFTENER = 1.25;
/** Clock ticks a second, as `/proc/PID/stat` counts processor time. */
const TICKS = 100;

export interface Measure {
  /** Milliseconds from a key to its letter, sorted. */
  readonly echo: readonly number[];
  /** Frames, bytes and processor share while nobody types. */
  readonly frames: number;
  readonly kilobytes: number;
  readonly busy: number;
  /** Frames a second while somebody types. */
  readonly typing: number;
}

class Terminal {
  #child: Bun.Subprocess;
  #tail = Buffer.alloc(0);
  #found: (() => void) | undefined;
  #want: Buffer | undefined;
  #carry = "";
  frames = 0;
  bytes = 0;

  constructor(command: string[], env: Record<string, string>, cols: number, rows: number) {
    this.#child = Bun.spawn(command, {
      env: { ...env, TERM: "xterm-256color", COLORTERM: "truecolor" },
      terminal: { cols, rows, data: (_, bytes) => this.#take(Buffer.from(bytes)) },
    });
  }

  #take(bytes: Buffer): void {
    this.bytes += bytes.length;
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

  /** Types a letter and answers how many milliseconds it took to be drawn. */
  async echo(letter: string): Promise<number> {
    this.#tail = Buffer.alloc(0);
    this.#want = Buffer.from(letter);
    const drawn = new Promise<boolean>((done) => {
      this.#found = () => done(true);
      setTimeout(() => done(false), 2000);
    });
    const from = performance.now();
    this.type(letter);
    if (!(await drawn)) throw new Error(`${letter} was not drawn in two seconds`);
    return performance.now() - from;
  }

  /** Processor time so far, in seconds. */
  spent(): number {
    const stat = readFileSync(`/proc/${this.#child.pid}/stat`, "utf8");
    const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
    return (Number(fields[11]) + Number(fields[12])) / TICKS;
  }

  async leave(): Promise<void> {
    this.type("\x01d");
    await Promise.race([this.#child.exited, Bun.sleep(3000)]);
    this.#child.kill();
    await this.#child.exited;
  }
}

export const at = (sorted: readonly number[], share: number): number =>
  sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * share))] ?? Number.NaN;

async function measure(
  command: string[],
  server: Server,
  letters: number,
  lost: boolean,
): Promise<Measure> {
  const terminal = new Terminal(command, server.env, 160, 48);
  try {
    await Bun.sleep(2500);
    // The card of a first attach goes with a key.
    terminal.type("\r");
    await Bun.sleep(300);
    // The first pane is the one at the top left.
    terminal.type("\x1b[<0;30;6M\x1b[<0;30;6m");
    await Bun.sleep(500);
    const from = { frames: terminal.frames, bytes: terminal.bytes, spent: terminal.spent() };
    await Bun.sleep(3000);
    const frames = (terminal.frames - from.frames) / 3;
    const kilobytes = (terminal.bytes - from.bytes) / 3 / 1024;
    const busy = (terminal.spent() - from.spent) / 3;
    const echo: number[] = [];
    const began = performance.now();
    const before = terminal.frames;
    for (let i = 0; i < letters; i++) {
      const letter = LETTERS[i % LETTERS.length] ?? "é";
      // In a flood of its own pane a letter can be gone before anything is drawn.
      if (lost) terminal.type(letter);
      else echo.push(await terminal.echo(letter));
      // Not in step with anybody's frames.
      await Bun.sleep(40 + ((i * 7) % 23));
      if (i % 40 === 39) terminal.type("\r");
    }
    const typing = ((terminal.frames - before) * 1000) / (performance.now() - began);
    return { echo: echo.toSorted((a, b) => a - b), frames, kilobytes, busy, typing };
  } finally {
    await terminal.leave();
  }
}

/** Every scene for both clients, `rounds` times each in turn. */
export async function echoCheck(
  clients: Record<string, string>,
  phux: string,
  rounds: number,
  letters: number,
  say: (line: string) => void,
): Promise<Record<string, Record<string, Measure[]>>> {
  const all: Record<string, Record<string, Measure[]>> = {};
  for (const [scene, floods, panes] of [
    ["idle, one pane", 0, 1],
    ["idle, twelve panes", 0, 12],
    ["another pane floods", 1, 2],
    ["one of twelve floods", 1, 12],
    ["the typed pane floods", OWN, 1],
  ] as const) {
    const server = new Server(phux);
    const mine: Record<string, Measure[]> = {};
    all[scene] = mine;
    try {
      await server.start();
      server.run(
        "new",
        "--json",
        "-s",
        WORK,
        "--",
        ...(floods === OWN ? ["/bin/sh", "-c", `(${FLOOD}) & exec cat`] : ["/bin/cat"]),
      );
      const first = server.panes(WORK)[0] ?? "";
      let split = first;
      for (let i = 1; i < panes; i++) {
        const program = i <= floods ? ["/bin/sh", "-c", FLOOD] : ["/bin/cat"];
        const way = i % 2 === 1 ? "vertical" : "horizontal";
        server.run("spawn", "--json", "--target", split, "--split", way, "--", ...program);
        await until("a pane", () => server.panes(WORK).length === i + 1);
        // Always the first or a later one that has room.
        split = server.panes(WORK)[i > 3 ? i - 3 : 0] ?? first;
      }
      for (let round = 0; round < rounds; round++) {
        for (const [name, path] of Object.entries(clients)) {
          const command =
            name === "rust"
              ? [resolve(path), "--socket", server.socket, "attach", WORK]
              : [resolve(path), "attach", server.socket, "--name", WORK];
          const m = await measure(command, server, letters, floods === OWN);
          (mine[name] ??= []).push(m);
          say(
            `${scene} · ${name} · echo p50 ${at(m.echo, 0.5).toFixed(2)} p90 ${at(m.echo, 0.9).toFixed(2)} p99 ${at(m.echo, 0.99).toFixed(2)} ms` +
              ` · unattended ${m.frames.toFixed(0)} frames/s ${m.kilobytes.toFixed(0)} KiB/s ${(m.busy * 100).toFixed(0)}% cpu · typing ${m.typing.toFixed(0)} frames/s`,
          );
        }
      }
    } finally {
      await server.close();
    }
  }
  return all;
}

const median = (values: readonly number[]): number =>
  at(
    values.toSorted((a, b) => a - b),
    0.5,
  );

/** What of `blood` is over the limits, by scene. Letters count together over all rounds, so that a
 * moment when the machine was busy weighs little; of frames the middle round counts. */
export function overLimits(all: Record<string, Record<string, Measure[]>>): string[] {
  const out: string[] = [];
  for (const [scene, { rust = [], blood = [] }] of Object.entries(all)) {
    const compare = (
      what: string,
      theirs: number,
      ours: number,
      limit: number,
      least: number,
    ): void => {
      if (ours > theirs * limit && ours > least)
        out.push(`${scene}: ${what} ${ours.toFixed(2)}, Rust ${theirs.toFixed(2)}`);
    };
    const letters = (of: Measure[]): number[] => of.flatMap((m) => m.echo);
    const each = (of: Measure[], what: (m: Measure) => number): number => median(of.map(what));
    if (letters(rust).length > 0) {
      const theirs = median(letters(rust));
      compare("echo p50 ms", theirs, median(letters(blood)), SLOWER, theirs + LATER_MS);
    }
    // A clock tick or a notice is no flood.
    compare(
      "frames/s unattended",
      each(rust, (m) => m.frames),
      each(blood, (m) => m.frames),
      OFTENER,
      2,
    );
    compare(
      "frames/s while typing",
      each(rust, (m) => m.typing),
      each(blood, (m) => m.typing),
      OFTENER,
      2,
    );
  }
  return out;
}

/** Each scene in one line: all rounds together, Rust before Blood. */
export function summary(all: Record<string, Record<string, Measure[]>>): string[] {
  return Object.entries(all).map(([scene, { rust = [], blood = [] }]) => {
    const [theirs, ours] = [rust, blood].map((of) =>
      of.flatMap((m) => m.echo).toSorted((a, b) => a - b),
    );
    const pair = (what: (m: Measure) => number): string =>
      [rust, blood].map((of) => median(of.map(what)).toFixed(0)).join(" / ");
    const echo = (share: number): string =>
      [theirs ?? [], ours ?? []].map((of) => at(of, share).toFixed(2)).join(" / ");
    const letters = theirs?.length ? `echo ms p50 ${echo(0.5)} p90 ${echo(0.9)} · ` : "";
    return `${scene} · ${letters}frames/s ${pair((m) => m.frames)} · while typing ${pair((m) => m.typing)}`;
  });
}
