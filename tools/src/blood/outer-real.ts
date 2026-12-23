// Both clients in real terminals, on displays that nobody looks at. OUTER_WAYLAND and OUTER_X11 name
// scripts that run a command on such a display: `sway` without a screen, and `Xvfb`.
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { capture } from "../lib/process.ts";
import { Server } from "./live.ts";
import { CASES, KEYPAD, type Hand } from "./outer-cases.ts";
import { LOUD } from "./outer-exits.ts";
import { ALT, CTRL, SHIFT, SUPER, type Key } from "./outer-terminal.ts";
import { clientCommand, comes, read, recorder, settled, shown } from "./outer.ts";

interface Real {
  /** The class of its window, when it runs on X. */
  readonly x11?: string;
  readonly start: readonly string[];
}

const KITTY = ["kitty", "--config=NONE", "-o", "clear_all_shortcuts=yes"];
/** Ctrl+Shift+Space would start a mode of its own that takes every key after it. */
const ALACRITTY = [
  "alacritty",
  "-o",
  'keyboard.bindings=[{key="Space",mods="Control|Shift",action="ReceiveChar"}]',
  "-e",
];

const REAL: Record<string, Real> = {
  foot: { start: ["foot", "--config=/dev/null"] },
  kitty: { start: KITTY },
  alacritty: { start: ALACRITTY },
  xterm: { x11: "xterm", start: ["xterm", "-geometry", "100x30+0+0", "-e"] },
  // The Wayland display has no mouse.
  "kitty on X": { x11: "kitty", start: KITTY },
  "alacritty on X": { x11: "Alacritty", start: ALACRITTY },
};

/** Of all cases, one of each sort: a real terminal takes seconds for each. */
const PARTS = [
  /^keypad/,
  /^(alt letters|ctrl letters|function keys|arrows|named keys).*(old keyboard|kitty 31)$/,
  /^alt-shift letters · old keyboard$/,
  /^ctrl-alt letters · kitty 5$/,
  /^mouse · (presses, old|drags, SGR|wheel)/,
  /^escape.*at once$/,
  /^(focus|resize|short paste)/,
];

/** These are for the terminal itself in one or another of them. */
const NAMES: Record<string, string> = {
  PageUp: "Prior",
  PageDown: "Next",
  Enter: "Return",
  Backspace: "BackSpace",
  Space: "space",
  ",": "comma",
  "[": "bracketleft",
  ":": "colon",
};
const MODS = [
  [SHIFT, "shift"],
  [ALT, "alt"],
  [CTRL, "ctrl"],
  [SUPER, "logo"],
] as const;

const name = (k: Key): string => NAMES[k.key] ?? k.key;
const modsOf = (k: Key): string[] =>
  MODS.filter(([bit]) => ((k.mods ?? 0) & bit) !== 0).map(([, text]) => text);

class Desk {
  constructor(readonly x11?: string) {}

  run(...command: string[]): string {
    const script = process.env[this.x11 === undefined ? "OUTER_WAYLAND" : "OUTER_X11"];
    if (script === undefined) throw new Error("OUTER_WAYLAND or OUTER_X11 is not set");
    return capture(["zsh", script, ...command], { timeoutMs: 20_000 });
  }

  spawn(command: readonly string[], log: string): Bun.Subprocess {
    const script = process.env[this.x11 === undefined ? "OUTER_WAYLAND" : "OUTER_X11"] ?? "";
    const out = Bun.file(log);
    return Bun.spawn(["zsh", script, ...command], { stdio: ["ignore", out, out] });
  }

  type(keys: readonly Key[], pause: number): void {
    if (this.x11 !== undefined) {
      const chords = keys.map((k) => [...modsOf(k), name(k)].join("+"));
      this.run("xdotool", "key", "--clearmodifiers", "--delay", String(pause), ...chords);
      return;
    }
    const words = keys.flatMap((k) => [
      ...modsOf(k).flatMap((mod) => ["-M", mod]),
      "-k",
      name(k),
      ...modsOf(k).flatMap((mod) => ["-m", mod]),
      ...(pause > 0 ? ["-s", String(pause)] : []),
    ]);
    // Its keyboard is a new one, which a terminal takes a moment to get to know.
    this.run("wtype", "-s", "120", ...words, "-s", "60");
  }

  title(): string {
    if (this.x11 !== undefined)
      return this.run("xdotool", "getwindowfocus", "getwindowname").trim();
    const found = [...this.run("swaymsg", "-t", "get_tree").matchAll(/"name": "([^"]*)"/g)];
    return found.at(-1)?.[1] ?? "";
  }

  hand(cols: number, rows: number): Hand {
    const size =
      this.x11 === undefined
        ? undefined
        : /Geometry: (\d+)x(\d+)/.exec(this.run("xdotool", "getwindowfocus", "getwindowgeometry"));
    const [width, height] = [Number(size?.[1] ?? 1280), Number(size?.[2] ?? 800)];
    const at = (x: number, y: number): [string, string] => [
      String(Math.floor(((x + 0.5) * width) / cols)),
      String(Math.floor(((y + 0.5) * height) / rows)),
    ];
    const cursor = (...words: string[]): void => {
      this.run("swaymsg", "seat", "-", "cursor", ...words);
    };
    const buttons = { press: 1, release: 1, drag: 0, up: 4, down: 5 };
    return {
      keys: async (...keys) => this.type(keys, 40),
      burst: async (...keys) => this.type(keys, 0),
      mouse: async (what, x, y) => {
        const button = String(buttons[what]);
        if (this.x11 !== undefined) {
          this.run("xdotool", "mousemove", ...at(x, y));
          if (what === "press") this.run("xdotool", "mousedown", button);
          else if (what === "release") this.run("xdotool", "mouseup", button);
          else if (what !== "drag") this.run("xdotool", "click", button);
        } else {
          cursor("set", ...at(x, y));
          if (what === "press" || what === "release") cursor(what, "button1");
          else if (what !== "drag") {
            cursor("press", `button${button}`);
            cursor("release", `button${button}`);
          }
        }
        await Bun.sleep(40);
      },
      resize: async (wide, high) => {
        const next = [String(wide * 7), String(high * 15)] as const;
        if (this.x11 !== undefined) this.run("xdotool", "getwindowfocus", "windowsize", ...next);
        else this.run("swaymsg", `floating enable, resize set ${next[0]} px ${next[1]} px`);
        await Bun.sleep(120);
      },
      focus: async (on) => {
        if (this.x11 === undefined) this.run("swaymsg", "workspace", on ? "1" : "2");
        await Bun.sleep(120);
      },
      paste: async (text) => {
        if (this.x11 !== undefined) return;
        this.run("wl-copy", text);
        await Bun.sleep(100);
        this.type([{ key: "v", mods: CTRL | SHIFT }], 0);
      },
    };
  }
}

interface Stay {
  readonly got: string;
  /** What differs in the terminal afterwards. */
  readonly traces: string;
}

type Leave = (desk: Desk, server: Server, pid: number) => Promise<void>;

const detach: Leave = async (desk) => desk.type([{ key: "a", mods: CTRL }, { key: "d" }], 60);
const signal =
  (which: NodeJS.Signals): Leave =>
  async (_, __, pid) => {
    process.kill(pid, which);
  };

const LEAVES: Record<string, Leave> = {
  detach,
  "the server stops": async (_, server) => server.stop(),
  "the server is killed": async (_, server) => server.stop("SIGKILL"),
  SIGTERM: signal("SIGTERM"),
  SIGHUP: signal("SIGHUP"),
  "a crash": signal("SIGSEGV"),
};

const lines = (file: string): string[] => readFileSync(file, "latin1").split("\n");

/** One client in one real terminal, from its start to its end. */
async function stay(
  real: Real,
  client: readonly [string, string],
  server: Server,
  session: string,
  setup: string,
  what: (hand: Hand) => Promise<void>,
  leave: Leave,
): Promise<Stay> {
  const folder = join(server.dir, session);
  mkdirSync(folder);
  const file = join(folder, "got");
  closeSync(openSync(file, "w"));
  server.run("new", "--json", "-s", session, "--", ...recorder(file, setup));
  const desk = new Desk(real.x11);
  const inside = [process.execPath, join(import.meta.dir, "outer-inside.ts"), folder];
  const wrapped = Object.entries(server.env)
    .filter(([key]) => /^(HOME|XDG_|PS1)/.test(key))
    .map(([key, value]) => `${key}=${value}`);
  const command = ["env", ...wrapped, ...clientCommand(client[0], client[1], server, session)];
  const terminal = desk.spawn([...real.start, ...inside, ...command], join(folder, "log"));
  try {
    if (!(await comes(() => existsSync(join(folder, "pid")))))
      return { got: "no terminal", traces: "" };
    // There is no window manager on it to give a window the keys.
    if (real.x11 !== undefined) desk.run("xdotool", "search", "--class", real.x11, "windowfocus");
    const titled = desk.title();
    await Bun.sleep(900);
    desk.type([{ key: "Enter" }], 0);
    await Bun.sleep(200);
    desk.type([{ key: "s" }], 0);
    if (!(await comes(() => read(file).length > 0))) return { got: "took no keys", traces: "" };
    const from = await settled(file);
    const { cols, rows } = server.screen(session);
    // The pane leaves room for the sidebar and the bar.
    await what(desk.hand(cols + 20, rows + 2));
    const before = await settled(file);
    desk.type([{ key: "e" }], 0);
    const ended = await comes(() => read(file).length > before, 5000);
    await settled(file);
    const got = `${ended ? "" : "[the end did not come] "}${shown(read(file).subarray(from))}`;
    await leave(desk, server, Number(readFileSync(join(folder, "pid"), "utf8")));
    if (!(await comes(() => existsSync(join(folder, "after")), 25_000)))
      return { got, traces: "never left" };
    const [was, is] = [lines(join(folder, "before")), lines(join(folder, "after"))];
    const traces = is.flatMap((line, i) =>
      line === was[i] ? [] : [`${was[i] ?? ""} is now ${line}`],
    );
    const typed = readFileSync(join(folder, "typed"), "latin1");
    if (typed !== "") traces.push(`left to read ${JSON.stringify(typed)}`);
    // Some name the window after what runs in it, and that has changed. A busy terminal takes a
    // moment to rename its window after the client is gone.
    const kept = (title: string): boolean => title !== titled && /loud|:/.test(title);
    if (!(await comes(() => !kept(desk.title()), 3000))) traces.push(`title ${desk.title()}`);
    return { got, traces: traces.join("; ") };
  } finally {
    terminal.kill();
    await terminal.exited;
    rmSync(folder, { recursive: true, force: true });
  }
}

/** The same in every real terminal named, or in all of them. Answers how much was not as it should be. */
export async function realCheck(
  clients: { readonly rust: string; readonly blood: string },
  only: readonly string[],
  say: (line: string) => void,
): Promise<number> {
  let wrong = 0;
  for (const [terminal, real] of Object.entries(REAL)) {
    if (only.length > 0 && !only.includes(terminal)) continue;
    const mouseOnly = terminal.endsWith("on X");
    const picked = Object.entries({ "keypad and shift-space": KEYPAD, ...CASES }).filter(
      ([key]) => PARTS.some((part) => part.test(key)) && (!mouseOnly || key.startsWith("mouse")),
    );
    for (const [caseName, the] of picked) {
      const server = new Server(clients.rust);
      try {
        await server.start();
        const each: Stay[] = [];
        for (const client of Object.entries(clients)) {
          const run = async (hand: Hand): Promise<void> => the.run(hand);
          each.push(await stay(real, client, server, client[0], the.setup ?? "", run, detach));
        }
        const [rust, blood] = each;
        const same = rust?.got === blood?.got;
        if (!same) wrong += 1;
        say(
          `${same ? "same   " : "differs"} ${terminal} · ${caseName}  ${blood?.got.slice(0, 200)}`,
        );
        if (!same) say(`  rust  ${rust?.got}\n  blood ${blood?.got}`);
        if (blood?.traces !== "") {
          wrong += 1;
          say(`  TRACE blood ${blood?.traces}`);
        }
      } finally {
        await server.close();
      }
    }
    for (const [leaveName, leave] of mouseOnly ? [] : Object.entries(LEAVES)) {
      for (const client of Object.entries(clients)) {
        const server = new Server(clients.rust);
        try {
          await server.start();
          const { traces } = await stay(real, client, server, "loud", LOUD, async () => {}, leave);
          if (traces !== "" && client[0] === "blood") wrong += 1;
          say(
            `${traces === "" ? "clean" : "TRACE"} ${terminal} · ${leaveName} · ${client[0]} ${traces}`,
          );
        } finally {
          await server.close();
        }
      }
    }
  }
  return wrong;
}
