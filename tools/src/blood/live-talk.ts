// The part of the live check about an action that talks with the client while it runs: each thing
// it may ask for, against the client in a pane. The other end is TALKER, run by this same bun.
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { capture } from "../lib/process.ts";
import { Server, until } from "./live.ts";
import { Failure } from "../lib/command.ts";

const DESK = "desk";
const WORK = "work";

const CONFIG = `[defaults]
shell = "/bin/sh"
[[plugins]]
manifest = "plugin/phux-plugin.toml"
`;

const manifest = (bun: string): string => `id = "live.talk"
name = "Live Talk"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "tour"
title = "Take a Tour"
keys = "Y"
command = ["${bun}", "talker.ts", "tour"]
protocol = "stdio-v1"
capabilities = ["client.pick", "client.input", "panes.read", "paths.read", "panes.open", "panes.close", "panes.paste", "client.notify"]
[[actions]]
id = "wait"
title = "Wait for a Word"
keys = "I"
command = ["${bun}", "talker.ts", "wait"]
protocol = "stdio-v1"
capabilities = ["client.input", "panes.open"]
[[actions]]
id = "babble"
title = "Babble"
keys = "B"
command = ["sh", "-c", "echo so and so"]
shortcut = "ctrl+alt+b"
protocol = "stdio-v1"
[[panes]]
id = "view"
title = "Live View"
placement = "overlay"
command = ["sh", "-c", "test -d \\"$PHUX_PLUGIN_INVOCATION\\" && echo view$((50+5)); read x"]
`;

// Each reply is a line of KIND.jsonl, for the check to read.
const TALKER = `import { appendFileSync } from "node:fs";
const kind = process.argv[2];
const lines = (async function* () {
  let held = "";
  const text = new TextDecoder();
  for await (const part of Bun.stdin.stream()) {
    held += text.decode(part, { stream: true });
    for (let at = held.indexOf("\\n"); at >= 0; at = held.indexOf("\\n")) {
      yield held.slice(0, at);
      held = held.slice(at + 1);
    }
  }
})();
const next = async () => {
  const { value } = await lines.next();
  appendFileSync(kind + ".jsonl", value + "\\n");
  return JSON.parse(value);
};
const send = (frame) => process.stdout.write(JSON.stringify(frame) + "\\n");
let id = 0;
const ask = async (effect, more = {}) => {
  send({ type: "request", id: ++id, effect: { effect, ...more } });
  return (await next()).result;
};
await next();
if (kind === "wait") {
  await ask("open_pane", { pane: "view", placement: "tab" });
  await ask("input", { title: "A word" });
} else {
  await ask("read_panes");
  await ask("read_screen");
  await ask("list_paths", { query: "needle" });
  await ask("focus_pane", { pane: "@1" });
  const typed = await ask("input", { title: "Say what", initial: "echo " });
  await ask("pick", { title: "How", items: [{ id: "one", label: "Quietly" }, { id: "two", label: "Loudly" }] });
  await ask("paste", { text: "echo never\\n" });
  await ask("paste", { text: typed.value.text });
  const opened = await ask("open_pane", { pane: "view", placement: "overlay" });
  await ask("input", { title: "Seen it" });
  await ask("close_pane", { handle: opened.value.handle });
  await ask("notify", { message: "the tour is over" });
}
send({ type: "complete", message: "bye" });
`;

/** Puts the plugin that talks into `dir`. */
function install(dir: string): void {
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "phux-plugin.toml"), manifest(process.execPath));
  writeFileSync(join(dir, "talker.ts"), TALKER);
}

/** The replies that the plugin in `dir` got. */
function replies(dir: string, kind: string): string[] {
  const file = join(dir, `${kind}.jsonl`);
  return existsSync(file) ? readFileSync(file, "utf8").split("\n").filter(Boolean) : [];
}

/** What a config of the check on 2.0 has for it. Its own keys are taken there. */
export const TALK_KEYS =
  'F2 = { action = "plugin-action", plugin = "live.talk", id = "tour" }\n' +
  'F3 = { action = "plugin-action", plugin = "live.talk", id = "wait" }\n';

/** The talk with a client of 2.0: `keys` go to it, and `text` is its screen. */
export interface Talk {
  readonly keys: (...keys: string[]) => void;
  readonly step: (name: string, done: () => boolean) => Promise<void>;
  readonly text: () => string;
  /** Whether both panes that were there have the tab to themselves. */
  readonly divided: () => boolean;
}

/** The plugin's directory in a config directory. */
export const talkDir = (config: string): string => join(config, "talk");

export function installTalk(config: string): void {
  install(talkDir(config));
}

/** The same tour on 2.0. `home` is a directory for its files, and `state` where the client keeps its own. */
export async function talksTwo(
  { keys, step, text, divided }: Talk,
  config: string,
  home: string,
  state: string,
): Promise<void> {
  const reply = (kind: string, id: number): string => replies(talkDir(config), kind)[id] ?? "";
  const places = join(home, "places");
  mkdirSync(places);
  writeFileSync(join(places, "a needle.txt"), "");
  keys(`cd ${places}; clear; echo here$((6*7))`, "Enter");
  await step("a pane to talk about", () => text().includes("here42"));
  await step("the client knows its folder", () => text().includes("sh · places"));
  keys("C-a", "F2");
  await step("an action of a plugin asks for a line", () => text().includes("Say what"));
  await step("it was told of the session's panes", () =>
    reply("tour", 1).includes('"captured":{"pane":"@'),
  );
  await step("and of the screen", () => reply("tour", 2).includes("here42"));
  await step("and of the paths there", () => reply("tour", 3).includes("a needle.txt"));
  await step("what its manifest does not name is refused", () =>
    reply("tour", 4).includes("unsupported"),
  );
  keys("said$((40+4))", "Enter");
  await step("then it asks for a choice", () => text().includes("Loudly"));
  keys("loud");
  keys("Enter");
  await step("the choice is by its id", () => reply("tour", 6).includes('"id":"two"'));
  await step("a paste with a line break is refused", () => reply("tour", 7).includes("refused"));
  await step("one without is said to have arrived", () => reply("tour", 8).includes('"pasted"'));
  await step("its pane opens in a box", () => reply("tour", 9).includes('"pane-1"'));
  await step("with the pane's own folder", () => text().includes("view55"));
  await step("and a question over it", () => text().includes("Seen it"));
  keys("Escape");
  await step("put away, it is no answer", () => reply("tour", 10).includes("cancelled"));
  await step("it closes its pane", () => reply("tour", 11).includes('"closed"'));
  await step("and says that it is done", () => text().includes("the tour is over"));
  await step("what it pasted is in the pane", () => text().includes("echo said$((40+4))"));
  await step("nothing else of it is left", () => divided() && !text().includes("view55"));
  // What was pasted still waits there for Enter.
  keys("C-u");
  keys("C-a", "F3");
  await step("another opens a tab, with a question", () => {
    const now = text();
    return now.includes("view55") && now.includes("A word") && !divided();
  });
  keys("Escape");
  await step("which goes with it", () => divided() && !text().includes("view55"));
  await step(
    "no directory is left behind",
    () => readdirSync(join(state, "phux/plugin-talks")).length === 0,
  );
}

export async function talkCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const server = new Server(phux);
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const plugin = join(desk.env["XDG_CONFIG_HOME"] ?? "", "phux/plugin");
  const heard = (kind: string): string[] => replies(plugin, kind);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n${text()}\n${heard("tour").join("\n")}`);
    }
    say(`ok  ${what}`);
  };
  const reply = (kind: string, id: number): string => heard(kind)[id] ?? "";
  // A development build of phux has its own profile, which `phux attach` would pass on.
  const logged = (): string =>
    capture([phux, "plugin", "log"], {
      env: { ...desk.env, PHUX_PROFILE: "default" },
    });
  try {
    install(plugin);
    writeFileSync(join(plugin, "../config.toml"), CONFIG);
    const places = join(server.dir, "places");
    mkdirSync(places);
    writeFileSync(join(places, "a needle.txt"), "");
    await desk.start();
    await server.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    keys(
      `clear; PHUX_BIN=${phux} ${resolve(client)} attach ${server.socket} --name ${WORK}`,
      "Enter",
    );
    await step("attached for a talk", () => text().includes("Your session is live"));
    keys("Enter");
    const work = server.panes(WORK)[0] ?? "none";
    keys(`cd ${places}; clear; echo here$((6*7))`, "Enter");
    await step("the pane is where the paths are", () => text().includes("here42"));
    await step("and the client knows it", () => text().includes("sh · places"));

    keys("C-a", "Y");
    await step("an action asks for a line, with its own title", () => text().includes("Say what"));
    await step("it was told what it may do", () => reply("tour", 0).includes('"client.pick"'));
    await step("and the session's panes", () => reply("tour", 1).includes('"captured":{"pane":"@'));
    await step("and the screen", () => reply("tour", 2).includes("here42"));
    await step("and the paths on that machine", () => reply("tour", 3).includes("a needle.txt"));
    keys("said$((40+4))", "Enter");
    await step("the line is its own", () =>
      reply("tour", 5).includes('"text":"echo said$((40+4))"'),
    );
    await step("then for a choice", () => text().includes("Quietly") && text().includes("Loudly"));
    keys("loud");
    keys("Enter");
    await step("the choice is by its id", () => reply("tour", 6).includes('"id":"two"'));
    await step("a paste with a line break is refused", () => reply("tour", 7).includes("refused"));
    await step("one without is said to have arrived", () => reply("tour", 8).includes('"pasted"'));
    await step("it is in the pane", () =>
      server.screen(work).lines.some((line) => line.includes("echo said$((40+4))")),
    );
    await step("its pane opens over the rest", () => reply("tour", 9).includes('"pane-1"'));
    await step("a question is asked over it", () => text().includes("Seen it"));
    keys("Escape");
    await step("a question put away is no answer", () => reply("tour", 10).includes("cancelled"));
    await step("it closes its pane", () => reply("tour", 11).includes('"closed"'));
    await step("and says so", () => text().includes("the tour is over"));
    await step("nothing of it is left", () => server.panes(WORK).length === 1);
    await step("the log has the whole of it", () => /live\.talk\/tour +ok/.test(logged()));

    keys("C-u");
    keys("C-a", "I");
    await step("another waits, with a tab of its own", () => text().includes("view55"));
    await step("and its question over it", () => text().includes("A word"));
    keys("Escape");
    await step("an action's tab goes with it", () => server.panes(WORK).length === 1);

    keys("C-M-b");
    await step("one that says nonsense is stopped, and that is said", () =>
      text().includes("Plugin action ended"),
    );
    await step(
      "no directory is left behind",
      () => readdirSync(join(desk.env["XDG_STATE_HOME"] ?? "", "phux/plugin-talks")).length === 0,
    );
    keys("C-a", "d");
    await step("detached after the talk", () => !text().includes("+ new tab"));
  } finally {
    await server.close();
    await desk.close();
  }
}
