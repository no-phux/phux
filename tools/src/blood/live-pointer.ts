// The part of the live check that needs a terminal of our own: what a mouse does, what reaches the
// clipboard, and first-run guidance. The bytes the client writes are played into a phux pane to
// read the screen they make.
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until, type Screen } from "./live.ts";

const WORK = "work";
const COLS = 80;
const ROWS = 24;

/** The client on a terminal of ours, attached to `server`. */
class Own {
  #bytes: Uint8Array[] = [];
  #child: Bun.Subprocess;
  #drawn = 0;

  constructor(
    client: string,
    readonly server: Server,
    readonly desk: Server,
  ) {
    this.#child = Bun.spawn([resolve(client), "attach", server.socket, "--name", WORK], {
      env: { ...server.env, TERM: "xterm-256color" },
      terminal: {
        cols: COLS,
        rows: ROWS,
        data: (_, bytes) => void this.#bytes.push(bytes.slice()),
      },
    });
  }

  type(text: string): void {
    this.#child.terminal?.write(text);
  }

  /** Everything the client wrote so far. */
  sent(): string {
    return Buffer.concat(this.#bytes).toString();
  }

  /** Presses `button` at a cell and lets it go; with `to`, dragged there. */
  click(at: readonly [number, number], button = 0, to = at): void {
    const report = (code: number, [x, y]: readonly [number, number], end: string): void =>
      this.type(`\x1b[<${code};${x + 1};${y + 1}${end}`);
    report(button, at, "M");
    if (to !== at) report(button + 32, to, "M");
    if (button < 64) report(button, to, "m");
  }

  /** The screen the client has drawn. */
  async screen(): Promise<Screen> {
    const name = `drawn-${this.#drawn++}`;
    const path = join(this.desk.dir, name);
    writeFileSync(path, Buffer.concat(this.#bytes));
    // Reset after it too: a shell without line editing would keep the modes it turned on.
    const reset = String.raw`printf '\033c'`;
    // The title comes behind the picture, so a screen that has it has all of the picture.
    const drawn = String.raw`cat ${path}; printf '\033]2;${name}\a'`;
    this.desk.run("send-keys", "desk", `${reset}; ${drawn}; read x; ${reset}`, "Enter");
    let screen = this.desk.screen("desk");
    await until("the screen to be read", () => {
      screen = this.desk.screen("desk");
      return screen.title === name;
    });
    this.desk.run("send-keys", "desk", "Enter");
    return screen;
  }

  /** Waits until the drawn screen has `text`, and answers its cell. */
  async find(text: string): Promise<readonly [number, number]> {
    let lines: readonly string[] = [];
    for (let tries = 0; tries < 12; tries++) {
      lines = (await this.screen()).lines;
      const y = lines.findIndex((line) => line.includes(text));
      const line = lines[y];
      if (line !== undefined) return [Array.from(line.slice(0, line.indexOf(text))).length, y];
      await Bun.sleep(200);
    }
    throw new Failure(`${JSON.stringify(text)} was never drawn:\n${lines.join("\n")}`);
  }

  async leave(): Promise<void> {
    this.type("\x01d");
    await until("the client to leave", () => this.#child.exitCode !== null);
  }

  stop(): void {
    this.#child.kill();
  }
}

export async function pointerCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const server = new Server(phux);
  const desk = new Server(phux);
  const stage = (): string =>
    readFileSync(join(server.env["XDG_STATE_HOME"] ?? "", "phux/onboarding.json"), "utf8");
  let own: Own | undefined;
  try {
    await desk.start();
    await server.start();
    // The terminal answers what the client asks of it. An echo of that would land in the picture.
    const quiet = "stty -echo; exec /bin/sh";
    desk.run("new", "--json", "-s", "desk", "--", "/bin/sh", "-c", quiet);
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    const step = async (what: string, ready: () => boolean): Promise<void> => {
      await until(what, ready);
      say(`ok  ${what}`);
    };
    const panes = (): string[] => server.panes(WORK);
    const cols = (index: number): number => server.screen(panes()[index] ?? "none").cols;
    const has = (index: number, text: string): boolean =>
      server.screen(panes()[index] ?? "none").lines.includes(text);

    own = new Own(client, server, desk);
    await own.find("Your session is live");
    say("ok  the first attach says how to leave");
    own.type("echo through\r");
    await step("and the key that closes it is typed", () => has(0, "through"));
    await own.leave();
    await step("the first detach is remembered", () => stage().includes("detached-once"));
    own = new Own(client, server, desk);
    await own.find("Welcome back");
    await step("and the return is greeted once", () => stage().includes("complete"));

    own.type("clear; printf 'copy%s\\n' this\r");
    await until("a line to copy", () => has(0, "copythis"));
    // The shipped keys: copy mode, the line above the prompt, all of it, yank.
    for (const key of ["\x01[", "k", "0", "v", "$", "y"]) own.type(key);
    const terminal = own;
    const copy = Buffer.from("copythis").toString("base64");
    await step("copy mode puts a line on the clipboard", () =>
      terminal.sent().includes(`\x1b]52;c;${copy}\x07`),
    );

    const clipboard = `${resolve(phux)} clipboard`;
    const piped = Buffer.from("piped").toString("base64");
    own.type(`clear; printf piped | ${clipboard} copy && echo gone$((1+1))\r`);
    await step("so does a program with phux clipboard", () => terminal.sent().includes(piped));
    await until("the program to hear of it", () => has(0, "gone2"));
    own.type(`clear; ${clipboard} paste || echo refused$((1+1))\r`);
    await step("and hears that it may not read it", () => has(0, "refused2"));

    own.type("\x01|");
    await until("a split", () => panes().length === 2);
    own.type("clear; seq 1 60\r");
    await until("lines", () => has(1, "60"));
    const [left] = await own.find("$ ");
    own.click([left + 5, 8]);
    own.type("echo clicked\r");
    await step("a click moves the focus", () => has(0, "clicked"));
    const before = cols(0);
    // Before the drag: a 1.x server draws a pane of another size anew, and what was scrolled up to
    // then is lost. A 2.0 server keeps it.
    for (let turns = 0; turns < 3; turns++) own.click([left + before + 8, 8], 64);
    await own.find("33");
    say("ok  the wheel scrolls the pane under it");
    own.click([left + before, 10], 0, [left + before - 5, 10]);
    await step("a divider is dragged", () => cols(0) < before - 2);
    own.click([left + 5, 8], 2);
    const half = cols(0);
    own.click(await own.find("Zoom"));
    await step("a menu row is clicked", () => cols(0) > half + 9);
    own.type("\x01z");
    await until("the split again", () => cols(0) < half + 9);
    // A notice covers the end of the bar for a while.
    let plus = -1;
    for (let tries = 0; plus < 0 && tries < 12; tries++) {
      await Bun.sleep(500);
      plus = ((await own.screen()).lines[0] ?? "").indexOf(" +  ");
    }
    own.click([plus + 1, 0]);
    await step("the bar's + opens a tab", () => panes().length === 3);
    await own.leave();
  } finally {
    own?.stop();
    await server.close();
    await desk.close();
  }
}
