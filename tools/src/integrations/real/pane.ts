// A phux server in the sandbox, and a person who types into one pane of it.
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { setTimeout as sleep } from "node:timers/promises";
import type { Agent } from "./agents.ts";

export interface Told {
  readonly state?: string;
  readonly agent?: { readonly id: string };
  readonly address?: string | null;
  readonly agent_session?: { readonly native_id: string } | null;
}
type Found<T> = T | false | undefined;
export type Look<T> = () => Found<T> | Promise<Found<T>>;

const PATIENCE_MS = 40_000;
let sessions = 0;
let server: ChildProcess;
/** The pane that the person types into: that of the last {@link start}. */
export let pane = "";

/** What a phux command prints. */
export function phux(...args: string[]): string {
  return spawnSync("phux", args, { encoding: "utf8" }).stdout;
}

export const screen = () => phux("snapshot", pane);
export const about = () =>
  (JSON.parse(phux("agent", "show", "--json", pane) || "{}") as { agents?: Told[] }).agents?.[0];
export const isOver = () => ["done", "idle"].includes(about()?.state ?? "");
export const needsPerson = () => about()?.state === "blocked";
export const conversation = () => about()?.agent_session?.native_id;

export async function until<T>(what: string, look: Look<T>): Promise<T> {
  const end = Date.now() + PATIENCE_MS;
  for (;;) {
    const found = await look();
    if (found !== false && found !== undefined) return found;
    if (Date.now() > end) {
      throw new Error(
        `not in ${PATIENCE_MS / 1000} s: ${what}\n${JSON.stringify(about())}\n${screen()}`,
      );
    }
    await sleep(100);
  }
}

export const passed = (what: string) => {
  console.log(`ok  ${what}`);
};

/** It has drawn what it had to draw, and reads what is typed. */
export async function quiet(): Promise<void> {
  let before = "";
  let since = Date.now();
  await until("its screen is quiet", () => {
    const now = screen();
    if (now !== before) since = Date.now();
    before = now;
    return Date.now() - since > 1500;
  });
}

export async function type(text: string): Promise<void> {
  phux("send-keys", pane, text);
  // A menu of commands opens over what is typed.
  await quiet();
  phux("send-keys", pane, "Enter");
}

export async function say(word: string): Promise<void> {
  await type(`say ${word}`);
  await until(`it answers ${word}`, () => screen().includes(`ANSWER ${word}`));
  await until("its turn is over", isOver);
}

export async function serve(): Promise<void> {
  server = spawn("phux", ["server"], { stdio: "ignore" });
  await until("a server", () => spawnSync("phux", ["ls"]).status === 0);
}

/** Nothing in it has the time to say goodbye. */
export async function killServer(): Promise<void> {
  if (server.exitCode !== null || server.signalCode !== null) return;
  const over = once(server, "exit");
  server.kill("SIGKILL");
  await over;
}

/** Start it: typed into a shell as `line`, or as the program of a pane. */
export async function start(
  name: string,
  agent: Agent,
  isTyped: boolean,
  line = name,
): Promise<void> {
  const program = isTyped ? [] : ["--", name];
  const made: unknown = JSON.parse(phux("new", "--json", "-s", `s${++sessions}`, ...program));
  pane = `@${(made as { terminal_id: number }).terminal_id}`;
  await quiet();
  if (isTyped) await type(line);
  const [asked = agent.ready, ...keys] = agent.trust ?? [];
  await until("it starts", () => [agent.ready, asked].some((text) => screen().includes(text)));
  await quiet();
  if (!screen().includes(asked)) return;
  for (const key of keys) {
    phux("send-keys", pane, key);
    await quiet();
  }
}

/**
 * Say yes until `isDone`. An agent says that it asks before it has drawn the
 * question, and takes keys that come fast for pasted text.
 */
export async function yes(what: string, isDone: () => boolean): Promise<void> {
  let last = Date.now();
  await until(what, () => {
    if (needsPerson() && Date.now() - last > 1000) {
      phux("send-keys", pane, "Enter");
      last = Date.now();
    }
    return isDone();
  });
}

/** It ends, and the pane is a shell again that no agent has. */
export async function leaves(agent: Agent): Promise<void> {
  await type(agent.quit);
  await until("the pane is nobody's", () => {
    const now = about();
    return now === undefined || (!now.agent_session && now.agent?.id === "unknown");
  });
  passed("when it leaves, the pane is nobody's");
}
