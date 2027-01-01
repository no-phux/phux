// What a probe is, and the first steps they share.
import { eventually, expect, until, type Client } from "./rig.ts";

export interface Probe {
  /** What of phux's terminal UI it tries: actions, settings, frames, overlays, widgets, input. */
  readonly covers: readonly string[];
  /** The shell line of the session's first pane; a plain shell without it. */
  readonly seed?: string;
  readonly config?: string;
  /** What the server's own `config.toml` says besides its shell. */
  readonly server?: string;
  readonly run: (c: Client) => Promise<void>;
}

/** The pane that gets what is typed now. */
export async function focused(c: Client, token: string): Promise<string> {
  c.line(`echo ${token}`);
  return until(
    async () => {
      for (const pane of await c.server.panes(c.session)) {
        if (`\n${await c.server.text(pane)}\n`.includes(`\n${token}\n`)) return pane;
      }
      return undefined;
    },
    `${token} to reach a pane`,
    { show: c.screen },
  );
}

/** Waits until `want` is the pane that gets what is typed. */
export async function reaches(c: Client, token: string, want: string, what: string): Promise<void> {
  let turn = 0;
  await eventually(async () => {
    expect((await focused(c, turn++ === 0 ? token : `${token}-${turn}`)) === want, what);
  });
}

/** Waits until the client has stopped drawing. */
async function quiet(c: Client): Promise<void> {
  let before = -1;
  await until(async () => {
    await Bun.sleep(100);
    const now = c.wrote().length;
    const still = now === before;
    before = now;
    return still;
  }, "the client to finish drawing");
}

/** Does something the client answers by drawing, and waits for the whole answer. */
export async function answered(c: Client, act: () => Promise<void> | void): Promise<void> {
  await quiet(c);
  const before = c.wrote().length;
  await act();
  await until(() => c.wrote().length > before, "the client to draw an answer", { show: c.screen });
  await quiet(c);
}

/** Has a program run in `pane` that takes an answer. At a shell's prompt a question does not stay. */
export async function listens(c: Client, pane: string): Promise<void> {
  await c.server.run(
    "send-keys",
    pane,
    "sh -c 'echo listens; while read -r x; do eval \"$x\"; done'",
    "Enter",
  );
  await until(async () => (await c.server.text(pane)).includes("\nlistens"), "a program to run");
}

/** Asks at `pane` from outside, then opens the question with a prefix key once the client has it. */
export async function asked(c: Client, pane: string): Promise<void> {
  await listens(c, pane);
  await c.server.run("ask", pane, "--suggest", "yes", "--suggest", "no", "Paint it?");
  await eventually(async () => {
    await c.leader("q");
    const shown = async (): Promise<boolean> => {
      const screen = await c.screen();
      return screen.includes("Paint it?") && screen.includes("yes");
    };
    await until(shown, "the question and its answers", { within: 2, show: c.screen });
  });
}

/** Waits for the shell, and types through whatever greets a first attach. */
export async function ready(c: Client): Promise<string> {
  await c.sees("$");
  return focused(c, "ready");
}

export async function has(c: Client, panes: number): Promise<void> {
  await until(async () => (await c.server.panes(c.session)).length === panes, `${panes} panes`, {
    show: c.screen,
  });
}

/** Splits the pane with a prefix key: the first pane, then the new one. */
export async function split(c: Client, key: string): Promise<[string, string]> {
  const first = await ready(c);
  await c.leader(key);
  await has(c, 2);
  const second = (await c.server.panes(c.session)).find((pane) => pane !== first) ?? "";
  await until(async () => (await c.server.text(second)).includes("$"), "a shell in the new pane");
  return [first, second];
}

/** Waits until the pane's width satisfies `holds`. */
export async function width(
  c: Client,
  pane: string,
  holds: (cols: number) => boolean,
  what: string,
): Promise<void> {
  await until(async () => holds((await c.server.screen(pane)).cols), what, { show: c.screen });
}

/** Opens a second tab with a prefix key and returns its pane. */
export async function secondTab(c: Client): Promise<string> {
  await c.leader("c");
  await until(async () => (await c.server.tabs(c.session)) === 2, "a second tab", {
    show: c.screen,
  });
  await c.loses("ready");
  return focused(c, "tab-two");
}

/** A clean end: status 0, the terminal's modes and its first screen back. */
export async function cleanEnd(c: Client): Promise<void> {
  const { status, cooked } = await c.ended();
  expect(status === 0, `exit status 0, not ${status}:\n${await c.screen()}`);
  await gaveBack(c, cooked);
}

export async function gaveBack(c: Client, cooked: boolean): Promise<void> {
  expect(cooked, "the terminal's modes to be restored");
  expect(!(await c.screen()).includes("ready"), "the alternate screen to be left");
}
