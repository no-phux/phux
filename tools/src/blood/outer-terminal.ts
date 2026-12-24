// A terminal of ours for a client to run in. It keeps the modes the client turns on, answers what a
// client asks a terminal, and sends a key as a terminal in those modes would. What it cannot tell is
// how one real terminal differs from another; it does show what a client makes of either keyboard.

export interface Kind {
  /** It knows the kitty keyboard protocol. */
  readonly kitty: boolean;
  /** It knows SGR mouse reports. Without them it sends the old three bytes. */
  readonly sgr: boolean;
  /** Milliseconds before what either side sends arrives. */
  readonly delay: number;
}

export const SHIFT = 1;
export const ALT = 2;
export const CTRL = 4;
export const SUPER = 8;

export interface Key {
  /** The key without its modifiers: a character, or a name such as `Up` and `F5`. */
  readonly key: string;
  readonly mods?: number;
  /** What Shift makes of a character, when it is no letter. */
  readonly shifted?: string;
  /** The same key on a Latin layout. */
  readonly base?: string;
}

const LETTERS: Record<string, string> = {
  Up: "A",
  Down: "B",
  Right: "C",
  Left: "D",
  Home: "H",
  End: "F",
  F1: "P",
  F2: "Q",
  F4: "S",
};
const NUMBERS: Record<string, number> = {
  Insert: 2,
  Delete: 3,
  PageUp: 5,
  PageDown: 6,
  F3: 13,
  F5: 15,
  F6: 17,
  F7: 18,
  F8: 19,
  F9: 20,
  F10: 21,
  F11: 23,
  F12: 24,
};
const BYTES: Record<string, [string, number]> = {
  Enter: ["\r", 13],
  Tab: ["\t", 9],
  Backspace: ["\x7f", 127],
  Escape: ["\x1b", 27],
  Space: [" ", 32],
};

const upper = (k: Key): string => k.shifted ?? k.key.toUpperCase();
const code = (text: string): number => text.codePointAt(0) ?? 0;

/** The bytes of one key press under these kitty flags; 0 is the old keyboard. */
export function encode(k: Key, flags: number, application: boolean): string {
  const mods = k.mods ?? 0;
  const wanted = String(mods + 1);
  const letter = LETTERS[k.key] ?? (k.key === "F3" && flags === 0 ? "R" : undefined);
  if (letter !== undefined) {
    if (mods > 0) return `\x1b[1;${wanted}${letter}`;
    const alone = k.key.startsWith("F") || (application && k.key.length > 1);
    return alone && flags === 0 ? `\x1bO${letter}` : `\x1b[${letter}`;
  }
  const number = NUMBERS[k.key];
  if (number !== undefined) return `\x1b[${number}${mods > 0 ? `;${wanted}` : ""}~`;
  const named = BYTES[k.key];
  if (flags === 0) return old(k, mods, named?.[0]);
  if (named !== undefined) {
    const plain = mods === 0 || (mods === SHIFT && k.key === "Space");
    if (plain && k.key !== "Escape") return named[0];
    return `\x1b[${named[1]}${mods > 0 ? `;${wanted}` : ""}u`;
  }
  if ((mods & ~SHIFT) === 0) return mods === 0 ? k.key : upper(k);
  let what = String(code(k.key));
  if ((flags & 4) !== 0) {
    const shifted = (mods & SHIFT) === 0 ? "" : String(code(upper(k)));
    const base = k.base === undefined ? "" : String(code(k.base));
    if (shifted !== "" || base !== "") what += `:${shifted}`;
    if (base !== "") what += `:${base}`;
  }
  return `\x1b[${what};${wanted}u`;
}

function old(k: Key, mods: number, named: string | undefined): string {
  const escape = (mods & ALT) === 0 ? "" : "\x1b";
  if (k.key === "Tab" && (mods & SHIFT) !== 0) return `${escape}\x1b[Z`;
  if (k.key === "Backspace" && (mods & CTRL) !== 0) return `${escape}\x08`;
  if (k.key === "Space" && (mods & CTRL) !== 0) return `${escape}\0`;
  if (named !== undefined) return escape + named;
  if ((mods & CTRL) === 0) return escape + ((mods & SHIFT) === 0 ? k.key : upper(k));
  const at = code((k.base ?? k.key).toUpperCase());
  return at >= 0x40 && at < 0x60 ? escape + String.fromCharCode(at - 0x40) : escape + k.key;
}

const MOUSE = [9, 1000, 1001, 1002, 1003, 1005, 1006, 1015, 1016];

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
  /** The longest, in ms, that an Escape sent by `raw` was alone before the byte after it. */
  alone = 0;
  #escaped = 0;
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

  /** Bytes in one write after the way there takes, without waiting for that. */
  raw(bytes: Uint8Array): void {
    const copy = new Uint8Array(bytes);
    const write = (): void => {
      this.#child.terminal?.write(copy);
      const now = performance.now();
      if (this.#escaped > 0) this.alone = Math.max(this.alone, now - this.#escaped);
      this.#escaped = copy.at(-1) === 0x1b ? now : 0;
    };
    if (this.kind.delay === 0) write();
    else setTimeout(write, this.kind.delay);
  }

  bytesOf(...keys: Key[]): string {
    const flags = this.flags[this.screen].at(-1) ?? 0;
    return keys.map((k) => encode(k, flags, this.modes.has(1))).join("");
  }

  /** A mouse report at a cell counted from 0, or nothing when nobody asked for it. */
  mouse(button: number, x: number, y: number, end: "M" | "m" = "M"): string {
    if (!MOUSE.some((mode) => mode < 1005 && this.modes.has(mode))) return "";
    if (this.kind.sgr && this.modes.has(1006)) return `\x1b[<${button};${x + 1};${y + 1}${end}`;
    const what = end === "m" ? (button & ~3) | 3 : button;
    return `\x1b[M${String.fromCharCode(what + 32, x + 33, y + 33)}`;
  }

  resize(cols: number, rows: number): void {
    this.#child.terminal?.resize(cols, rows);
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
