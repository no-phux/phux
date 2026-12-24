// The Blood client doing one thing thousands of times: what it holds afterwards. A leak grows by the
// same amount with every repeat, and what it only had to fill once stops growing.
import { appendFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server } from "./live.ts";
import { clientCommand, comes } from "./outer.ts";
import { Glass, LETTERS, sample, slope } from "./soak.ts";

const CONFIG = `[defaults]
shell = "/bin/sh"
[keybindings.global]
"F2" = { action = "popup", command = "echo in-the-popup; read x" }
`;
const F2 = "\x1bOQ";
/** Drawn by nothing but the pane the client starts in, which is full of it, so that some of it comes
 * back from under whatever covered it. */
const HOME = "ÞÞÞ";
const PROMPT = "ðð";

interface Desk {
  readonly server: Server;
  readonly glass: Glass;
  readonly visitor: () => Glass;
}

const see = async (glass: Glass, text: string, what: string): Promise<void> => {
  if (!(await comes(() => glass.shows(text), 20_000)))
    throw new Failure(`never saw ${what}, but: ${glass.words()}`);
};

/** Everything sent before is dealt with once a letter is back. It is taken away again, so that the
 * pane's history does not grow, and another is typed each time: the same one in the same frame would
 * change nothing that is drawn. */
async function answers(glass: Glass, turn: number): Promise<void> {
  for (let tries = 0; tries < 10; tries++) {
    const back = await glass.echo(LETTERS[(turn + tries) % LETTERS.length] ?? "é");
    glass.type("\x15");
    if (back !== undefined) return;
  }
  throw new Failure("the client no longer answers");
}

/** Runs `command` in one shell, whose history is full after a few times. */
async function prints(glass: Glass, turn: number, command: string): Promise<void> {
  if (turn === 0) {
    glass.forget();
    glass.type("\x01c");
    await see(glass, PROMPT, "the shell");
  }
  // Never the mark of last time: of that a part can stand where it is wanted.
  const mark = turn % 2 === 0 ? "Æ" : "Œ";
  glass.forget();
  glass.type(`${command}; echo ${mark}''${mark}\r`);
  await see(glass, mark + mark, "the end of the output");
}

export const ACTIONS: Record<string, (desk: Desk, turn: number) => Promise<void>> = {
  // For comparison: only what every repeat does anyway.
  nothing: async () => {},
  tab: async ({ glass }) => {
    glass.forget();
    glass.type("\x01c");
    await see(glass, PROMPT, "the new tab");
    glass.forget();
    glass.type("exit\r");
    await see(glass, HOME, "the first tab again");
  },
  popup: async ({ glass }) => {
    glass.forget();
    glass.type(F2);
    await see(glass, "in-the-popup", "the popup");
    glass.forget();
    glass.type("\r");
    await see(glass, HOME, "what was under the popup");
  },
  split: async ({ glass }) => {
    glass.forget();
    glass.type("\x01%");
    await see(glass, PROMPT, "the other half");
    glass.forget();
    glass.type("exit\r");
    await see(glass, HOME, "the whole pane again");
  },
  resize: async ({ glass }, turn) => {
    const [cols, rows] = turn % 2 === 0 ? [100, 30] : [160, 48];
    glass.resize(cols ?? 160, rows ?? 48);
  },
  visitor: async ({ visitor }) => {
    const other = visitor();
    await see(other, HOME, "the pane in a second client");
    if (!(await other.leave())) throw new Failure("a second client did not detach");
  },
  burst: async ({ glass }, turn) => prints(glass, turn, "seq 1 5000"),
  // Another colour and other wide letters in each line.
  colours: async ({ glass }, turn) =>
    prints(
      glass,
      turn,
      `for i in $(seq 250); do printf '\\033[38;2;%d;%d;9;4m漢字 é %s\\033[0m\\n' $i ${turn % 256} $i; done`,
    ),
  restart: async ({ server, glass }) => {
    await server.stop("SIGKILL");
    await server.start();
    if (server.panes("work").length === 0) fill(server);
    await see(glass, HOME, "the pane after the server came back");
  },
};

function fill(server: Server): void {
  const pane = [
    "/bin/sh",
    "-c",
    `for i in $(seq 60); do echo '${`${HOME} `.repeat(30)}'; done; exec cat`,
  ];
  if (server.run("ls", "-q").split("\n").includes("work"))
    server.run("spawn", "--json", "--session", "work", "--", ...pane);
  else server.run("new", "--json", "-s", "work", "--", ...pane);
}

export interface Count {
  readonly turns: number;
  /** KiB that only the client holds. */
  readonly own: number;
}

/** Bytes a repeat adds, by the second half alone: the first still fills what is kept once. */
export function each(counts: readonly Count[]): number {
  const half = counts.slice(Math.floor(counts.length / 2));
  return slope(half.map(({ turns, own }) => [turns, own * 1024]));
}

/** Does `action` for `seconds`, and measures about thirty times. */
export async function repeat(
  client: string,
  phux: string,
  action: string,
  seconds: number,
  file: string,
): Promise<Count[]> {
  const act = ACTIONS[action];
  if (act === undefined) throw new Failure(`no such action: ${action}`);
  const server = new Server(phux);
  server.env["PS1"] = `${PROMPT} `;
  writeFileSync(join(server.env["XDG_CONFIG_HOME"] ?? "", "phux/config.toml"), CONFIG);
  const open = (): Glass =>
    new Glass("blood", clientCommand("blood", client, server, "work"), server.env, 160, 48);
  let glass: Glass | undefined;
  const counts: Count[] = [];
  try {
    await server.start();
    fill(server);
    glass = open();
    await see(glass, HOME, "the pane");
    // The card of a first attach goes with a key.
    glass.type("\r");
    const desk: Desk = { server, glass, visitor: open };
    const began = performance.now();
    let next = began;
    for (let turn = 0; performance.now() - began < seconds * 1000; turn++) {
      await act(desk, turn);
      await answers(glass, turn);
      if (glass.exited) throw new Failure(`the client ended after ${turn} times`);
      if (performance.now() < next) continue;
      next += (seconds * 1000) / 30;
      await Bun.sleep(150);
      const count = { turns: turn + 1, own: sample(glass.pid).own };
      counts.push(count);
      appendFileSync(file, `${JSON.stringify({ action, ...count })}\n`);
    }
    return counts;
  } finally {
    if (glass?.exited === false) await glass.leave();
    await server.close();
  }
}
