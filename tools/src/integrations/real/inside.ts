// Runs in the sandbox: a phux server, one agent in a pane, and a person who
// types into it. Each check is about what phux knows of the agent.
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { appendFileSync, existsSync, mkdirSync, rmSync, symlinkSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { type Agent, agents, command, HOME, PROJECT, write } from "./agents.ts";
import { serveModel } from "./model.ts";

interface Told {
  readonly state?: string;
  readonly agent?: { readonly id: string };
  readonly address?: string | null;
  readonly agent_session?: { readonly native_id: string } | null;
}
type Look<T> = () => T | false | undefined;

// What the tool that it asks for leaves.
const BEGUN = "/work/asked.begun";
const OVER = "/work/asked.over";
const PATIENCE_MS = 40_000;
// What a person may wait longer for an answer when phux hangs.
const HOLDS_UP_MS = 2_500;
let pane = "";
let sessions = 0;
let server: ChildProcess;

function phux(...args: string[]): string {
  return spawnSync("phux", args, { encoding: "utf8" }).stdout;
}

const screen = () => phux("snapshot", pane);
const about = () =>
  (JSON.parse(phux("agent", "show", "--json", pane) || "{}") as { agents?: Told[] }).agents?.[0];
const isOver = () => ["done", "idle"].includes(about()?.state ?? "");
const conversation = () => about()?.agent_session?.native_id;

async function until<T>(what: string, look: Look<T>): Promise<T> {
  const end = Date.now() + PATIENCE_MS;
  for (;;) {
    const found = look();
    if (found !== false && found !== undefined) return found;
    if (Date.now() > end) {
      throw new Error(
        `not in ${PATIENCE_MS / 1000} s: ${what}\n${JSON.stringify(about())}\n${screen()}`,
      );
    }
    await sleep(100);
  }
}

/** It has drawn what it had to draw, and reads what is typed. */
async function quiet(): Promise<void> {
  let before = "";
  let since = Date.now();
  await until("its screen is quiet", () => {
    const now = screen();
    if (now !== before) since = Date.now();
    before = now;
    return Date.now() - since > 1500;
  });
}

async function type(text: string): Promise<void> {
  phux("send-keys", pane, text);
  // A menu of commands opens over what is typed.
  await quiet();
  phux("send-keys", pane, "Enter");
}

async function say(word: string): Promise<void> {
  await type(`say ${word}`);
  await until(`it answers ${word}`, () => screen().includes(`ANSWER ${word}`));
  await until("its turn is over", isOver);
}

const passed = (what: string) => {
  console.log(`ok  ${what}`);
};

async function serve(): Promise<void> {
  server = spawn("phux", ["server"], { stdio: "ignore" });
  await until("a server", () => spawnSync("phux", ["ls"]).status === 0);
}

/** Nothing in it has the time to say goodbye. */
async function killServer(): Promise<void> {
  const over = once(server, "exit");
  server.kill("SIGKILL");
  await over;
}

/** Start it: typed into a shell, or as the program of a pane. */
async function start(name: string, agent: Agent, isTyped: boolean): Promise<void> {
  const program = isTyped ? [] : ["--", name];
  const made: unknown = JSON.parse(phux("new", "--json", "-s", `s${++sessions}`, ...program));
  pane = `@${(made as { terminal_id: number }).terminal_id}`;
  await quiet();
  if (isTyped) await type(name);
  const [asked = agent.ready, ...keys] = agent.trust ?? [];
  await until("it starts", () => [agent.ready, asked].some((text) => screen().includes(text)));
  await quiet();
  if (!screen().includes(asked)) return;
  for (const key of keys) {
    phux("send-keys", pane, key);
    await quiet();
  }
}

interface Entry {
  readonly role: string;
  readonly text: string;
  readonly final: boolean;
}

/** Who reads the pane as a conversation finds what both said, each once. */
async function writesDown(word: string): Promise<void> {
  const told = () => {
    const log = JSON.parse(phux("agent", "log", "--json", pane) || "{}") as {
      records?: { data: { entry?: Entry } }[];
    };
    return (log.records ?? []).flatMap(({ data }) => (data.entry?.final ? [data.entry] : []));
  };
  const said = [`user: say ${word}`, `assistant: ANSWER ${word}`];
  const found = () => told().map((entry) => `${entry.role}: ${entry.text.trim()}`);
  await until("what was said is written down", () => said.every((line) => found().includes(line)));
  const all = found().filter((line) => said.includes(line));
  if (all.length !== said.length) throw new Error(`told more than once: ${all.join(", ")}`);
  passed("what both said is in its session, once");
}

/** It begins, and has another conversation after its command for one. */
async function twoConversations(name: string, agent: Agent): Promise<[string, string]> {
  await say("alpha");
  const first = await until("its conversation", conversation);
  passed(`it is ${name} and has a conversation, ${first}`);
  if (!agent.isSilent?.(join("/work/programs", name))) await writesDown("alpha");
  if (about()?.agent?.id !== name) throw new Error(`it is ${JSON.stringify(about())}`);
  await type(agent.fresh);
  await quiet();
  await say("beta");
  const second = await until("another conversation", () => {
    const now = conversation();
    return now !== first && now;
  });
  passed(`after ${agent.fresh} it has another, ${second}`);
  return [first, second];
}

/** A shorter history is the same conversation, and one from before is that one again. */
async function backTo(first: string, second: string, agent: Agent): Promise<void> {
  await type("/compact");
  await quiet();
  await say("gamma");
  if (conversation() !== second) throw new Error(`/compact changed it to ${conversation()}`);
  passed("after /compact it has the same one");
  await type(agent.before);
  for (const key of ["Down", "Enter"]) {
    await quiet();
    phux("send-keys", pane, key);
  }
  await quiet();
  await say("delta");
  await until("the first conversation", () => conversation() === first);
  passed(`after ${agent.before} it has the first one again`);
}

/**
 * Say yes until `isDone`. An agent says that it asks before it has drawn the
 * question, and takes keys that come fast for pasted text.
 */
async function yes(what: string, isDone: () => boolean): Promise<void> {
  let last = Date.now();
  await until(what, () => {
    if (about()?.state === "blocked" && Date.now() - last > 1000) {
      phux("send-keys", pane, "Enter");
      last = Date.now();
    }
    return isDone();
  });
}

/** A question of its own needs the person, and a yes lets it go on. */
async function asks(isTwo: boolean): Promise<void> {
  for (const mark of [BEGUN, OVER]) rmSync(mark, { force: true });
  await type("run asked");
  await until("it needs the person", () => about()?.state === "blocked");
  passed("its question needs the person");
  await yes("it goes on after the yes", () => existsSync(BEGUN));
  // A 1.x server hears of it when the tool is done.
  if (isTwo) await until("it works", () => about()?.state === "working");
  await until("the tool is done", () => existsSync(OVER));
  await until("its turn is over", isOver);
  passed("after the yes it goes on, and then it is done");
}

async function anotherInside(first: string): Promise<void> {
  await type("run nested");
  await yes("the other one ran", () => existsSync("/work/nested.over"));
  await say("epsilon");
  await until("the pane is still for the one on the screen", () => conversation() === first);
  passed("another one that it ran as a tool did not take the pane");
}

/** The server is killed, and what comes back is the conversation from the screen. */
async function killed(): Promise<void> {
  await killServer();
  await serve();
  await until("what was on the screen is back", () => screen().includes("ANSWER beta"));
  await quiet();
  // OpenCode has the titles of all of them above, which are answers here.
  if (screen().includes("say alpha")) throw new Error(`the first one came back\n${screen()}`);
  passed("after kill -9 of the server the second conversation comes back");
}

/** As it runs by itself: one server for all windows, whose hooks can't tell them apart. */
async function shared(name: string, agent: Agent, isTwo: boolean): Promise<void> {
  console.log("with one server for all its windows:");
  agent.share?.();
  // It says how to start it again only to who asks.
  appendFileSync(`${HOME}/.config/phux/config.toml`, "[restore]\nprogram-resume = true\n");
  await killServer();
  await serve();
  await start(name, agent, true);
  await say("alpha");
  await type("run asked");
  await until("it needs the person", () => about()?.state === "blocked");
  // Its sandbox can't begin in this one, so the tool fails: there is no more to see.
  await yes("its turn is over", isOver);
  passed("its question needs the person, until the yes");
  await leaves(agent);
  if (!isTwo) return;
  await start(name, agent, false);
  await say("alpha");
  await type(agent.fresh);
  await quiet();
  await say("beta");
  await quiet();
  await killed();
}

async function leaves(agent: Agent): Promise<void> {
  await type(agent.quit);
  await until("the pane is nobody's", () => {
    const now = about();
    return now === undefined || (!now.agent_session && now.agent?.id === "unknown");
  });
  passed("when it leaves, the pane is nobody's");
}

/** A person names the pane and starts it there again: the name outlasts it, on the server. */
async function named(name: string, agent: Agent): Promise<void> {
  phux("agent", "set", pane, "--name", "reviewer");
  const isNamed = (id: string) => about()?.address === "%reviewer" && about()?.agent?.id === id;
  await type(name);
  await until("it starts again", () => screen().includes(agent.ready));
  await quiet();
  await say("zeta");
  await until("it is there under the name", () => isNamed(name));
  await type(agent.fresh);
  await quiet();
  await say("eta");
  if (!isNamed(name)) throw new Error(`${agent.fresh} took the name: ${JSON.stringify(about())}`);
  await type(agent.quit);
  await until("it has left, and the name has not", () => isNamed("reviewer"));
  passed("a name that a person gave stays when it starts, begins another one and leaves");
}

/** How long it takes to answer three prompts, and to leave, in ms. */
async function takes(typed: string, agent: Agent): Promise<number[]> {
  await type("clear");
  await type(typed);
  await until("it starts again", () => screen().includes(agent.ready));
  await quiet();
  const times: number[] = [];
  const time = async (text: string, isDone: () => boolean): Promise<void> => {
    phux("send-keys", pane, text);
    await quiet();
    const begun = Date.now();
    phux("send-keys", pane, "Enter");
    await until(`${typed}: ${text}`, isDone);
    times.push(Date.now() - begun);
    await quiet();
  };
  for (const word of ["theta", "iota", "kappa"]) {
    await time(`say ${word}`, () => screen().includes(`ANSWER ${word}`));
  }
  await time(agent.quit, () => /^\$ *$/.test(screen().trimEnd().split("\n").at(-1) ?? ""));
  return times;
}

/** A server that takes a connection and says nothing holds it up only for a moment. */
async function hangs(name: string, agent: Agent, socket: string): Promise<void> {
  mkdirSync("/work/hangs");
  const silent = createServer((asks) => asks.unref()).listen(`/work/hangs/${socket}`);
  await once(silent, "listening");
  silent.unref();
  const before = await takes(name, agent);
  const after = await takes(`PHUX_SOCKET=/work/hangs/${socket} ${name}`, agent);
  const said = `three answers and leaving take ${after.join(", ")} ms, and else ${before.join(", ")}`;
  if (after.some((ms, at) => ms - (before[at] ?? 0) > HOLDS_UP_MS)) throw new Error(said);
  passed(`with a server that hangs, ${said}`);
}

async function check(name: string, agent: Agent, socket: string): Promise<void> {
  const isTwo = socket === "phux2.sock";
  await start(name, agent, true);
  const [first, second] = await twoConversations(name, agent);
  await backTo(first, second, agent);
  if (agent.asks !== false) await asks(isTwo);
  await anotherInside(first);
  await leaves(agent);
  if (isTwo) await named(name, agent);
  await hangs(name, agent, socket);
  // Only the server goes on where it was.
  if (isTwo) {
    await start(name, agent, false);
    const [, last] = await twoConversations(name, agent);
    await killed();
    await say("gamma");
    await until("phux knows it again", () => conversation() === last);
    passed("phux knows which one it is");
  }
  if (agent.share !== undefined) await shared(name, agent, isTwo);
}

async function main(
  name = "",
  program = "",
  plugins = "",
  socket = "",
  phuxProgram = "",
): Promise<void> {
  const agent = agents[name];
  if (agent === undefined) throw new Error(`no agent is called ${name}`);
  const model = serveModel();
  mkdirSync(PROJECT, { recursive: true });
  command("phux", `exec ${phuxProgram} "$@"`);
  write(
    `${HOME}/.config/phux/config.toml`,
    `[defaults]
shell = "/bin/sh"
[[plugins]]
manifest = "${plugins}/../plugins/agent-tools/phux-plugin.toml"
`,
  );
  write("/work/asked", `touch ${BEGUN}; sleep 3; touch ${OVER}\n`);
  write(
    "/work/nested",
    `${agent.nested} > /work/nested.out 2>&1 < /dev/null; touch /work/nested.over\n`,
  );
  // phux knows a program by its name, and npm calls one of them opencode.exe.
  const named = join("/work/programs", name);
  mkdirSync(dirname(named));
  symlinkSync(program, named);
  agent.prepare(named, plugins);
  await serve();
  try {
    await check(name, agent, socket);
  } finally {
    server.kill("SIGKILL");
    await model.stop(true);
  }
}

await main(...process.argv.slice(2));
