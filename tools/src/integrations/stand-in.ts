// Stands in for OpenCode 2 where no model may be asked, as in the pictures of the
// desktop app: a program in a pane with one conversation, and the service that a
// phux server asks for it. It has the part of OpenCode's API that phux uses.
//
// What it does for a prompt, from the pane or from the service:
//   ask      asks whether it may push, and says what the answer was
//   count    says one word after the other, until it is stopped
//   restart  its service is away for a while
//   else     says what it heard
//
// With `new` it is at its first screen: the first message begins its session,
// from whichever side that comes.
import { randomBytes } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

type Json = Readonly<Record<string, unknown>>;
type Part = Json & { readonly type: string; text?: string };
type Message = Json & { readonly id: string; readonly type: string; readonly text?: string };

const SESSION = "ses_standin";
const IS_NEW = process.argv[2] === "new";
const FILE = join(process.env["XDG_STATE_HOME"] ?? "", "opencode/service.json");
const AWAY_MS = 6_000;
const WORD_MS = 200;
const WORDS = "one two three four five six seven eight nine ten".split(" ");
const by = { agent: "build", model: { id: "stand-in", providerID: "here" } };
const now = { created: 1, streamed: 1, completed: 1 };

const tool = (id: string, name: string, input: Json, status = "completed"): Part => ({
  type: "tool",
  id,
  name,
  state: { status, input, content: [] },
});
const says = (text: string): Part => ({ type: "text", text });

/** What was said before anybody looked. */
const BEFORE: readonly Message[] = [
  {
    id: "msg_1",
    type: "user",
    text: "The tests of the parser fail since this morning. Find out why and mend it, please.",
  },
  {
    id: "msg_2",
    type: "assistant",
    ...by,
    time: now,
    finish: "stop",
    content: [
      tool("read", "read", { filePath: "src/parser.rs" }),
      tool("grep", "grep", { pattern: "fn next_token" }),
      tool("test", "bash", { command: "cargo test -p parser" }, "error"),
      says(`The lexer drops the **last token** when a line ends without a newline:

\`\`\`rust
if self.at + 1 >= self.text.len() {
    return None;
}
\`\`\`

1. The check is one off, so it goes to \`self.at >= self.text.len()\`.
2. A test now has a line without an end.

More in [the notes](https://example.com/notes).`),
    ],
  },
  { id: "msg_3", type: "user", text: "ship it" },
  {
    id: "msg_4",
    type: "assistant",
    ...by,
    time: now,
    finish: "stop",
    content: [
      tool("edit", "edit", { filePath: "src/parser.rs" }),
      tool("again", "bash", { command: "cargo test -p parser" }),
      says(`| Suite | Before | Now |
|---|---|---|
| parser | 3 failed | 41 passed |

All is **green**.`),
    ],
  },
];

const messages: Message[] = IS_NEW ? [] : [...BEFORE];
let isThere = !IS_NEW;

interface Waiting {
  readonly id: string;
  readonly type: "user";
  readonly payload: { readonly text: string };
}
let inbox: Waiting[] = [];
/** Whoever asks waits for one of these. */
const asked = new Map<
  string,
  { readonly permission: Json; readonly answer: (is: string) => void }
>();
const listeners = new Set<ReadableStreamDefaultController<Uint8Array>>();
let works: AbortController | undefined;
let service: Bun.Server<undefined> | undefined;
let password = "";
let last = BEFORE.length;

/** What goes wrong in here ends it, for whoever runs it to see. */
function ends(error: unknown): never {
  console.error(error);
  process.exit(1);
}

const line = (type: string, data: Json) =>
  new TextEncoder().encode(`data: ${JSON.stringify({ id: "evt", type, data })}\n\n`);

function tells(type: string, data: Json = {}): void {
  for (const one of listeners) one.enqueue(line(type, { sessionID: SESSION, ...data }));
}

/** Take a prompt once, whoever has it and however often it comes. */
function takes(text: string, id = `msg_${randomBytes(16).toString("hex")}`): Waiting {
  begins();
  const item: Waiting = { id, type: "user", payload: { text } };
  const before = messages.find((one) => one.id === id)?.text;
  if (before !== undefined) return { ...item, payload: { text: before } };
  inbox.push(item);
  tells("session.inbox.enqueued", { inboxID: id, item });
  if (works === undefined) worksOff().catch(ends);
  return item;
}

/** There is a session from now on, and phux is told of the first thing in it. */
function begins(): void {
  if (isThere) return;
  isThere = true;
  tells("session.created");
  phux("agent", "emit", ".", "--type", "prompt");
}

async function worksOff(): Promise<void> {
  for (let next = inbox[0]; next !== undefined; next = inbox[0]) {
    inbox = inbox.slice(1);
    messages.push({ id: next.id, type: "user", text: next.payload.text });
    works = new AbortController();
    tells("session.execution.started");
    tells("session.inbox.delivered", { inboxID: next.id });
    console.log(`\n> ${next.payload.text}`);
    await answers(next.payload.text.trim(), works.signal);
    const how = works.signal.aborted ? "interrupted" : "succeeded";
    if (works.signal.aborted) {
      messages.push({ id: `msg_${++last}`, type: "idle", outcome: "interrupted" });
    }
    works = undefined;
    tells(`session.execution.${how}`);
  }
}

async function answers(text: string, stops: AbortSignal): Promise<void> {
  const part = says("");
  const id = `msg_${++last}`;
  const message = { id, type: "assistant", ...by, time: { created: 1 }, content: [part] };
  messages.push(message);
  const of = { assistantMessageID: id, ordinal: 0 };
  tells("session.text.started", of);
  for await (const some of answer(text, message, stops)) {
    part.text += some;
    tells("session.text.delta", { ...of, delta: some });
  }
  message.time = now;
  tells("session.text.ended", { ...of, text: part.text });
  // Not what it is: a script that waits for that waits for the chat.
  console.log("  answered");
}

async function* answer(
  text: string,
  { id, content }: { readonly id: string; readonly content: Part[] },
  stops: AbortSignal,
): AsyncGenerator<string> {
  if (text === "ask") {
    const command = "git push origin main";
    const uses = tool(`call_${++last}`, "bash", { command }, "running");
    content.unshift(uses);
    const source = { type: "tool", messageID: id, id: uses["id"] };
    const is = await may({ resources: [command], save: ["git push *"], source }, stops);
    content[0] = { ...uses, state: { ...(uses["state"] as Json), status: "completed" } };
    if (is !== undefined) yield `You said ${is}.`;
  } else if (text === "count") {
    for (let at = 0; !stops.aborted; at += 1) {
      yield `${WORDS[at % WORDS.length]} `;
      await sleep(WORD_MS);
    }
  } else {
    yield `Heard: ${text}.`;
    if (text === "restart")
      setTimeout(() => {
        isAway().catch(ends);
      }, WORD_MS);
  }
}

/** Ask whether `what` may run. Nobody answers when it is stopped. */
async function may(what: Json, stops: AbortSignal): Promise<string | undefined> {
  const id = `per_${++last}`;
  const permission = { id, sessionID: SESSION, action: "bash", ...what };
  const { promise, resolve } = Promise.withResolvers<string | undefined>();
  stops.addEventListener("abort", () => resolve(undefined));
  asked.set(id, { permission, answer: resolve });
  tells("permission.asked", permission);
  const is = await promise;
  asked.delete(id);
  tells("permission.replied", { requestID: id });
  return is;
}

const data = (value: unknown) => Response.json({ data: value });
const no = (status: number, message: string) => Response.json({ message }, { status });

const session = () => ({
  id: SESSION,
  title: IS_NEW ? "A new one" : "The parser's tests",
  location: { directory: process.cwd() },
  ...by,
});

const reads: Readonly<Record<string, () => Response>> = {
  "/api/info": () => Response.json({ version: "2.6.7" }),
  "/api/event": () => {
    let mine: ReadableStreamDefaultController<Uint8Array>;
    const start = (controller: typeof mine) => {
      mine = controller;
      listeners.add(mine);
      mine.enqueue(line("server.connected", {}));
    };
    const stream = new ReadableStream({ start, cancel: () => void listeners.delete(mine) });
    return new Response(stream, { headers: { "content-type": "text/event-stream" } });
  },
  "/api/session/active": () => data(works === undefined ? {} : { [SESSION]: { type: "running" } }),
  [`/api/session/${SESSION}`]: () => data(session()),
  [`/api/session/${SESSION}/inbox`]: () => data(inbox),
  [`/api/session/${SESSION}/form`]: () => data([]),
  [`/api/session/${SESSION}/permission`]: () =>
    data(Array.from(asked.values(), ({ permission }) => permission)),
  [`/api/session/${SESSION}/message`]: () =>
    Response.json({ data: messages.toReversed(), cursor: {} }),
};

async function does(path: string, incoming: Request): Promise<Response> {
  if (path === "/api/session") {
    begins();
    return data(session());
  }
  if (!isThere) return no(404, "Session not found");
  if (path.endsWith("/prompt")) {
    const { id, text } = (await incoming.json()) as { id: string; text: string };
    return data(takes(text, id));
  }
  if (path.endsWith("/interrupt")) {
    const interrupted = works !== undefined;
    works?.abort();
    return Response.json({ interrupted });
  }
  const question = asked.get(path.split("/").at(-2) ?? "");
  if (question === undefined) return no(404, "That is not asked.");
  question.answer(((await incoming.json()) as { decision: string }).decision);
  return new Response(null, { status: 204 });
}

function serves(incoming: Request): Response | Promise<Response> {
  if (incoming.headers.get("authorization") !== `Basic ${btoa(`opencode:${password}`)}`) {
    return no(401, "Authentication required");
  }
  const { pathname } = new URL(incoming.url);
  if (incoming.method === "POST") return does(pathname, incoming);
  if (!isThere && pathname.startsWith(`/api/session/${SESSION}`)) {
    return no(404, "Session not found");
  }
  const message = messages.find((one) => pathname.endsWith(`/message/${one.id}`));
  if (message !== undefined) return data(message);
  return reads[pathname]?.() ?? no(404, "Not found");
}

/** Serve, and say where in the file that OpenCode has for that. */
function opens(): void {
  password = randomBytes(16).toString("hex");
  service = Bun.serve({ port: 0, hostname: "127.0.0.1", idleTimeout: 0, fetch: serves });
  mkdirSync(dirname(FILE), { recursive: true, mode: 0o700 });
  const url = `http://127.0.0.1:${service.port}`;
  const said = { id: "stand-in", version: "2.6.7", url, pid: process.pid, password };
  writeFileSync(FILE, JSON.stringify(said), { mode: 0o600 });
}

async function isAway(): Promise<void> {
  rmSync(FILE);
  for (const one of listeners) one.close();
  listeners.clear();
  await service?.stop(true);
  await sleep(AWAY_MS);
  opens();
}

function phux(...args: string[]): void {
  const { success, stderr } = Bun.spawnSync(["phux", ...args]);
  if (!success) throw new Error(`phux ${args.join(" ")}: ${stderr.toString()}`);
}

opens();
const fresh = {
  id: SESSION,
  directory: process.cwd(),
  agent: by.agent,
  model: { provider: by.model.providerID, id: by.model.id },
};
const its = IS_NEW ? ["--fresh", JSON.stringify(fresh)] : ["--native-id", SESSION];
phux("agent", "session", "open", "--provider", "opencode", ...its, ".");
console.log("opencode stands ready");
for await (const typed of createInterface({ input: process.stdin })) takes(typed);
rmSync(FILE, { force: true });
process.exit(0);
