// A terminal of ours for a client to run in. It keeps the modes the client turns on and answers what a
// client asks a terminal. What it cannot tell is how one real terminal differs from another.
import { resolve } from "node:path";
import type { Server } from "./live.ts";

export interface Kind {
  /** It knows the kitty keyboard protocol. */
  readonly kitty: boolean;
  /** Milliseconds before what either side sends arrives. */
  readonly delay: number;
}

const PATIENCE = 15_000;

/** Waits for `ready`, and says whether it came. */
export async function comes(ready: () => boolean, ms = PATIENCE): Promise<boolean> {
  for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(15)) if (ready()) return true;
  return ready();
}

/** `client` attached to a session of `server`. */
export const clientCommand = (client: string, server: Server, session: string): string[] => [
  resolve(client),
  "attach",
  server.socket,
  "--name",
  session,
];

export class Outer {
  readonly modes = new Set<number>([25]);
  /** Kitty flags of the first screen and of the other one. */
  readonly flags: [number[], number[]] = [[], []];
  title = "before";
  readonly titles: string[] = [];
  cursorColour = "";
  /** One that knows the kitty protocol also says what shape its cursor has. */
  cursorShape: string;
  written = "";
  readonly #child: Bun.Subprocess;
  #rest = "";
  readonly #reader = new TextDecoder("latin1");

  constructor(
    command: string[],
    env: Record<string, string>,
    readonly kind: Kind,
    cols = 100,
    rows = 30,
  ) {
    this.cursorShape = kind.kitty ? "4" : "0";
    this.#child = Bun.spawn(command, {
      env: { ...env, TERM: "xterm-256color", COLORTERM: "truecolor" },
      terminal: {
        cols,
        rows,
        data: (_, bytes) => {
          const text = this.#reader.decode(bytes);
          this.written += text;
          if (kind.delay === 0) this.#read(text);
          else setTimeout(() => this.#read(text), kind.delay);
        },
      },
    });
  }

  get screen(): 0 | 1 {
    return this.modes.has(1049) ? 1 : 0;
  }

  get pid(): number {
    return this.#child.pid;
  }

  /** Types bytes as they are, all of them, however slowly they are taken. */
  async send(bytes: string | Uint8Array): Promise<void> {
    if (this.kind.delay > 0) await Bun.sleep(this.kind.delay);
    let left = typeof bytes === "string" ? new Uint8Array(Buffer.from(bytes)) : bytes;
    while (left.length > 0) {
      const taken = this.#child.terminal?.write(left.subarray(0, 4096)) ?? left.length;
      left = left.subarray(taken);
      if (left.length > 0) await Bun.sleep(1);
    }
  }

  close(): void {
    this.#child.kill("SIGKILL");
    this.#child.terminal?.close();
  }

  /** What is not as it was before the client came. */
  changed(): string[] {
    const out: string[] = [];
    for (const mode of this.modes) if (mode !== 25) out.push(`mode ${mode} is on`);
    if (!this.modes.has(25)) out.push("the cursor is hidden");
    for (const [i, flags] of this.flags.entries()) {
      if (flags.length > 0) out.push(`kitty flags ${flags.join(",")} on screen ${i}`);
    }
    if (this.title !== "before") out.push(`the title is ${this.title}`);
    if (this.titles.length > 0) out.push("a title is still put by");
    if (this.cursorColour !== "") out.push(`the cursor is ${this.cursorColour}`);
    if (this.cursorShape !== (this.kind.kitty ? "4" : "0")) {
      out.push(`the cursor has shape ${this.cursorShape}`);
    }
    return out;
  }

  #answer(text: string): void {
    this.send(text).catch(() => {});
  }

  #read(text: string): void {
    const all = this.#rest + text;
    const sequence =
      // oxlint-disable-next-line no-control-regex -- it is control sequences that are read
      /\x1b(?:\[([<-?]?)([\d:;]*)([ -/]*)([@-~])|\]([^\x07\x1b]*)(?:\x07|\x1b\\)|P([^\x1b]*)\x1b\\)/g;
    let end = 0;
    for (const found of all.matchAll(sequence)) {
      end = found.index + found[0].length;
      const [, mark = "", numbers = "", between = "", last = "", osc, dcs] = found;
      if (dcs !== undefined) {
        if (dcs === "$q q" && this.kind.kitty) this.#answer(`\x1bP1$r${this.cursorShape} q\x1b\\`);
      } else if (osc === undefined) this.#control(mark, numbers, between, last);
      else this.#command(osc);
    }
    const open = all.lastIndexOf("\x1b");
    this.#rest = open >= end ? all.slice(open).slice(0, 65_536) : "";
  }

  #control(mark: string, numbers: string, between: string, last: string): void {
    const each = numbers.split(";").map(Number);
    const kitty = this.flags[this.screen];
    if (mark === "?" && between === "" && (last === "h" || last === "l")) {
      for (const mode of each) {
        if (last === "h") this.modes.add(mode);
        else this.modes.delete(mode);
      }
    } else if (mark === "?" && between === "$" && last === "p") {
      this.#answer(`\x1b[?${numbers};${this.modes.has(Number(numbers)) ? 1 : 2}$y`);
    } else if (last === "u" && this.kind.kitty) {
      if (mark === ">") kitty.push(each[0] ?? 0);
      if (mark === "<") kitty.splice(Math.max(0, kitty.length - (each[0] || 1)));
      if (mark === "=") kitty.splice(-1, 1, each[0] ?? 0);
      if (mark === "?") this.#answer(`\x1b[?${kitty.at(-1) ?? 0}u`);
    } else if (last === "c" && mark === "") this.#answer("\x1b[?62;22c");
    else if (last === "n" && numbers === "5") this.#answer("\x1b[0n");
    else if (last === "n" && numbers === "6") this.#answer("\x1b[1;1R");
    else if (last === "q" && between === " ") this.cursorShape = numbers;
    else if (last === "t" && each[0] === 22) this.titles.push(this.title);
    else if (last === "t" && each[0] === 23) this.title = this.titles.pop() ?? this.title;
  }

  #command(osc: string): void {
    const at = osc.indexOf(";");
    const [name, value] = at < 0 ? [osc, ""] : [osc.slice(0, at), osc.slice(at + 1)];
    if (value === "?" && (name === "10" || name === "11")) {
      this.#answer(`\x1b]${name};rgb:${name === "10" ? "ffff/ffff/ffff" : "0000/0000/0000"}\x1b\\`);
    } else if (name === "0" || name === "2") this.title = value;
    else if (name === "12" && value !== "?") this.cursorColour = value;
    else if (name === "112") this.cursorColour = "";
  }
}
