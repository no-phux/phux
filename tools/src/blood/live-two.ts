// Drives the Blood client against a throwaway server of protocol 2.0. Its splits are made by the
// Rust client of 2.0, and what both draw of a pane is compared.
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { Server, until } from "./live.ts";

const OURS = "ours";
const RUST = "rust";

/** The three programs of 2.0 that this is about. */
export interface Two {
  readonly client: string;
  readonly server: string;
  readonly rust: string;
}

export async function twoCheck(two: Two, phux: string, say: (line: string) => void): Promise<void> {
  // Each client runs in a pane of this 1.x server, which says what is on its screen.
  const desk = new Server(phux);
  const dir = mkdtempSync(join(tmpdir(), "bphux2-"));
  const home = join(dir, "server");
  mkdirSync(home, { mode: 0o700 });
  const boot = (): Bun.Subprocess =>
    Bun.spawn([resolve(two.server), "--dir", home, "--name", "here"], {
      env: desk.env,
      stdio: ["ignore", "ignore", "ignore"],
    });
  let server = boot();
  const stop = async (signal: "SIGTERM" | "SIGKILL"): Promise<void> => {
    server.kill(signal);
    await server.exited;
  };
  const socket = join(home, "phux2.sock");
  const text = (on = OURS): string => desk.screen(on).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", OURS, ...sent);
  const rust = (...sent: string[]): void => void desk.run("send-keys", RUST, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n--- bphux\n${text()}\n--- phux2-attach\n${text(RUST)}`);
    }
    say(`ok  ${what}`);
  };
  /** The rows of the screen, left (0) or right (1) of the divider. */
  const half = (side: 0 | 1): string[] =>
    desk.screen(OURS).lines.map((line) => line.split("│").at(side === 0 ? -2 : -1) ?? "");
  const right = (): string[] => half(1);
  const divided = (): boolean =>
    desk.screen(OURS).lines.filter((line) => line.split("│").length > 2).length > 12;
  const pidFile = join(dir, "client.pid");
  const start = (): void =>
    keys(
      `clear; sh -c 'echo $$ >${pidFile}; exec ${resolve(two.client)} attach ${socket} --name work'; echo rc=$?`,
      "Enter",
    );
  const left = (status: number): boolean =>
    text().includes(`rc=${status}`) && !text().includes("+ session");
  /** Panes and tabs that this client opens, sizes, names, moves and closes. */
  const changes = async (): Promise<void> => {
    // Typed at once, so it comes before the pane does.
    keys("C-a", '"');
    keys("echo do''wn", "Enter");
    await step("a split opens, and what was typed ahead is in it", () =>
      right().some((line) => line.trim() === "down"),
    );
    await step("the Rust client has it too", () => text(RUST).includes("down"));
    const rows = (): number => {
      keys("clear; stty size", "Enter");
      return Number(
        [
          ...right()
            .join("\n")
            .matchAll(/^(\d+) \d+/gm),
        ].at(-1)?.[1] ?? 0,
      );
    };
    let high = 0;
    await step("it is half as high", () => (high = rows()) > 5 && high < 14);
    keys("C-a", "K");
    await step("its divider moves up", () => rows() > high + 3);
    keys("C-a", "x");
    await step("closing it asks first", () => /close|kill|end/i.test(text()));
    keys("y");
    await step("and then it is gone", () => rows() > 20);
    keys("C-a", "c");
    keys("echo ta''b", "Enter");
    await step("a tab opens with the keyboard", () => /^.*│\s*tab\s*$/m.test(text()) && !divided());
    keys("C-a", ",");
    await step("a name is asked for", () => /rename/i.test(text()));
    keys("C-u", "extra", "Enter");
    await step(
      "both clients show it",
      () => text().includes("1 extra") && text(RUST).includes("extra"),
    );
    keys("C-a", "<");
    await step("it moves to the front", () => text().includes("0 extra"));
    keys("C-a", "X");
    await step("closing a tab asks too", () => /close|kill|end/i.test(text()));
    keys("y");
    await step("and leaves the other one", () => !text().includes("extra") && divided());
  };
  try {
    // The server takes the shell from the account. Whichever it is asks nothing and says "$ ".
    for (const file of [".zshrc", ".bashrc"]) {
      writeFileSync(join(desk.dir, "home", file), "PS1='$ '\n");
    }
    await desk.start();
    for (const name of [OURS, RUST]) desk.run("new", "--json", "-s", name, "--", "/bin/sh");
    keys("tty", "Enter");
    await step("a terminal to draw on", () => /\/dev\/[a-z0-9/]+/.test(text()));
    const tty = /\/dev\/[a-z0-9/]+/.exec(text())?.[0] ?? "";
    const flag = process.platform === "darwin" ? "-f" : "-F";
    const size = (cols: number, rows: number): string =>
      capture(["stty", flag, tty, "cols", `${cols}`, "rows", `${rows}`]);

    start();
    await step("the client makes a session and shows it", () => text().includes("+ session"));
    keys("Enter");
    keys("stty size; echo fir''st", "Enter");
    await step("typing reaches its shell", () => /^\W*first/m.test(text()));
    rust(`clear; ${resolve(two.rust)} --dir ${home} --session work`, "Enter");
    await step("the Rust client shows the same", () => text(RUST).includes("first"));
    rust("C-a", "%");
    await step("a split made there is here too", () => divided());
    rust("echo sec''ond", "Enter");
    await step("with what is in it", () => right().some((line) => line.includes("second")));
    keys("echo le''ft", "Enter");
    await step("the keyboard stayed here", () => half(0).some((line) => line.includes("left")));
    keys("C-a", "l");
    keys("echo ri''ght", "Enter");
    await step("and goes right", () => right().some((line) => line.includes("right")));
    desk.run("paste", OURS, "echo pas''ted");
    keys("Enter");
    await step("a paste reaches that program", () =>
      right().some((line) => line.startsWith("pasted")),
    );
    const cells = (): number => {
      keys("clear; stty size", "Enter");
      return Number(/^\d+ (\d+)/m.exec(right().join("\n"))?.[1] ?? 0);
    };
    let before = 0;
    await step("its terminal is as wide as its half", () => {
      before = cells();
      return before > 20 && before < 60;
    });
    size(70, 19);
    await step("a smaller window makes it narrower", () => cells() < before);
    size(80, 24);
    await step("and the old one as it was", () => cells() === before);
    keys("C-a", "z");
    await step("zoom fills the tab", () => !divided());
    keys("C-a", "z");
    await step("and gives it back", () => divided());
    await changes();
    keys("C-a", "d");
    await step("detach gives the terminal back and exits 0", () => left(0));
    keys("stty -a", "Enter");
    await step(
      "which is cooked again",
      () => /(^| )icanon/m.test(text()) && /(^| )echo /m.test(text()),
    );

    start();
    await step("attached again, all of it is there", () => divided() && text().includes("left"));
    await stop("SIGKILL");
    await step("a server that dies is said to be gone", () => text().includes("trying again"));
    server = boot();
    await step(
      "and is attached to again when it returns",
      () => !text().includes("trying again") && text().includes("+ session") && divided(),
    );
    await step("its programs ended with it, and it says so", () => text().includes("Press Enter"));
    await step("what they showed last is still there", () => text().includes("left"));
    keys("Enter");
    await step("Enter starts one again", () =>
      half(0)
        .concat(right())
        .some((line) => line.trim() === "$"),
    );
    keys("echo ba''ck", "Enter");
    await step("typing works again", () => /back/.test(text()));
    process.kill(Number(readFileSync(pidFile, "utf8")), "SIGTERM");
    await step("SIGTERM gives the terminal back", () => left(143));
  } finally {
    await stop("SIGTERM");
    await desk.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
