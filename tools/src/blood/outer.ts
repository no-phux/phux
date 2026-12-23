// The Blood client and the Rust one in the same outer terminal, given the same keys. What the
// program in the pane got from each is compared, byte for byte.
import { closeSync, existsSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Server } from "./live.ts";
import { CASES, RUST, type Case, type Hand } from "./outer-cases.ts";
import { Outer, type Key, type Kind } from "./outer-terminal.ts";

export interface Way {
  readonly kind: Kind;
  /** What is typed arrives in pieces of this many bytes, this many milliseconds apart. */
  readonly pieces?: readonly [number, number];
  /** The client runs in tmux, and tmux in the terminal. */
  readonly tmux?: boolean;
}

/** A tmux that takes nothing for itself and passes on all it can. */
const TMUX = `set -g prefix None
unbind -a -T root
set -g status off
set -g mouse on
set -g focus-events on
set -g escape-time 10
set -g extended-keys on
set -g set-clipboard on
set -g default-terminal tmux-256color
`;

/** `command` as a tmux of its own runs it. */
export function inTmux(command: string[], folder: string, name: string): string[] {
  const file = join(folder, "tmux.conf");
  writeFileSync(file, TMUX);
  return ["tmux", "-S", join(folder, `${name}.tmux`), "-f", file, "new", ...command];
}

export const WAYS: Record<string, Way> = {
  kitty: { kind: { kitty: true, sgr: true, delay: 0 } },
  xterm: { kind: { kitty: false, sgr: true, delay: 0 } },
  "old mouse": { kind: { kitty: false, sgr: false, delay: 0 } },
  tmux: { kind: { kitty: false, sgr: true, delay: 0 }, tmux: true },
  slow: { kind: { kitty: true, sgr: true, delay: 150 }, pieces: [3, 2] },
  "slow xterm": { kind: { kitty: false, sgr: true, delay: 150 }, pieces: [1, 1] },
  // Longer apart than an Escape waits for what follows it.
  "broken up": { kind: { kitty: false, sgr: true, delay: 0 }, pieces: [1, 25] },
};

const PATIENCE = 15_000;

/** Waits for `ready`, and says whether it came. */
export async function comes(ready: () => boolean, ms = PATIENCE): Promise<boolean> {
  for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(15)) if (ready()) return true;
  return ready();
}

/** A program that writes down every byte it gets. */
export function recorder(file: string, setup: string): string[] {
  return ["/bin/sh", "-c", `stty raw -echo; printf '${setup}ready'; exec cat >'${file}'`];
}

export function clientCommand(
  name: string,
  path: string,
  server: Server,
  session: string,
): string[] {
  return name === "rust"
    ? [resolve(path), "--socket", server.socket, "attach", session]
    : [resolve(path), "attach", server.socket, "--name", session];
}

export const read = (file: string): Buffer =>
  existsSync(file) ? readFileSync(file) : Buffer.alloc(0);

function handOf(outer: Outer, way: Way): Hand {
  const [size, gap] = way.pieces ?? [Number.MAX_SAFE_INTEGER, 0];
  const send = async (text: string): Promise<void> => {
    const bytes = Buffer.from(text, "utf8");
    if (gap === 0 || bytes.length > 4096) return outer.send(bytes);
    for (let at = 0; at < bytes.length; at += size) {
      if (at > 0) await Bun.sleep(gap);
      outer.raw(bytes.subarray(at, at + size));
    }
  };
  const raw = async (text: string): Promise<void> => {
    if (text !== "") outer.raw(Buffer.from(text, "latin1"));
    await Bun.sleep(12);
  };
  const buttons = { press: 0, drag: 32, release: 0, up: 64, down: 65 };
  return {
    async keys(...keys: Key[]) {
      for (const key of keys) {
        await send(outer.bytesOf(key));
        // Few type faster, and an Escape alone is known only by the pause after it.
        await Bun.sleep(40);
      }
    },
    burst: async (...keys) => send(outer.bytesOf(...keys)),
    bytes: send,
    mouse: async (what, x, y) =>
      raw(outer.mouse(buttons[what], x, y, what === "release" ? "m" : "M")),
    async resize(cols, rows) {
      outer.resize(cols, rows);
      await Bun.sleep(60);
    },
    async focus(on) {
      if (outer.modes.has(1004)) await send(on ? "\x1b[I" : "\x1b[O");
      await Bun.sleep(30);
    },
    paste: async (text) =>
      send(outer.modes.has(2004) ? `\x1b[200~${text}\x1b[201~` : text.replaceAll("\n", "\r")),
  };
}

/** How long an Escape was alone at the most, for each client and session that got single bytes. */
const waits = new Map<string, number>();

/** What the pane got of `the`, and how it stood afterwards. */
async function given(
  name: string,
  path: string,
  server: Server,
  session: string,
  way: Way,
  the: Case,
): Promise<string> {
  const file = join(server.dir, `${session}.got`);
  closeSync(openSync(file, "w"));
  server.run("new", "--json", "-s", session, "--", ...recorder(file, the.setup ?? ""));
  const command = clientCommand(name, path, server, session);
  const outer = new Outer(
    way.tmux === true ? inTmux(command, server.dir, session) : command,
    server.env,
    way.kind,
  );
  try {
    if (!(await comes(() => outer.written.includes("ready")))) return "never drew the pane";
    await Bun.sleep(250 + 2 * way.kind.delay);
    // The card of a first attach goes with a key, which it may keep.
    await outer.send("\r");
    await Bun.sleep(150);
    await outer.send("s");
    if (!(await comes(() => read(file).length > 0))) return "took no keys";
    const from = await settled(file);
    outer.alone = 0;
    await the.run(handOf(outer, way));
    if (way.pieces?.[0] === 1) waits.set(`${name} ${session}`, outer.alone);
    const before = await settled(file, way.kind.delay);
    await outer.send("e");
    const ended = await comes(() => read(file).length > before, 6000);
    await settled(file);
    const { cols, rows } = server.screen(session);
    const got = read(file).subarray(from);
    return `${ended ? "" : "[the end did not come] "}${cols}x${rows} ${shown(got)}`;
  } finally {
    outer.close();
    server.run("kill", "--yes", session);
  }
}

/** Bytes to read, or their number and sum when they are many. */
export function shown(bytes: Buffer): string {
  if (bytes.length > 65_536) {
    return `${bytes.length} bytes, ${new Bun.CryptoHasher("sha256").update(bytes).digest("hex").slice(0, 16)}`;
  }
  return JSON.stringify(bytes.toString("latin1")).replaceAll(String.raw`\u001b`, "^[");
}

/** How long `file` is once nothing more is written to it. */
export async function settled(file: string, delay = 0): Promise<number> {
  for (let size = -1; ;) {
    const now = read(file).length;
    if (now === size) return size;
    size = now;
    await Bun.sleep(250 + 2 * delay);
  }
}

/** Every case in every way for both clients; answers the ones that differ. */
export async function outerCheck(
  clients: { readonly rust: string; readonly blood: string },
  only: readonly string[],
  say: (line: string) => void,
): Promise<number> {
  let differ = 0;
  const each = Object.entries(WAYS).map(async ([wayName, way]) => {
    const server = new Server(clients.rust);
    try {
      await server.start();
      let n = 0;
      for (const [caseName, the] of Object.entries(CASES)) {
        const what = `${wayName} · ${caseName}`;
        if (only.length > 0 && !only.some((part) => what.includes(part))) continue;
        n += 1;
        const [rust, blood] = await Promise.all([
          given("rust", clients.rust, server, `r${n}`, way, the),
          given("blood", clients.blood, server, `b${n}`, way, the),
        ]);
        const wrong = RUST.find(([part]) => what.includes(part))?.[1];
        if (rust === blood) say(`same    ${what}  ${rust.slice(0, 300)}`);
        else if (wrong !== undefined) say(`better  ${what}: in Rust ${wrong}\n  blood ${blood}`);
        else {
          differ += 1;
          say(`differs ${what}\n  rust  ${rust}\n  blood ${blood}`);
        }
        const alone = [`rust r${n}`, `blood b${n}`].map((k) => waits.get(k)?.toFixed(0));
        if (alone[0] !== undefined)
          say(`alone   ${what}: rust ${alone[0]} ms, blood ${alone[1]} ms`);
      }
    } finally {
      await server.close();
    }
  });
  await Promise.all(each);
  return differ;
}
