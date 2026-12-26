// The part of the live check about a popup whose exit the server had no room to send. It says only
// that something was lost, and the client has to find out what.
import { writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";
import { relay } from "./live-relay.ts";

const DESK = "desk";
const WORK = "work";
const EVENT = 0xb3;
/** An event about who controls a terminal: its tag, then the first bytes of its length. */
const CONTROL = Buffer.from([8, 0, 0, 0]);
/** An EVENT with a JOURNAL_GAP that names no numbers. */
const GAP = Buffer.from([0, 0, 0, 9, EVENT, 2, 4, 5, 0x0b, 0, 0, 0, 0]);

const CONFIG = `[defaults]
shell = "/bin/sh"
[keybindings.prefix-table]
"E" = { action = "popup", command = "echo failing; exit 7" }
"T" = { action = "popup", command = "true" }
"L" = { action = "popup", command = "sleep 1; exit 3" }
`;

/** Whether the frame says that a program ended. */
function tellsAnEnd(frame: Buffer): boolean {
  const at = frame.indexOf(CONTROL, 5);
  // The last byte of the length, and then the state the terminal is in.
  return frame[4] === EVENT && at > 0 && frame[at + 5] === 2;
}

export async function gapCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const work = new Server(phux);
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  let lost = 0;
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  ${what}`);
  };
  try {
    writeFileSync(join(desk.dir, "CONFIG/phux/config.toml"), CONFIG);
    await desk.start();
    await work.start();
    work.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    const socket = join(work.dir, "gap");
    const listener = await relay(socket, work.socket, () => ({
      up: (data) => data,
      down(frame) {
        if (!tellsAnEnd(frame)) return frame;
        lost += 1;
        return GAP;
      },
    }));
    try {
      keys(`clear; ${resolve(client)} attach ${socket} --name ${WORK}`, "Enter");
      await until("the client to attach", () => text().includes("+ session"));
      await until("the card of a first attach", () => text().includes("Your session is live"));
      keys("Enter");
      await Bun.sleep(500);
      for (const [key, status] of [
        ["E", 7],
        ["L", 3],
      ] as const) {
        keys("C-a", key);
        await step(`a popup whose exit ${status} was lost says so`, () =>
          new RegExp(`exited ${status}[^]*any key|any key[^]*exited ${status}`).test(text()),
        );
        keys("q");
        await until("a key to close it", () => !text().includes("any key"));
      }
      keys("C-a", "T");
      await until("the third exit to be lost", () => lost >= 3);
      await Bun.sleep(1500);
      keys("echo back-$((1+1))", "Enter");
      await step("and one that succeeded gives the keys back", () => text().includes("back-2"));
    } finally {
      listener.close();
    }
  } finally {
    await desk.close();
    await work.close();
  }
}
