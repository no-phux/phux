// The proof that a chat can begin at OpenCode's first screen, before there is
// a session: whoever says the first thing, both have it.
import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { type Agent, HOME } from "./agents.ts";
import { type Chat, refusal } from "./chat.ts";
import { client, entries, has, isIdle, opens, same } from "./look.ts";
import {
  about,
  conversation,
  killServer,
  leaves,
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
} from "./pane.ts";

const SERVICE = `${HOME}/.local/state/opencode/service.json`;
/** Longer than phux and OpenCode need to hear of each other. */
const A_WHILE_MS = 1_500;

/** What OpenCode said where it can be reached, and the password that this takes. */
export const service = () =>
  JSON.parse(readFileSync(SERVICE, "utf8")) as { url: string; password: string };

/** Whether OpenCode has that session. */
export async function isThere(session: string): Promise<boolean> {
  const { url, password } = service();
  const headers = { authorization: `Basic ${btoa(`opencode:${password}`)}` };
  const { status } = await fetch(`${url}/api/session/${session}`, { headers });
  if (status !== 200 && status !== 404) throw new Error(`OpenCode says ${status} of ${session}`);
  return status === 200;
}

interface Offered {
  readonly block: string;
  readonly session: string;
}

/** The chat of the first screen is live and empty, and says what will run. */
export async function isOffered(chat: Chat): Promise<Offered> {
  await until("a conversation that is to begin", async () => {
    return (await chat.session())?.status?.detail?.fresh !== undefined;
  });
  await opens(chat);
  same("nothing was said", entries(chat), []);
  same("it names the agent", chat.cut?.state.agent, "build");
  if (!chat.cut?.state.model?.startsWith("m")) {
    throw new Error(`it runs with ${chat.cut?.state.model}`);
  }
  const { block, status } = (await chat.session())!;
  same("it has no conversation", [status?.detail?.native_id, conversation()], [undefined, null]);
  same("nobody is wanted", await chat.needsYou(), 0);
  return { block: block.key, session: status!.detail!.fresh!.id };
}

/** `opencode`, Chat, and a first message there. */
export async function begins(): Promise<Chat> {
  const chat = await client();
  const { block, session } = await isOffered(chat);
  same("OpenCode has no session", await isThere(session), false);
  passed("at its first screen the pane flips to a chat, which is empty");

  await chat.tell("say alpha");
  await until("the TUI has it", () => screen().includes("ANSWER alpha"));
  await until("the chat has it", () => has(chat, "assistant", "ANSWER alpha") && isIdle(chat));
  same("what was said is there", has(chat, "user", "say alpha"), true);
  await until("phux knows the conversation", () => conversation() === session);
  same("it is the same block", (await chat.session())?.block.key, block);
  same("nor did the chat blink", [chat.end, chat.phases.includes("away")], [undefined, false]);
  await say("first");
  await until("the chat has that too", () => has(chat, "assistant", "ANSWER first"));
  passed("what is said there first begins the session, and the TUI goes to it");
  return chat;
}

/** The person has typed half a message in the TUI by then. */
export async function keepsTyped(chat: Chat): Promise<void> {
  await type("/new");
  await isOffered(chat);
  await quiet();
  phux("send-keys", pane, "half a line");
  await until("it is typed", () => screen().includes("half a line"));
  await chat.tell("say whole");
  await until("the TUI goes there", () => screen().includes("ANSWER whole"));
  await until("the chat has it", () => has(chat, "assistant", "ANSWER whole") && isIdle(chat));
  same("half a line was not sent", screen().includes("half a line"), false);
  await type("/new");
  await until("half a line is there again", () => screen().includes("half a line"));
  for (const _ of "half a line") phux("send-keys", pane, "BSpace");
  await until("and is taken away", () => !screen().includes("half a line"));
  passed("half a message in the TUI is not lost when the chat says the first thing");
}

/** The TUI goes away again, or OpenCode can't work where it should: neither leaves a session. */
export async function beginsNothing(agent: Agent): Promise<void> {
  const chat = await client();
  const { session: unused } = await isOffered(chat);
  // The plugin names the TUI's own directory, which was there when that started.
  const id = `ses_${"0".repeat(26)}`;
  const nowhere = {
    id,
    directory: "/tmp/work/gone",
    agent: "build",
    model: { provider: "here", id: "m" },
  };
  const opens = ["agent", "session", "open", pane, "--provider", "opencode"];
  const block = phux(...opens, "--fresh", JSON.stringify(nowhere)).trim();
  await until("that one is offered", async () => {
    return (await chat.session())?.status?.detail?.fresh?.id === id;
  });
  const why = await refusal(() => chat.tell("say no"));
  if (why === undefined) throw new Error("it was said in a directory that is gone");
  same("no session is left", await isThere(id), false);
  phux("agent", "session", "close", block);
  await leaves(agent);
  same("nothing was made", await isThere(unused), false);
  passed(`a first message that OpenCode does not take leaves no session, "${why}"`);
}

/** phux knows which conversation to go on with after the first message, and not before. */
export async function outlasts(name: string, agent: Agent): Promise<void> {
  await start(name, agent, false);
  const chat = await client();
  const { session } = await isOffered(chat);
  await chat.tell("say kept");
  await until("the TUI has it", () => screen().includes("ANSWER kept"));
  await until("phux knows it", () => conversation() === session);
  await sleep(A_WHILE_MS);
  await killServer();
  await serve();
  await until("it is back", () => screen().includes("ANSWER kept"));
  await until("and phux knows it", () => about()?.agent_session?.native_id === session);
  const next = await client();
  await opens(next);
  await until("with what was said", () => has(next, "assistant", "ANSWER kept"));
  passed("after kill -9 of phux the conversation that the chat began comes back");
}
