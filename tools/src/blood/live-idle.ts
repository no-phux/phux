// A client that has nothing to do hardly wakes, and still takes another size of its window at once.
import { readFileSync } from "node:fs";
import { Server } from "./live.ts";
import { clientCommand, comes } from "./outer.ts";

/** Longer than a client goes on looking around after something happened. */
const QUIET_MS = 8000;
const WATCH_S = 3;
/** The bar has a clock, which is looked at once a second. */
const MOST_WAKES = 2;

/** What a client answers a terminal with, and no more of what it draws than the end. */
class Glass {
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

function wakes(pid: number): number {
  const status = readFileSync(`/proc/${pid}/status`, "utf8");
  return Number(/^voluntary_ctxt_switches:\s+(\d+)/m.exec(status)?.[1] ?? Number.NaN);
}

export async function idleCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  if (process.platform !== "linux") return;
  const server = new Server(phux);
  try {
    await server.start();
    server.run("new", "--json", "-s", "idle", "--", "/bin/sh", "-c", "echo ready; exec cat");
    const glass = new Glass(
      "blood",
      clientCommand("blood", client, server, "idle"),
      server.env,
      80,
      24,
    );
    try {
      if (!(await comes(() => glass.shows("ready")))) throw new Error("idle: never drew the pane");
      // The card of a first attach goes with a key.
      glass.type("\r");
      await Bun.sleep(QUIET_MS);
      const before = wakes(glass.pid);
      await Bun.sleep(WATCH_S * 1000);
      const each = (wakes(glass.pid) - before) / WATCH_S;
      if (!(each <= MOST_WAKES)) throw new Error(`idle: woke ${each.toFixed(1)} times a second`);
      say(`ok   idle: wakes ${each.toFixed(1)} times a second`);
      glass.forget();
      const from = performance.now();
      glass.resize(100, 30);
      if (!(await comes(() => glass.words().trim() !== "", 500)))
        throw new Error("idle: another size was not drawn in half a second");
      say(`ok   idle: another size is drawn after ${Math.round(performance.now() - from)} ms`);
    } finally {
      await glass.leave();
    }
  } finally {
    await server.close();
  }
}
