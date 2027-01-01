// The part of the live check about what runs beside the panes: popups, plugins, the bar's
// commands, folders and paths of the server's machine, and phux itself.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { capture } from "../lib/process.ts";
import { Server, until } from "./live.ts";
import { Failure } from "../lib/command.ts";

const DESK = "desk";
const WORK = "work";

const config = (bar: string): string => `[defaults]
shell = "/bin/sh"
[status]
right = [{ kind = "exec", command = "echo ${bar}$((40+2))" }]
[keybindings.prefix-table]
"P" = { action = "popup", command = "echo popped; read x" }
"E" = { action = "popup", command = "echo failing; exit 7" }
"U" = "next-unseen"
"O" = { action = "plugin-pane", plugin = "live.beside", pane = "board" }
"I" = { action = "plugin-pane", plugin = "live.beside", pane = "side" }
"V" = { action = "plugin-pane", plugin = "live.beside", pane = "wide" }
[[plugins]]
manifest = "plugin/phux-plugin.toml"
`;

const PLUGIN = `id = "live.beside"
name = "Live Beside"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "note"
title = "Take a Note"
keys = "Y"
command = ["sh", "-c", "printf %s \\"$PHUX_ACTION_CONTEXT\\" > note.json"]
[[actions]]
id = "break"
title = "Break Something"
command = ["sh", "-c", "echo nobody knows why >&2; exit 4"]
[[panes]]
id = "board"
title = "Live Board"
placement = "overlay"
command = ["sh", "-c", "echo board$((30+3)); read x"]
[[panes]]
id = "side"
title = "Live Side"
placement = "split"
command = ["sh", "-c", "echo side$PHUX_PLUGIN_PANE_ID$((30+4)); read x"]
[[panes]]
id = "wide"
title = "Live Wide"
placement = "zoomed"
command = ["sh", "-c", "echo wide$((30+5)); read x"]
[[widgets]]
id = "badge"
kind = "exec"
command = ["sh", "-c", "echo badge$((50+1))"]
[[sidebar]]
id = "panes"
title = "Live Panes"
format = "at {index}"
rows = 2
`;

export async function besideCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const server = new Server(phux);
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
  const says = (id: string, line: string): boolean => server.screen(id).lines.includes(line);
  const home = join(desk.env["XDG_CONFIG_HOME"] ?? "", "phux");
  const places = join(server.dir, "places");
  const repo = join(places, "repo");
  try {
    mkdirSync(join(home, "plugin"), { recursive: true });
    writeFileSync(join(home, "config.toml"), config("bar"));
    writeFileSync(join(home, "plugin/phux-plugin.toml"), PLUGIN);
    mkdirSync(join(places, "deeper"), { recursive: true });
    writeFileSync(join(places, "deeper/it is a needle.txt"), "");
    const git = (...args: string[]): string =>
      capture(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", ...args]);
    git("init", "-q", repo);
    git("-C", repo, "commit", "-q", "--allow-empty", "-m", "first");
    await desk.start();
    await server.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    server.run("new", "--json", "-s", "other", "--", "/bin/sh");
    keys(
      `clear; PHUX_BIN=${phux} ${resolve(client)} attach ${server.socket} --name ${WORK}`,
      "Enter",
    );
    await step("attached", () => text().includes("Your session is live"));
    keys("Enter");
    const work = server.panes(WORK)[0] ?? "none";

    await step("the bar shows what a command prints", () => text().includes("bar42"));
    await step("and a plugin's beside it", () => text().includes("badge51"));
    // A terminal as narrow as this one shows it when asked.
    keys("C-a", "b");
    await step("a plugin's section is in the sidebar", () => /Live Panes[^]*at 0/i.test(text()));
    keys("C-a", "Y");
    const note = join(home, "plugin/note.json");
    await step("a plugin's key runs its action", () => existsSync(note));
    await step("which is told where", () => readFileSync(note, "utf8").includes('"tui_key"'));
    keys("C-a", "Space");
    keys("break some");
    await step("the palette has the other one", () => text().includes("Live Beside: Break"));
    keys("Enter");
    await step("a failure says why", () => text().includes("nobody knows why"));
    // A development build of phux has its own profile, which `phux attach` would pass on.
    const logged = (...args: string[]): string =>
      capture([phux, "plugin", "log", ...args], { env: { ...desk.env, PHUX_PROFILE: "default" } });
    await step("`phux plugin log` has both runs", () => {
      const log = logged();
      return log.includes("live.beside/note") && log.includes("nobody knows why");
    });
    await step("and tells the failed one apart", () => {
      const log = logged("--failed");
      return !log.includes("live.beside/note") && /live\.beside\/break.*exit 4/.test(log);
    });
    keys("Enter");
    keys("C-a", "O");
    await step("a plugin's pane opens over the rest", () => text().includes("board33"));
    keys("Enter");
    await step("and goes with its program", () => !text().includes("board33"));
    for (const [key, id, shown] of [
      ["I", "side", "sideside34"],
      ["V", "wide", "wide35"],
    ] as const) {
      keys("C-a", key);
      await step(`one opens in the layout: ${id}`, () => text().includes(shown));
      keys("Enter");
      await step("and leaves it", () => server.panes(WORK).length === 1 && !text().includes(shown));
    }

    keys("C-a", "P");
    await step("a popup runs its command", () => text().includes("popped"));
    keys("Enter");
    await step("and goes when it succeeds", () => !text().includes("popped"));
    keys("C-a", "E");
    await step("one that fails at once stays, and says how to close it", () =>
      text().includes("any key"),
    );
    keys("q");
    await step("until a key", () => !text().includes("failing"));

    server.run("send-keys", "other", "echo unseen news", "Enter");
    await until("the news", () => says(server.panes("other")[0] ?? "none", "unseen news"));
    await Bun.sleep(500);
    // The other shells have printed a prompt nobody saw, so it can take more than one.
    for (let tries = 0; tries < 3 && !text().includes("unseen news"); tries++) {
      keys("C-a", "U");
      await Bun.sleep(700);
    }
    await step("unseen output is gone to in another session", () => text().includes("unseen news"));
    keys("C-a", "s");
    keys(WORK);
    keys("Enter");
    await step("and back", () => /○ work[^]*›[^]*○ other/.test(text()));

    keys(`cd ${places}; clear`, "Enter");
    await until(
      "the directory",
      () =>
        server.screen(work).lines[0] === "$ ".trimEnd() || server.screen(work).lines[0] === "$ ",
    );
    // The server says where a shell is once it is quiet, and the search begins there.
    await step("the client knows it too", () => text().includes(" places "));
    keys("C-a", "F");
    await step("the server's paths are listed", () => text().includes("insert this directory"));
    keys("needle");
    await step("and searched", () => text().includes("it is a needle.txt"));
    keys("Enter");
    await step("one is typed, quoted", () =>
      // A long name wraps, and the screen's text ends each line without its spaces.
      server.screen(work).lines.join("").replaceAll(" ", "").includes("deeper/itisaneedle.txt'"),
    );
    keys("C-u");
    keys("C-a", "G");
    await step("folders are listed", () => text().includes("Open a new tab here"));
    keys("deeper");
    keys("Enter");
    await step("one is gone into", () => /places\/deeper .*select/.test(text()));
    keys("Enter");
    await step("and a tab opened there", () => server.panes(WORK).length === 2);
    keys("pwd", "Enter");
    await step("in that directory", () =>
      server
        .screen(server.panes(WORK)[1] ?? "none")
        .lines.join("")
        .includes("places/deeper"),
    );

    keys(`cd ${repo}; clear`, "Enter");
    await step("the client knows the repository", () => / repo (?!-)/.test(text()));
    keys("C-a", "T");
    await step("a branch is asked for", () => /branch|worktree/i.test(text()));
    keys("side");
    keys("Enter");
    await step(
      "phux makes the worktree and its session is gone to",
      () => server.run("ls").includes("repo-side") && / repo-side /.test(text()),
    );
    keys("C-a", "Space");
    keys("lock view size");
    keys("Enter");
    await step("the view's size is locked", () => text().includes("view size locked"));

    writeFileSync(join(home, "config.toml"), config("new"));
    server.run("config", "reload");
    await step("a reload asked of the server reaches the client", () => text().includes("new42"));
    // The list of plugins takes its own time, and the palette keeps the rows it opened with.
    writeFileSync(join(home, "config.toml"), config("bare").replace(/\[\[plugins\]\][^]*/, ""));
    server.run("config", "reload");
    await step(
      "one without the plugin takes it away",
      () => text().includes("bare42") && !text().includes("Live Panes"),
    );
    writeFileSync(join(home, "config.toml"), config("again"));
    server.run("config", "reload");
    await until("the config", () => text().includes("again42"));
    keys("C-a", "Space");
    keys("break some");
    await step("and one with it has it in the palette at once", () =>
      text().includes("Live Beside: Break"),
    );
    keys("Escape");
    keys("C-a", "d");
    await step("detached", () => !text().includes("+ new tab"));
  } finally {
    await server.close();
    await desk.close();
  }
}
