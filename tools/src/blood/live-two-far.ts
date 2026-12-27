// The Blood client on a 2.0 server of another machine. `phux attach --ssh` keeps the link and the
// client talks to a socket of phux's. The ssh here is a script that runs the far end of the link on
// this machine and leaves its process id, so that the link can stall and break.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";

const PANE = "far";
/** How it starts: a narrow terminal breaks the line further on. */
const LOST = "Keys typed as";

/** Refuses the QUIC listener, which a 2.0 server does not have, and carries what is asked next. */
const ssh = (phux: string, socket: string, pid: string): string => `#!/bin/sh
for last in "$@"; do
  case "$last" in
    -G) echo "hostname 127.0.0.1"; exit 0 ;;
    check) exit 1 ;;
    -N) exit 0 ;;
  esac
done
case "$last" in
  *stdio-bridge*) echo $$ >'${pid}'; exec '${phux}' stdio-bridge --socket '${socket}' ;;
esac
exit 1
`;

export async function twoFarCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  desk.againByHand();
  const dir = mkdtempSync(join(tmpdir(), "bphux2-"));
  const home = join(dir, "server");
  mkdirSync(home, { mode: 0o700 });
  const [pidFile, script] = [join(dir, "link.pid"), join(dir, "ssh")];
  writeFileSync(script, ssh(resolve(phux), join(home, "phux2.sock"), pidFile), { mode: 0o755 });
  const boot = (): Bun.Subprocess =>
    Bun.spawn([resolve(phux), "--socket", join(home, "phux2.sock"), "server", "--no-seed"], {
      env: desk.env,
      stdio: ["ignore", "ignore", "ignore"],
    });
  let server = boot();
  const text = (): string => desk.screen(PANE).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", PANE, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  far: ${what}`);
  };
  const link = (): number => Number(readFileSync(pidFile, "utf8"));
  /** Breaks the link and waits for the next one. */
  const cut = async (): Promise<void> => {
    const old = link();
    process.kill(old, "SIGKILL");
    await until("another link", () => link() !== old);
  };
  const shown = (line: string): boolean => new RegExp(`(^|│)\\s*${line}\\s*$`, "m").test(text());
  /** What is typed as the link breaks is lost, so it is typed until it runs. */
  const typed = async (what: string, command: string, line: string): Promise<void> => {
    let last = 0;
    await step(what, () => {
      if (Date.now() - last > 1500) {
        keys(command, "Enter");
        last = Date.now();
      }
      return shown(line);
    });
  };
  try {
    for (const file of [".zshrc", ".bashrc"]) {
      writeFileSync(join(desk.dir, "home", file), "PS1='$ '\n");
    }
    await desk.start();
    await until("the server of the other machine", () => existsSync(join(home, "phux2.sock")));
    desk.run("new", "--json", "-s", PANE, "--", "/bin/sh");
    const env = `PHUX_BLOOD_TUI='${resolve(client)}' PHUX_SSH='${script}'`;
    keys(`clear; ${env} '${resolve(phux)}' attach --ssh far; echo rc=$?`, "Enter");
    await step("a session on another machine", () => text().includes("+ session"));
    keys("Enter");
    keys("kept=yes; echo fir''st", "Enter");
    await step("typing reaches its shell", () => shown("first"));
    keys("C-a", '"');
    keys("echo be''low", "Enter");
    await step("a split, with what was typed ahead", () => shown("below"));
    keys("C-a", "k");

    await cut();
    await typed("a broken link is made again", "echo $kept-aga''in", "yes-again");
    if (text().includes(LOST)) throw new Failure(`nothing was lost\n${text()}`);

    process.kill(link(), "SIGSTOP");
    keys("echo go''ne", "Enter");
    // Nothing shows that a client sent a key into a link that stalls.
    await Bun.sleep(500);
    await cut();
    keys("; echo ne''ver", "Enter");
    await step("keys that went into a stalled link are said to be lost", () =>
      text().includes(LOST),
    );
    await typed("and typing works", "echo $kept-af''ter", "yes-after");
    if (text().includes("go''ne") || shown("gone")) throw new Failure(`sent again\n${text()}`);
    if (shown("never")) throw new Failure(`the end of a command ran without its start\n${text()}`);

    server.kill("SIGKILL");
    await server.exited;
    await step("a server that dies is said to be gone", () => text().includes("trying again"));
    server = boot();
    await step(
      "and is attached to again when it returns",
      () => !text().includes("trying again") && text().includes("Press Enter"),
    );
    keys("C-a", "d");
    await step("detach exits 0", () => text().includes("rc=0") && !text().includes("+ session"));
  } finally {
    server.kill("SIGTERM");
    await server.exited;
    await desk.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
