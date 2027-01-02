// The proof that a pane of OpenCode flips: one live session, which a person has
// on the screen of its TUI and in the chat of a client at the same time.
import {
  existsSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { type Agent, PROJECT } from "./agents.ts";
import { type Ask, type Chat, operation, refusal } from "./chat.ts";
import {
  begins,
  beginsNothing,
  isOffered,
  isThere,
  keepsTyped,
  outlasts,
  service,
} from "./first.ts";
import {
  asked,
  asksNothing,
  client,
  clients,
  entries,
  has,
  isAnswered,
  isIdle,
  opens,
  runs,
  same,
} from "./look.ts";
import { CLEAN, counted } from "./model.ts";
import {
  conversation,
  isOver,
  leaves,
  pane,
  passed,
  phux,
  quiet,
  say,
  screen,
  start,
  type,
  until,
  yes,
} from "./pane.ts";

const BEGUN = "/tmp/work/asked.begun";
const PERMISSION = "ermission required";
/** phux lets go of a conversation this long after the last one looked. */
const LETS_GO_MS = 30_000;

async function streams(chat: Chat): Promise<void> {
  const all = counted("slow");
  await type("count slow");
  await until("a part of the answer", () =>
    entries(chat).some((one) => one.text.startsWith("slow0 slow1") && one.text !== all),
  );
  same("it works", chat.cut?.state.busy, true);
  await until("the whole answer", () => has(chat, "assistant", all) && isIdle(chat));
  if (chat.added < 3) throw new Error(`text came ${chat.added} times on its own`);
  passed("a prompt from the TUI is in the chat while it is answered");
}

async function tells(chat: Chat): Promise<void> {
  const id = operation();
  const first = await chat.tell("say beta", id);
  same("the same one again is the same entry", await chat.tell("say beta", id), first);
  await until("the TUI has it", () => screen().includes("ANSWER beta"));
  await until("the chat has it", () => has(chat, "assistant", "ANSWER beta") && isIdle(chat));
  const said = entries(chat).filter((one) => one.text === "say beta");
  same(
    "it is there once",
    said.map((one) => [one.id, one.role]),
    [[first, "user"]],
  );
  passed("what is said in the chat is on the TUI's screen, and once when it is sent twice");
}

async function answersHere(chat: Chat): Promise<void> {
  rmSync(BEGUN, { force: true });
  await chat.tell("run asked");
  const ask = await asked(chat, "a command");
  await until("the TUI asks too", () => screen().includes(PERMISSION));
  same("the pane and its conversation want the person once", await chat.needsYou(), 1);
  same("the chat's yes is taken", await chat.answer(ask, "once"), "Taken");
  await until("the TUI asks no more", () => !screen().includes(PERMISSION));
  await until("the command runs", () => existsSync(BEGUN));
  same("a second answer comes too late", await tooLate(chat, ask), true);
  await isAnswered(chat);
  await until("its turn is over", () => isIdle(chat));
  same("nobody is wanted", await chat.needsYou(), 0);
  passed("a permission that is given in the chat closes the TUI's question");
}

/** A question that is gone, or one that was answered, takes no answer. */
async function tooLate(chat: Chat, ask: Ask): Promise<boolean> {
  let verdict = "";
  const why = await refusal(async () => {
    verdict = await chat.answer(ask, "once");
  });
  return why !== undefined || verdict === "TooLate";
}

async function answersThere(chat: Chat): Promise<void> {
  await type("run asked");
  await asked(chat, "a command");
  await until("the TUI asks", () => screen().includes(PERMISSION));
  await yes("no question is open", () => asksNothing(chat));
  await until("its turn is over", () => isIdle(chat));
  passed("a permission that is given in the TUI closes the chat's question");
}

/** A yes is given to all of what is asked, so all of it is there to read. */
async function readsAll(chat: Chat): Promise<void> {
  const file = `${PROJECT}/note.txt`;
  writeFileSync(file, "before\n");
  await chat.tell("change after");
  const change = await asked(chat, "a change");
  for (const line of ["note.txt", "\n-before", "\n+after"]) {
    if (!change.body?.includes(line)) throw new Error(`no ${line} in\n${change.body}`);
  }
  same("the change can be answered", change.answerable, true);
  same("nothing is changed yet", readFileSync(file, "utf8"), "before\n");
  same("the chat's yes is taken", await chat.answer(change, "once"), "Taken");
  await until("the file is changed", () => readFileSync(file, "utf8").includes("after"));
  await until("its turn is over", () => isIdle(chat));

  await chat.tell("clean note");
  const clean = await asked(chat, "a command of two parts");
  same("it is there whole", clean.body, `Directory: ${PROJECT}\n\n${CLEAN}`);
  same("the command can be answered", clean.answerable, true);
  same("the chat's no is taken", await chat.answer(clean, "reject"), "Taken");
  await isAnswered(chat);
  await until("its turn is over", () => isIdle(chat));
  same("nothing was removed", existsSync(file), true);
  passed("a permission shows the diff of a change, and a whole command with its directory");
}

async function chooses(chat: Chat): Promise<void> {
  await chat.tell("ask tint");
  const ask = await asked(chat, "the agent");
  await until("the TUI asks too", () => screen().includes("Which colour"));
  same("the chat's choice is taken", await chat.answer(ask, "Blue"), "Taken");
  await until("its turn is over", () => isIdle(chat));
  const tool = entries(chat).findLast((one) => one.tool?.name === "question")?.tool;
  same("the agent has the answer", [tool?.status, tool?.output.includes("Blue")], ["ok", true]);
  passed("a question of the agent is answered in the chat");
}

async function helps(chat: Chat): Promise<void> {
  rmSync(BEGUN, { force: true });
  await chat.tell("send asked");
  const ask = await asked(chat, "a subagent");
  same("the chat's yes is taken", await chat.answer(ask, "once"), "Taken");
  await until("the command runs", () => existsSync(BEGUN));
  await until("its turn is over", () => isIdle(chat));
  await chat.tell("send asked");
  await asked(chat, "a subagent");
  same("there is something to stop", await chat.stop(), true);
  await isAnswered(chat);
  await until("all of it has ended", () => isIdle(chat));
  await until("the TUI too", () => isOver() && !screen().includes(PERMISSION));
  passed("a subagent's permission is answered in the chat, and a stop ends it too");
}

async function stops(chat: Chat): Promise<void> {
  await chat.tell("count long");
  const isPartial = () => entries(chat).some((one) => one.text.startsWith("long0 long1"));
  await until("a part of the answer", isPartial);
  same("there is something to stop", await chat.stop(), true);
  await until("it has ended", () => isIdle(chat));
  await until("the TUI too", isOver);
  same("the end never came", has(chat, "assistant", counted("long")), false);
  same("there is nothing more to stop", await chat.stop(), false);
  await type("count more");
  await until("another answer", () => entries(chat).some((one) => one.text.startsWith("more0")));
  for (let press = 0; press < 2; press += 1) phux("send-keys", pane, "Escape");
  await until("the TUI's stop ends it in the chat", () => isIdle(chat));
  passed("a stop ends the turn in both");
}

/** What the chat says will run is what runs, whatever the TUI has chosen for its own line. */
async function plans(chat: Chat): Promise<void> {
  const chosen = async (name: string) => {
    phux("send-keys", pane, "S-Tab");
    await until(`the TUI's line has ${name}`, () => screen().includes(`${name} · `));
  };
  const said = chat.cut?.state.agent;
  await chosen("Plan");
  same("the chat's line is as it was", chat.cut?.state.agent, said);
  await chat.tell("say chi");
  await until("it answers", () => has(chat, "assistant", "ANSWER chi") && isIdle(chat));
  same("and that is what ran", chat.cut?.state.agent, said);
  await say("psi");
  await until("the TUI's plan ran", () => chat.cut?.state.agent?.toLowerCase() === "plan");
  await chosen("Build");
  await say("omega");
  await until("the TUI's build ran", () => chat.cut?.state.agent === said);
  passed("the chat names the agent that will run, also when the TUI has chosen another");
}

async function switches(chat: Chat): Promise<void> {
  const first = conversation();
  await type("/new");
  await until("the first one is gone", () => chat.end !== undefined);
  const { session } = await isOffered(chat);
  await say("gamma");
  await until("the offer is gone", () => chat.end !== undefined);
  await opens(chat);
  await until("the new one is there", () => has(chat, "assistant", "ANSWER gamma"));
  same("and nothing of the first", has(chat, "user", "say alpha"), false);
  same("what was offered was never made", await isThere(session), false);
  await type("/sessions");
  for (const key of ["Down", "Enter"]) {
    await quiet();
    phux("send-keys", pane, key);
  }
  await until("the first one is back", () => conversation() === first);
  await opens(chat);
  await until("with what was said", () => has(chat, "assistant", "ANSWER alpha"));
  passed("the chat goes with the TUI to a new conversation, and to one from before");
}

/** Nobody looks for a while, with a question open. */
async function reopens(chat: Chat): Promise<void> {
  await chat.tell("run asked");
  const old = await asked(chat, "a command");
  chat.hide();
  await sleep(LETS_GO_MS + 2_000);
  const waiting = (await chat.asks()).map((ask) => ask.id);
  same("it is in the list though no chat is open", waiting, [old.id]);
  await chat.open();
  const again = await asked(chat, "the same command");
  same("it is the same question", again.id, old.id);
  const before = { ...again, revision: again.revision - 1 };
  same("an answer to what was shown before is too late", await tooLate(chat, before), true);
  same("one to this is taken", await chat.answer(again, "once"), "Taken");
  await until("its turn is over", () => isIdle(chat));
  passed(
    "a question waits in the list after the chat was closed for a while, and is there again in it",
  );
}

/** Who may only look, and who is not the one at the keyboard. */
async function others(chat: Chat): Promise<void> {
  const looks = await client(true);
  await chat.tell("run asked");
  const ask = await asked(chat, "a command");
  for (const act of [
    () => looks.open(),
    () => looks.tell("say no"),
    () => looks.stop(),
    () => looks.answer(ask, "once"),
  ]) {
    same("one who only looks may not", await refusal(act), "not_allowed");
  }
  const other = await client();
  await other.holds("Take");
  for (const act of [
    () => chat.tell("say no"),
    () => chat.stop(),
    () => chat.answer(ask, "once"),
  ]) {
    same("another one has the keyboard", await refusal(act), "held");
  }
  await other.holds("Release");
  same("nobody has it now", await chat.answer(ask, "once"), "Taken");
  await until("its turn is over", () => isIdle(chat));
  same("nothing came of it", has(chat, "user", "say no"), false);
  passed("who only looks sees no chat and does nothing in it, nor does one without the keyboard");
}

/** OpenCode's own server begins again, and then that of phux. Returns the chat there is then. */
async function restarts(chat: Chat): Promise<Chat> {
  const before = JSON.stringify(entries(chat));
  const { cuts } = chat;
  runs("opencode", "service", "restart");
  await until("the chat is live again", () => chat.cuts > cuts && isIdle(chat));
  same("it has all that it had", JSON.stringify(entries(chat)) === before, true);
  if (!chat.phases.includes("away")) throw new Error("it never said that it was away");
  runs("phux", "upgrade");
  await until("phux begins again", () => !chat.wire.isOpen);
  const next = await client();
  await opens(next);
  same("it has all that it had", JSON.stringify(entries(next)) === before, true);
  await next.tell("say again");
  await until("it answers", () => screen().includes("ANSWER again"));
  passed("the chat comes back whole after OpenCode's server and phux began again");
  return next;
}

/** The process that the terminal of the pane is for now, once it is OpenCode. */
function tui(): number {
  for (const pid of readdirSync("/proc").filter((name) => /^\d+$/.test(name))) {
    const stat = existsSync(`/proc/${pid}/stat`) ? readFileSync(`/proc/${pid}/stat`, "utf8") : "";
    const [, program = "", rest = ""] = /\((.*)\) \S (.*)/.exec(stat) ?? [];
    const [, group, , , foreground] = rest.split(" ");
    if (program === "opencode" && group === pid && foreground === pid) return Number(pid);
  }
  throw new Error("no TUI is there");
}

/** It had no time to say that its conversation is not on the screen any more. */
async function dies(chat: Chat, agent: Agent): Promise<void> {
  const pid = tui();
  const terminal = readlinkSync(`/proc/${pid}/fd/0`);
  const old = (await chat.session())?.block.key;
  process.kill(pid, "SIGKILL");
  await until("it is dead", () => !existsSync(`/proc/${pid}`));
  same("a shell is told nothing", await refusal(() => chat.tell("say no")), "refused");
  // What it leaves is a terminal that nobody can type into.
  writeFileSync(terminal, "\u001Bc");
  runs("sh", "-c", `stty sane < ${terminal}`);
  await type("opencode");
  await until("another one starts", () => screen().includes(agent.ready));
  await until(
    "the old conversation is gone",
    async () => (await chat.session())?.block.key !== old,
  );
  await isOffered(chat);
  await leaves(agent);
  passed("after kill -9 of the TUI nothing is said to what it left, nor by the next one");
}

/** One with a server of its own, which nobody else can reach. */
async function alone(chat: Chat, agent: Agent): Promise<void> {
  await type("opencode --standalone");
  await until("it starts", () => screen().includes(agent.ready));
  const why = await until("phux says why", async () => {
    return (await chat.session())?.status?.detail?.talk?.why;
  });
  await chat.open();
  await until("there is no chat", () => chat.end === why);
  same("nor was there one", chat.cut, undefined);
  same("nothing is said to it", await refusal(() => chat.tell("say no")), "refused");
  await quiet();
  await say("delta");
  same("nor later", (await chat.session())?.status?.detail?.talk?.why, why);
  await leaves(agent);
  passed(`with a server of its own it can't be shown, "${why}"`);
}

function filesIn(folder: string): string[] {
  const all = readdirSync(folder, { recursive: true, withFileTypes: true });
  return all.filter((one) => one.isFile()).map((one) => join(one.parentPath, one.name));
}

/** OpenCode's password stays in the server: no client gets it, and nothing keeps it. */
function secret(password: string): void {
  const words = [password, btoa(`opencode:${password}`).replace(/=+$/, "")];
  const isTold = (bytes: Buffer) => words.some((word) => bytes.includes(word));
  const kept = filesIn("/tmp/work").filter((file) => file.includes("/phux"));
  const audits = kept.filter((file) => file.endsWith("/audit.jsonl"));
  if (!audits.some((file) => readFileSync(file).includes("tell"))) {
    throw new Error(`no audit has what was said in the chat: ${kept.join(" ")}`);
  }
  same(
    "files with the password",
    kept.filter((file) => isTold(readFileSync(file))),
    [],
  );
  const got = clients.map(({ wire }) => Buffer.concat(wire.bytes));
  same("clients that got the password", got.filter(isTold).length, 0);
  passed("OpenCode's password is in nothing that phux sent or wrote down");
}

/** What each client shows, for whoever has to find out why a check failed. */
function shown(): string {
  const all = clients.map(({ wire, end, phases, cut }) =>
    JSON.stringify({
      isOpen: wire.isOpen,
      end,
      phases,
      state: cut?.state,
      last: cut?.entries.at(-1),
    }),
  );
  return `the clients, the newest last:\n${all.join("\n")}`;
}

/** All of it, for an agent whose conversation phux can show. */
export async function talks(name: string, agent: Agent): Promise<void> {
  console.log("in the TUI and in the chat:");
  try {
    await flips(name, agent);
  } catch (error) {
    console.log(shown());
    throw error;
  }
}

async function flips(name: string, agent: Agent): Promise<void> {
  await start(name, agent, true);
  const chat = await begins();
  const { password } = service();
  await streams(chat);
  await tells(chat);
  await answersHere(chat);
  await answersThere(chat);
  await readsAll(chat);
  await chooses(chat);
  await helps(chat);
  await stops(chat);
  await plans(chat);
  await switches(chat);
  await reopens(chat);
  await others(chat);
  const next = await restarts(chat);
  await keepsTyped(next);
  await dies(next, agent);
  await alone(next, agent);
  await start(name, agent, true);
  await beginsNothing(agent);
  await outlasts(name, agent);
  secret(password);
}
