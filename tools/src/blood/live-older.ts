// The part of the live check about a pane's history, which comes after its screen: all of it is there,
// also after a resize, and in place while the program goes on writing.
import { join, resolve } from "node:path";
import { writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";

const DESK = "desk";
const WORK = "work";
const LINES = 8000;

export async function olderCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const work = new Server(phux);
  const lines = (): readonly string[] => desk.screen(DESK).lines;
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n${lines().join("\n")}`);
    }
    say(`ok  ${what}`);
  };
  const numbers = (): number[] =>
    lines()
      .flatMap((line) => line.match(/row (\d+) of it/)?.[1] ?? [])
      .map(Number);
  // From `first` on, each once.
  const runs = (first: number): boolean => {
    const seen = numbers();
    return seen.length > 5 && seen.every((n, i) => n === first + i);
  };
  try {
    for (const server of [desk, work]) {
      const config = join(server.env["XDG_CONFIG_HOME"] ?? "", "phux/config.toml");
      writeFileSync(config, '[defaults]\nshell = "/bin/sh"\n');
      await server.start();
    }
    const more = join(work.dir, "more");
    const program = `seq -f 'row %.0f of it' 1 ${LINES}; while [ ! -e ${more} ]; do sleep 0.1; done; seq -f 'row %.0f of it' ${LINES + 1} ${LINES + 500}; exec cat`;
    work.run("new", "--json", "-s", WORK, "--", "/bin/sh", "-c", program);
    await until("the lines to be written", () =>
      work.screen(WORK).lines.some((line) => line.includes(`row ${LINES} of it`)),
    );
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    keys(`${resolve(client)} attach ${work.socket} --name ${WORK}`, "Enter");
    // The program writes on while the older lines come.
    await until("the pane", () => numbers().includes(LINES));
    writeFileSync(more, "");
    await step("output goes on while older lines come", () => numbers().includes(LINES + 500));
    keys("Enter");
    await Bun.sleep(500);
    keys("C-a", "[");
    keys("g");
    await step("the oldest line is there", () => runs(1));
    keys("q");
    await step("and the newest again after it", () => numbers().at(-1) === LINES + 500);
    // The sidebar goes, which resizes the pane.
    keys("C-a", "b");
    await Bun.sleep(1500);
    keys("C-a", "[");
    keys("g");
    await step("and still there once the pane is another size", () => runs(1));
    keys("q");
  } finally {
    await desk.close();
    await work.close();
  }
}
