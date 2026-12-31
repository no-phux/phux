// A tile of what runs on another computer, and that one in the list of sessions, in the Blood client
// on a server that has linked it. The ssh here runs the far end of the link on this machine.
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { Server, until } from "./live.ts";

const PANE = "tiles";

export async function serverTilesCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const dir = mkdtempSync(join(tmpdir(), "bphux2-"));
  const [near, far, config] = [join(dir, "near"), join(dir, "far"), join(dir, "config")];
  for (const made of [near, far, join(config, "phux")]) {
    mkdirSync(made, { mode: 0o700, recursive: true });
  }
  const socket = (home: string): string => join(home, "phux2.sock");
  const ssh = join(dir, "ssh");
  const bridge = `exec '${resolve(phux)}' stdio-bridge --socket '${socket(far)}'`;
  writeFileSync(ssh, `#!/bin/sh\n${bridge}\n`, { mode: 0o755 });
  writeFileSync(
    join(config, "phux/config.toml"),
    `[restore]
on-start = false
[[satellites]]
name = "box"
endpoint = "ssh://box"
[keybindings.global]
"F9" = { action = "split-pane", direction = "horizontal", host = "box" }
`,
  );
  const env = { ...desk.env, XDG_CONFIG_HOME: config, PHUX_SSH: ssh };
  const boot = (home: string): Bun.Subprocess =>
    Bun.spawn([resolve(phux), "--socket", socket(home), "server", "--no-seed"], {
      env,
      stdio: ["ignore", "ignore", "ignore"],
    });
  const here = boot(near);
  let there = boot(far);
  const text = (): string => desk.screen(PANE).lines.join("\n");
  /** What the tile shows, which is below the one of here. */
  const tile = (): string => text().split("─ box").at(1) ?? "";
  const keys = (...sent: string[]): void => void desk.run("send-keys", PANE, ...sent);
  const does = (home: string, ...args: string[]): string =>
    capture([resolve(phux), ...args], { env: { ...env, PHUX_SOCKET: socket(home) } });
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  tiles: ${what}`);
  };
  try {
    await desk.start();
    await until("both servers", () => [near, far].every((home) => existsSync(socket(home))));
    does(far, "new", "--json", "-s", "work", "--", "/bin/sh");
    does(near, "new", "--json", "-s", "here", "--", "/bin/sh");
    does(near, "insert-pane", "@1", "box/@1");
    desk.run("new", "--json", "-s", PANE, "--", "/bin/sh");
    const set = [
      `PHUX_BLOOD_TUI='${resolve(client)}'`,
      `PHUX_SOCKET='${socket(near)}'`,
      `XDG_CONFIG_HOME='${config}'`,
      `PHUX_SSH='${ssh}'`,
    ];
    keys(`clear; env ${set.join(" ")} '${resolve(phux)}' attach here; echo rc=$?`, "Enter");
    await until("the first words", () => text().includes("Your session is live"));
    keys("Escape");
    await step("a program on another computer has a tile", () => /[$#%>]\s*$/m.test(tile()));
    keys("C-a", "j");
    keys("echo th''ere", "Enter");
    await step("what is typed into it goes there", () => tile().includes("there"));
    await step("and only there", () => does(far, "snapshot", "@1").includes("there"));

    there.kill("SIGKILL");
    await there.exited;
    await step(
      "its computer goes away and the picture stays",
      () => text().includes("box down") || text().includes("does not answer"),
    );
    if (!tile().includes("there")) throw new Failure(`the picture went too\n${text()}`);
    there = boot(far);
    await step("it is shown again when that is back", () => text().includes("Press Enter"));
    keys("Enter");
    keys("echo ba''ck", "Enter");
    await step("and takes keys", () => tile().includes("back"));

    keys("C-a", "x");
    await step("closing the tile asks", () => /y\/n|\[y\]|Kill|Close/i.test(text()));
    keys("y");
    await step("it goes", () => !tile().includes("back"));
    does(far, "snapshot", "@1");
    say("ok  tiles: what ran in it goes on there");

    keys("F9");
    await step("a split on that computer has a tile here", () => /[$#%>]\s*$/m.test(tile()));
    keys("echo spl''it", "Enter");
    await step("which gets the keyboard", () => tile().includes("split"));
    await step("and runs there", () => does(far, "snapshot", "@2").includes("split"));
    keys("C-a", "x");
    await step("closing it asks too", () => /y\/n|\[y\]|Kill|Close/i.test(text()));
    keys("y");
    await step("it goes as well", () => !tile().includes("split"));

    keys("C-a", "s");
    await step("a linked computer is in the list", () => text().includes("another computer"));
    keys("box", "Enter");
    await step("which goes to its session", () => / box\/work \w+ \d+:/.test(text()));
    keys("C-a", "s");
    await step("this one is in the list there", () => text().includes("this computer"));
    keys("local", "Enter");
    await step("which goes back", () => / here \w+ \d+:/.test(text()));
    does(near, "new", "--json", "-s", "next", "--", "/bin/sh");
    const above = (one: string, other: string): boolean => {
      const list = text().split(" Sessions ")[1] ?? "";
      const at = list.indexOf(` ${one} `);
      return at >= 0 && at < list.indexOf(` ${other} `);
    };
    keys("C-a", "e");
    await step("a new session is the last in the sidebar", () => above("here", "next"));
    keys("j", "K");
    await step("Shift moves it up there", () => above("next", "here"));
    keys("Escape");
    keys("C-a", "d");
    await step("detach exits 0", () => text().includes("rc=0"));
  } finally {
    for (const server of [here, there]) {
      server.kill("SIGTERM");
      await server.exited;
    }
    await desk.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
