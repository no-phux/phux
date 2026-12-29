// What a check of the chat looks at: the clients, and what they have.
import { spawnSync } from "node:child_process";
import { Chat } from "./chat.ts";
import { pane, screen, until } from "./pane.ts";

/** All clients that there were, for what they were sent. */
export const clients: Chat[] = [];

export async function client(onlyLooks = false): Promise<Chat> {
  const chat = await Chat.of(pane, onlyLooks);
  clients.push(chat);
  return chat;
}

export function same(what: string, found: unknown, wanted: unknown): void {
  const [is, should] = [JSON.stringify(found), JSON.stringify(wanted)];
  if (is !== should) throw new Error(`${what}: ${is}, and not ${should}\n${screen()}`);
}

export const entries = (chat: Chat) => chat.cut?.entries ?? [];
export const has = (chat: Chat, role: string, text: string) =>
  entries(chat).some((one) => one.role === role && one.text === text);
export const isIdle = (chat: Chat) =>
  chat.cut?.state.phase === "live" && chat.cut.state.busy !== true;

/** The terminal's one conversation can be shown as a chat, and is. */
export async function opens(chat: Chat): Promise<void> {
  await until("phux offers the chat", async () => {
    const detail = (await chat.session())?.status?.detail;
    return detail?.talk !== undefined && detail.talk.why === undefined;
  });
  await chat.open();
  await until("the chat is live", () => chat.cut?.state.phase === "live");
}

export const asked = (chat: Chat, what: string) =>
  until(`the chat has the question of ${what}`, async () => (await chat.asks())[0]);
export const asksNothing = async (chat: Chat) => (await chat.asks()).length === 0;
export const isAnswered = (chat: Chat) => until("no question is open", () => asksNothing(chat));

export function runs(program: string, ...args: string[]): void {
  const { status, stderr } = spawnSync(program, args, { encoding: "utf8" });
  if (status !== 0) throw new Error(`${program} ${args.join(" ")}: ${stderr}`);
}
