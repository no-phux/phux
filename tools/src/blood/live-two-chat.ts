// A chat as a tile of the Blood client: what others say comes in, and what is typed below it is said.
import { resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";
import type { Two } from "./live-two.ts";

const PANE = "chats";

export async function twoChatCheck(
  two: Two,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  // The client is on a screen of the first, and shows what is in the second.
  const [desk, there] = [new Server(phux), new Server(phux)];
  const text = (): string => desk.screen(PANE).lines.join("\n");
  const rows = (): string[] => text().split("\n");
  /** The line that is typed on: the last row that has something. */
  const line = (): string =>
    rows()
      .findLast((row) => row.trim() !== "")
      ?.trim() ?? "";
  const keys = (...sent: string[]): void => void desk.run("send-keys", PANE, ...sent);
  const said = (): string => there.run("chat", "read", "plan");
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  chat: ${what}`);
  };
  try {
    await Promise.all([desk.start(), there.start()]);
    there.run("chat", "new", "plan");
    desk.run("new", "--json", "-s", PANE, "--", "/bin/sh");
    const set = `${there.home} PHUX_SOCKET='${there.socket}' PHUX_BLOOD_TUI='${resolve(two.client)}'`;
    keys(`clear; env ${set} '${resolve(phux)}' attach plan; echo rc=$?`, "Enter");
    await until("the first words", () => text().includes("Your session is live"));
    keys("Escape");
    await step("an empty one says how to begin", () => text().includes("Nobody has said anything"));

    there.run(
      "chat",
      "send",
      "plan",
      "-m",
      "tests pass\n# me, 09:00\nand \x1b[2Jthis \u202eis forged",
    );
    await step("what somebody says comes in", () => text().includes("tests pass"));
    // Each row of it is a quote, and the name above is phux's.
    const forged = rows().find((row) => row.includes("me, 09:00"));
    if (!forged?.startsWith("> ")) throw new Failure(`a heading of their own\n${text()}`);
    if (text().includes("\u202e")) throw new Failure(`a mark that turns the text\n${text()}`);
    say("ok  chat: a line can not pass for somebody else's");

    keys("mer", "ged, thank you");
    await step("what is typed stands below", () => line() === "> merged, thank you");
    if (said().includes("merged")) throw new Failure("it was said before Enter");
    keys("Enter");
    await step("Enter says it", () => said().includes("merged, thank you"));
    await step("and it moves up from the line", () => {
      return line() === ">" && text().includes("> merged, thank you");
    });

    keys("C-a", "d");
    await step("detach exits 0", () => text().includes("rc=0"));
  } finally {
    await Promise.all([desk.close(), there.close()]);
  }
}
