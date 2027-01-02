// Runs in the sandbox: a phux server, one agent in a pane, and a person who
// types into it. Each check is about what phux knows of the agent.
import { once } from "node:events";
import { appendFileSync, existsSync, mkdirSync, rmSync, symlinkSync } from "node:fs";
import { createServer } from "node:net";
import { dirname, join } from "node:path";
import { type Agent, agents, command, HOME, PROJECT, write } from "./agents.ts";
import { serveModel } from "./model.ts";
import { talks } from "./talk.ts";
import {
  about,
  conversation,
  isOver,
  killServer,
  leaves,
  needsPerson,
  pane,
  passed,
  phux,
  quiet,
  say,
  screen,
  serve,
  start,
  type,
  until,
  yes,
} from "./pane.ts";

// What the tool that it asks for leaves.
const BEGUN = "/tmp/work/asked.begun";
const OVER = "/tmp/work/asked.over";
// What a person may wait longer for an answer when phux hangs.
const HOLDS_UP_MS = 2_500;

/** It begins, and has another conversation after its command for one. */
async function twoConversations(name: string, agent: Agent): Promise<[string, string]> {
  await say("alpha");
  const first = await until("its conversation", conversation);
  passed(`it is ${name} and has a conversation, ${first}`);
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

/** A question of its own needs the person, and a yes lets it go on. */
async function asks(isTwo: boolean): Promise<void> {
  for (const mark of [BEGUN, OVER]) rmSync(mark, { force: true });
  await type("run asked");
  await until("it needs the person", needsPerson);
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
  await yes("the other one ran", () => existsSync("/tmp/work/nested.over"));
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
  await until("it needs the person", needsPerson);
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
  mkdirSync("/tmp/work/hangs");
  const silent = createServer((asks) => asks.unref()).listen(`/tmp/work/hangs/${socket}`);
  await once(silent, "listening");
  silent.unref();
  const before = await takes(name, agent);
  const after = await takes(`PHUX_SOCKET=/tmp/work/hangs/${socket} ${name}`, agent);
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
  part = "",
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
  write("/tmp/work/asked", `touch ${BEGUN}; sleep 3; touch ${OVER}\n`);
  write(
    "/tmp/work/nested",
    `${agent.nested} > /tmp/work/nested.out 2>&1 < /dev/null; touch /tmp/work/nested.over\n`,
  );
  // phux knows a program by its name, and npm calls one of them opencode.exe.
  const named = join("/tmp/work/programs", name);
  mkdirSync(dirname(named));
  symlinkSync(program, named);
  agent.prepare(named, plugins);
  await serve();
  try {
    await (part === "chat" ? talks(name, agent) : check(name, agent, socket));
  } finally {
    await killServer();
    await model.stop(true);
  }
}

await main(...process.argv.slice(2));
