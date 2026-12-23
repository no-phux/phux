// What is typed, clicked and pasted at a client in an outer terminal, and into what kind of pane.
import { ALT, CTRL, SHIFT, SUPER, type Key } from "./outer-terminal.ts";

/** What a case does to the terminal a client runs in, whichever that is. */
export interface Hand {
  /** One key after another, each in a write of its own. */
  keys(...keys: Key[]): Promise<void>;
  /** All keys at once, as a slow link delivers them. Nothing where a terminal cannot. */
  burst(...keys: Key[]): Promise<void>;
  /** Bytes as they are, where that is possible. */
  bytes?(bytes: string): Promise<void>;
  /** Buttons and wheel at a cell from 0. `drag` is a move with the button down. */
  mouse(what: "press" | "drag" | "release" | "up" | "down", x: number, y: number): Promise<void>;
  resize(cols: number, rows: number): Promise<void>;
  focus?(on: boolean): Promise<void>;
  paste?(text: string): Promise<void>;
}

export interface Case {
  /** What the pane's program sends first, for `printf`. */
  readonly setup?: string;

  run(hand: Hand): Promise<void>;
}

const LETTERS = Array.from("abcdefghijklmnopqrstuvwxyz");
const DIGITS = Array.from("0123456789");
const F = Array.from({ length: 12 }, (_, i) => `F${i + 1}`);
const ARROWS = ["Up", "Down", "Right", "Left", "Home", "End", "PageUp", "PageDown", "Delete"];
const NAMED = ["Enter", "Tab", "Backspace", "Space", "Escape"];
const with_ = (keys: readonly string[], mods: number): Key[] => keys.map((key) => ({ key, mods }));

/** Each key with a comma after it, so that one that is lost or runs into the next shows. */
const spaced = (keys: readonly Key[]): Key[] => keys.flatMap((key) => [key, { key: "," }]);

const KEYBOARDS: Record<string, string> = {
  "old keyboard": "",
  "application keys": String.raw`\033[?1h\033=`,
  "modifyOtherKeys 2": String.raw`\033[>4;2m`,
  "kitty 1": String.raw`\033[>1u`,
  "kitty 5": String.raw`\033[>5u`,
  "kitty 15": String.raw`\033[>15u`,
  "kitty 31": String.raw`\033[>31u`,
};

const GROUPS: Record<string, readonly Key[]> = {
  "alt letters": with_([...LETTERS, ...DIGITS], ALT),
  "alt-shift letters": with_(
    LETTERS.filter((c) => !"opx".includes(c)),
    ALT | SHIFT,
  ),
  "alt-shift O, P and X": with_(["o", "p", "x"], ALT | SHIFT),
  "ctrl letters": with_(
    LETTERS.filter((c) => c !== "a"),
    CTRL,
  ),
  "ctrl-shift letters": with_(LETTERS, CTRL | SHIFT),
  "ctrl-alt letters": with_(LETTERS, CTRL | ALT),
  "function keys": [0, SHIFT, ALT, CTRL, CTRL | SHIFT, CTRL | ALT].flatMap((mods) =>
    with_(F, mods),
  ),
  "arrows and pages": [0, SHIFT, ALT, CTRL, CTRL | SHIFT].flatMap((mods) => with_(ARROWS, mods)),
  "named keys": [0, SHIFT, ALT, CTRL, CTRL | SHIFT].flatMap((mods) => with_(NAMED, mods)),
  "super letters": with_(["b", "g", "j"], SUPER),
  "other layouts": [{ key: "с", base: "c", mods: CTRL }, { key: "é" }, { key: "漢" }],
  "alt with another layout": [{ key: "я", base: "z", mods: ALT }],
};

/** What the Rust client gets wrong, by a part of the name, so that a difference there is right. */
export const RUST: readonly (readonly [string, string])[] = [
  ["alt-shift O, P and X", "each waits for the rest of a sequence and takes the next keys with it"],
  ["alt with another layout", "the key is lost"],
  ["old mouse · mouse · wheel on the other screen", "no key arrives after a drag"],
  ["keypad and shift-space", "a key that a terminal names without its text types nothing"],
];

const REPORTS: Record<string, string> = {
  "presses, old": String.raw`\033[?1000h`,
  "presses, SGR": String.raw`\033[?1000h\033[?1006h`,
  "drags, old": String.raw`\033[?1002h`,
  "drags, SGR": String.raw`\033[?1002h\033[?1006h`,
  "motion, SGR": String.raw`\033[?1003h\033[?1006h`,
  "drags, UTF-8": String.raw`\033[?1002h\033[?1005h`,
  "drags, urxvt": String.raw`\033[?1002h\033[?1015h`,
  "wheel on the other screen": String.raw`\033[?1049h`,
};

/** A MiB of lines with what a paste must not be cut or changed by. */
export function bigPaste(bytes = 1_048_576): string {
  const parts = [
    "plain words\r",
    "\x1b[31mred\x1b[0m\r",
    "\x1b",
    "\x1b\x1b[201",
    "é漢👍\t",
    "\x1b[20",
    "\x1b]52;c;",
  ];
  let out = "";
  for (let i = 0; out.length < bytes; i++) out += `${i} ${parts[i % parts.length] ?? ""}`;
  return out;
}

async function sweep(hand: Hand, x: number, y: number): Promise<void> {
  await hand.mouse("press", x, y);
  for (let i = 1; i <= 6; i++) await hand.mouse("drag", x + i, y + (i >> 1));
  await hand.mouse("release", x + 6, y + 3);
  await hand.mouse("up", x, y);
  await hand.mouse("down", x + 2, y + 1);
}

/** Pastes, and says yes where that is asked first. */
async function pasted(hand: Hand, text: string, asks: boolean): Promise<void> {
  await hand.paste?.(text);
  if (!asks) return;
  await Bun.sleep(1500);
  await hand.keys({ key: "y" });
}

function all(): Record<string, Case> {
  const out: Record<string, Case> = {};
  for (const [board, setup] of Object.entries(KEYBOARDS)) {
    for (const [group, keys] of Object.entries(GROUPS)) {
      out[`${group} · ${board}`] = { setup, run: async (hand) => hand.keys(...spaced(keys)) };
    }
  }
  for (const [reports, setup] of Object.entries(REPORTS)) {
    out[`mouse · ${reports}`] = { setup, run: async (hand) => sweep(hand, 40, 8) };
  }
  const escapes: Record<string, Key[]> = {
    "escape, then a letter": [{ key: "Escape" }, { key: "j" }],
    "escape, then an arrow": [{ key: "Escape" }, { key: "Up" }],
    "escape, then escape": [{ key: "Escape" }, { key: "Escape" }, { key: "x" }],
    "escape, then a bracket": [{ key: "Escape" }, { key: "[" }, { key: "A" }],
    "escape, then colon w q": [{ key: "Escape" }, ...Array.from(":wq").map((key) => ({ key }))],
  };
  for (const [name, keys] of Object.entries(escapes)) {
    out[`${name}, at once`] = { run: async (hand) => hand.burst(...keys) };
    out[`${name}, apart`] = { run: async (hand) => hand.keys(...keys) };
  }
  for (const [name, setup] of [
    ["bracketed", String.raw`\033[?2004h`],
    ["plain", ""],
  ] as const) {
    out[`paste of 1 MiB · ${name}`] = {
      setup,
      run: async (hand) => pasted(hand, bigPaste(), setup === ""),
    };
    out[`short paste · ${name}`] = {
      setup,
      run: async (hand) => pasted(hand, "one\ttwo\rthree \x1b[31m é漢", setup === ""),
    };
  }
  // The terminal's paste ends at the first mark, and what follows is typed. A program must not see
  // a mark that the person's paste brought along.
  for (const [name, setup] of [
    ["bracketed", String.raw`\033[?2004h`],
    ["plain", ""],
  ] as const) {
    out[`short paste with an end mark in it · ${name}`] = {
      setup,
      run: async (hand) => hand.paste?.("one \x1b[201~two"),
    };
  }
  out["focus reports"] = {
    setup: String.raw`\033[?1004h`,
    async run(hand) {
      for (const on of [false, true, false, true]) await hand.focus?.(on);
    },
  };
  out["resize while a key is held"] = {
    async run(hand) {
      const sizes = [
        [120, 40],
        [60, 20],
        [90, 24],
        [100, 30],
      ] as const;
      for (const [cols, rows] of sizes) {
        await hand.keys(...Array.from({ length: 12 }, () => ({ key: "h" })));
        await hand.resize(cols, rows);
      }
      await hand.keys({ key: "Up" }, { key: "h" });
    },
  };
  out["text of many bytes"] = {
    async run(hand) {
      await hand.bytes?.("漢字é👍👩‍🚀e\u0301ไทย");
    },
  };
  return out;
}

export const CASES = all();

/** Keys that only a real terminal can be asked for: each names them in its own way. */
export const KEYPAD: Case = {
  run: async (hand) =>
    hand.keys(
      { key: "space", mods: SHIFT },
      ...Array.from("0123456789", (digit) => ({ key: `KP_${digit}` })),
      ...["KP_Add", "KP_Subtract", "KP_Multiply", "KP_Divide", "KP_Enter"].map((key) => ({ key })),
    ),
};
