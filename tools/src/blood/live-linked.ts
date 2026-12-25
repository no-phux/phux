// The part of the live check about linked machines: a hub and a satellite, both throwaway servers on
// this computer, joined by a script that stands in for ssh.
import { chmodSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { Server, until } from "./live.ts";

const DESK = "desk";
const WORK = "work";
const FAR = "far";

const CLIENT = `[defaults]
shell = "/bin/sh"
[keybindings.global]
"F5" = { action = "new-tab", host = "edge" }
"F6" = { action = "new-tab" }
"F7" = { action = "split-pane", direction = "vertical" }
"F8" = { action = "popup", host = "edge", command = "echo box-$(basename \${HOME%/home}); read a; exit $a" }
"F9" = { action = "popup", command = "echo box-$(basename \${HOME%/home}); read a; exit $a" }
`;

/** The end of a folder: a whole path could be broken over two lines. */
const tail = (dir: string): string => basename(dir);

export async function linkedCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const hub = new Server(phux);
  const edge = new Server(phux);
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  ${what}`);
  };
  const cut = join(hub.dir, "cut");
  const bridge = join(hub.dir, "bridge");
  const here = (): number => edge.panes(FAR).length;
  // Panes a hub starts belong to no session of the satellite.
  const all = (): number => (edge.run("ls", "--json").match(/"@\d+"/g) ?? []).length;
  try {
    const ssh = join(hub.dir, "ssh");
    writeFileSync(
      ssh,
      `#!/bin/sh\n[ -e ${cut} ] && exit 255\necho $$ > ${bridge}\nexec ${phux} stdio-bridge --socket ${edge.socket}\n`,
    );
    chmodSync(ssh, 0o700);
    hub.env["PHUX_SSH"] = ssh;
    writeFileSync(
      join(hub.env["XDG_CONFIG_HOME"] ?? "", "phux/config.toml"),
      '[defaults]\nshell = "/bin/sh"\n[[satellites]]\nname = "edge"\nendpoint = "ssh://edge"\n',
    );
    writeFileSync(join(desk.env["XDG_CONFIG_HOME"] ?? "", "phux/config.toml"), CLIENT);
    await edge.start();
    edge.run("new", "--json", "-s", FAR, "--", "/bin/sh");
    await hub.start("--hub");
    await desk.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    hub.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    await until("the machines to be linked", () => hub.run("ls", "--json").includes("edge/@"));
    keys(`clear; PHUX_BIN=${phux} ${resolve(client)} attach ${hub.socket} --name ${WORK}`, "Enter");
    await step("attached to a hub", () => text().includes("Your session is live"));
    keys("Enter");
    const first = all();
    const box = (): boolean => /[╭┌].*[╮┐]/.test(text());

    keys("F5");
    // Hubs so far link their satellites in libghostty's own form, which this client does not read.
    const refused = (): boolean => text().includes("could not open a pane on edge");
    await step("a tab is asked for on the linked machine", () => refused() || all() > first);
    await Bun.sleep(700);
    if (refused()) {
      await step("one that cannot be shown is not left running there", () => all() === first);
      say("--  the hub links in another form: nothing further about linked machines was checked");
      return;
    }
    await Bun.sleep(700);
    // Only the last part of its folder, since a long path would wrap.
    keys("clear; echo home=$(basename ${HOME%/home})", "Enter");
    await step("and typing reaches it there", () => text().includes(`home=${tail(edge.dir)}`));
    const alone = all();
    for (const [key, where] of [
      ["F8", "that names the machine"],
      ["F9", "over its pane"],
    ] as const) {
      keys(key);
      await step(
        `a popup ${where} runs there`,
        () => box() && text().includes(`box-${tail(edge.dir)}`),
      );
      keys("0", "Enter");
      await step("and goes when it ends well", () => !box() && all() === alone);
    }
    keys("F8");
    await step("another popup there", box);
    keys("3", "Enter");
    await step("fails and stays to say so", () => text().includes("exited 3"));
    keys("q");
    await step("until a key", () => !box());
    const second = all();
    keys("F7");
    await step("a split of its pane is there too", () => all() > second);
    await until("the split to be drawn", () => /home=.*│/.test(text()));
    keys("echo split$((40+2))", "Enter");
    await step("beside it", () => /home=.*│[^]*split42/.test(text()));

    writeFileSync(cut, "");
    process.kill(Number(readFileSync(bridge, "utf8")), "SIGTERM");
    await step("a lost link marks its panes", () => text().includes("edge down"));
    rmSync(cut);
    await step("and they come back with it", () => !text().includes("edge down"));
    keys("echo again$((50+2))", "Enter");
    await step("as they were", () => /split42[^]*again52/.test(text()));

    keys("exit", "Enter");
    await step("a pane goes with its program", () => !text().includes("split42"));
    if (here() < 1 || !existsSync(ssh)) throw new Failure("the machine's own session is gone");
    say("ok  what ran there before still runs");
  } finally {
    await desk.close();
    await hub.close();
    await edge.close();
  }
}
