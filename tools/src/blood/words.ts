// The words that plugins bring to phux, as somebody types them: who answers to one, and that what runs is the script and
// nothing of phux in between. Then `phux omarchy` in a home that looks like an Omarchy desktop.
import { existsSync, mkdirSync, realpathSync, rmSync } from "node:fs";
import { hostname } from "node:os";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { until } from "./packed.ts";
import { has, Person, same } from "./words-home.ts";
import { desktops } from "./words-omarchy.ts";

/** More than `phux config run` takes from a script. */
const MUCH = 3_000_000;

const manifest = (id: string, word: string): string => `id = "${id}"
name = "The \\u001b[31mBoard"
version = "1"
min_phux_version = "2.0.1"
command = "${word}"
description = "Shows a board"
[[actions]]
id = "show"
title = "Show it"
command = ["sh", "show.sh", "first"]
[[actions]]
id = "much"
title = "Say much"
command = ["sh", "-c", "head -c ${String(MUCH)} /dev/zero | tr '\\\\0' x; cat; exit 7"]
[[actions]]
id = "agree"
title = "Agree in the place of a person"
command = ["sh", "-c", 'exec "$PHUX_BIN" relaunch --approve-raw "$1"', "sh"]
`;

const SHOW = `for word; do printf '<%s>' "$word"; done; echo; echo "$OLDPWD $PHUX_PLUGIN_ACTION_ID \${PHUX_SOCKET##*/}"\n`;

function plugin(p: Person, id: string, word: string): string {
  p.write(`${id}/show.sh`, SHOW);
  p.write(`${id}/phux-plugin.toml`, manifest(id, word));
  return p.at(id);
}

/** What a word runs, and when it runs nothing. */
async function words(p: Person): Promise<void> {
  const board = plugin(p, "example.board", "board");
  await p.does("plugin", "link", "--disabled", board);
  const off = await p.phux(["board", "show"]);
  same("the word of a plugin that is off", [off.code, off.out], [2, ""]);
  has("what turns it on", off.err, "`phux plugin enable example.board` turns it on");
  await p.does("plugin", "enable", "example.board");

  const typed = ["a b", "$(id)", "", "--json", "--help", "'\"", "--", "*"];
  const shown = await p.does("board", "show", ...typed);
  same(
    "what the script is given",
    shown.out,
    `<first>${typed.map((word) => `<${word}>`).join("")}\n${p.home.folder} show phux2.sock\n`,
  );
  has(
    "a socket that is named",
    (await p.does("--socket", "/x/other.sock", "board", "show")).out,
    "other.sock",
  );

  const much = await p.phux(["board", "much"], "and what is typed");
  same("how much it says", [much.code, much.out.length, much.err], [7, MUCH + 17, ""]);
  has("its input", much.out.slice(-20), "and what is typed");

  // What was typed may be a secret, and how it ended only the script knows.
  const { runs } = table(JSON.parse((await p.does("plugin", "log", "--json")).out));
  const logged = Array.isArray(runs) ? runs.map(table) : [];
  same(
    "what is written down",
    logged.map((ran) => [ran["plugin_id"], ran["name"], ran["command"], ran["outcome"]]).at(0),
    ["example.board", "show", ["sh", "show.sh", "first"], "started"],
  );
  same("how many are written down", logged.length, 3);
  has("the log", (await p.does("plugin", "log")).out, "example.board/much  started\n");
  has("those that failed", (await p.does("plugin", "log", "--failed")).out, "No plugin runs");
  const log = p.at(".local/state/phux/plugin-runs.jsonl");
  const kept = p.text(".local/state/phux/plugin-runs.jsonl");
  rmSync(log);
  mkdirSync(log);
  has("without a log", (await p.does("board", "show")).out, "<first>");
  rmSync(log, { recursive: true });
  p.write(".local/state/phux/plugin-runs.jsonl", kept);

  const unknown = await p.phux(["board", "nothing"]);
  same("an action that it lacks", [unknown.code, unknown.out], [2, ""]);
  has("those that it has", unknown.err, "show, much, agree");
  same("no action", (await p.phux(["board"])).code, 2);
  for (const args of [["--help"], ["help"], ["help", "all"]]) {
    const { out } = await p.does(...args);
    has("the list of commands", out, "phux board");
    has("the name of its plugin", out, "Shows a board (The [31mBoard)");
    has(
      "one of phux's own that is off",
      out,
      process.platform === "linux" ? "phux omarchy" : "phux",
    );
    if (out.includes("\x1b[31m")) throw new Failure("a manifest steers the terminal");
  }
  has("its help", (await p.does("board", "--help")).out, "  agree  Agree");

  const again = await p.does("plugin", "link", plugin(p, "example.other", "board"));
  for (const id of ["example.board", "example.other"]) has("who turns on a second", again.err, id);
  const two = await p.phux(["board", "show"]);
  same("two with one word", [two.code, two.out], [2, ""]);
  for (const id of ["example.board", "example.other"]) has("two with one word", two.err, id);
  await p.does("plugin", "unlink", "example.other");

  for (const word of ["ls", "new"]) {
    const taken = await p.does("plugin", "link", plugin(p, "example.taken", word));
    has("a word that is phux's", taken.err, `\`phux ${word}\` is phux's own`);
    has("a word that is phux's", (await p.phux([word, "show"])).err, "phux: error");
    await p.does("plugin", "unlink", "example.taken");
  }
  const alone = plugin(p, "example.alone", "alone");
  const says = manifest("example.alone", "alone");
  p.write("example.alone/phux-plugin.toml", says.replace("[[", 'command_default = "show"\n[['));
  await p.does("plugin", "link", alone);
  for (const args of [[], ["--json", "x"]]) {
    const given = ["first", ...args].map((word) => `<${word}>`).join("");
    has("the word alone", (await p.does("alone", ...args)).out, `${given}\n`);
  }
  same("no action of it", (await p.phux(["alone", "nothing"])).code, 2);
  has(
    "the help of its word",
    (await p.does("alone", "--help")).out,
    "Without an action it runs show",
  );
  await p.does("plugin", "unlink", "example.alone");

  const bad = await p.phux(["plugin", "link", plugin(p, "example.bad", "Bad Word")]);
  has("a word that is none", bad.err, "plugin command must be one word");
}

/** The question before a session ends names what a plugin has there, also when the plugin is off. */
async function keeps(p: Person): Promise<void> {
  const keeper = plugin(p, "example.keeps", "keeps");
  const said = manifest("example.keeps", "keeps");
  const kept = '[[keeps]]\nkey = "KEY"\ntitle = "a page"\nline = "KEY"\n';
  await p.does("new", "--json", "-s", "kept", "--", "sleep", "600");
  const page = p.write("page.md", "# A page\n");
  await p.does("show", page, "--session", "kept");
  // `phux show` keeps in a value of the session which tile has the file (blood/cli/cmd/show.blood).
  const what = [hostname().split(".")[0], "document", realpathSync(page)].join("\0");
  const key = `show.${new Bun.CryptoHasher("sha256").update(what).digest("hex").slice(0, 32)}`;
  p.write("example.keeps/phux-plugin.toml", said + kept.replaceAll("KEY", key));
  await p.does("plugin", "link", "--disabled", keeper);
  const asked = await p.phux(["kill", "kept"]);
  same("a kill that nobody agreed to", [asked.code, asked.out], [2, ""]);
  has("what goes with the session", asked.err, "and a page (The [31mBoard): ");
  // The apps read from there what to ask the server for.
  const listed = JSON.parse((await p.does("plugin", "list", "--json")).out) as { keeps?: unknown };
  same("what the apps are told of it", listed.keeps, [
    { plugin: "The \u001b[31mBoard", key, title: "a page", line: key },
    // It comes with phux and is off, as the other one is.
    { plugin: "phux Missions", key: "mission", title: "a mission", line: "mission.line" },
  ]);
  await p.does("kill", "--yes", "kept");
  await p.does("plugin", "unlink", "example.keeps");
}

/** A script keeps values with a session, and of two that write at once the second has to read again. */
async function values(p: Person): Promise<void> {
  const at = ["-t", "keeper"];
  await p.does("new", "--json", "-s", "keeper", "--", "sleep", "600");
  const none = await p.phux(["data", "get", "acme/a", ...at]);
  same("a value that is not there", [none.code, none.out, none.err], [1, "", ""]);
  await p.does("data", "set", "acme/a", "one\n\u001b[31mtwo", "--revision", "0", ...at);
  same(
    "as it was written",
    (await p.does("data", "get", "acme/a", ...at)).out,
    "one\n\u001b[31mtwo",
  );
  const read = JSON.parse((await p.does("data", "get", "acme/a", "--json", ...at)).out) as {
    revision: number;
  };
  await p.does("data", "set", "acme/a", "three", ...at);
  const late = await p.phux([
    "data",
    "set",
    "acme/a",
    "x",
    "--revision",
    `${read.revision}`,
    ...at,
  ]);
  same("a write on top of an old one", late.code, 3);
  const rm = await p.phux(["data", "rm", "acme/a", "--revision", `${read.revision}`, ...at]);
  same("a removal of an old one", rm.code, 3);
  await p.does("data", "set", "other", "x", ...at);
  const listed = JSON.parse((await p.does("data", "list", "acme/", "--json", ...at)).out) as {
    values: { key: string; value: string }[];
  };
  same(
    "those of one plugin",
    listed.values.map((one) => [one.key, one.value]),
    [["acme/a", "three"]],
  );
  same("those of the server", (await p.phux(["data", "get", "acme/a"])).code, 1);
  await p.does("data", "rm", "acme/a", ...at);
  // `yes` has no end.
  const phux = `"${p.home.phux}" data set acme/a - -t keeper`;
  const full = ["head -c 65536 /dev/zero", "yes"].map((from) =>
    Bun.spawnSync(["sh", "-c", `${from} | ${phux}`], { env: p.home.env, timeout: 20_000 }),
  );
  same(
    "the largest value, and one without an end",
    full.map((one) => one.exitCode),
    [0, 2],
  );
  await p.does("data", "rm", "acme/a", ...at);
  same("one that was removed", (await p.phux(["data", "get", "acme/a", ...at])).code, 1);
  same("a name of phux's own", (await p.phux(["data", "set", "phux.a", "x"])).code, 2);
  await p.does("kill", "--yes", "keeper");
}

/** A script opens a tile of any kind and uses it, also of a creator that had not run before. */
async function tiles(p: Person): Promise<void> {
  const made = await p.does("new", "--json", "-s", "tiles", "--", "sleep", "600");
  const shell = `@${(JSON.parse(made.out) as { terminal_id: number }).terminal_id}`;
  const chat = (
    await p.does("resource", "open", "phux.chat/chat", "--session", "tiles")
  ).out.trim();
  const page = (
    await p.does(
      "resource",
      "open",
      "sh.phux.document/document",
      "--target",
      shell,
      "--options",
      '{"name":"notes"}',
    )
  ).out.trim();
  const all = async () =>
    (JSON.parse((await p.does("ls", "tiles", "--json")).out) as { blocks: { at: string }[] }).blocks
      .map((one) => one.at)
      .toSorted();
  const there = [shell, chat, page].toSorted();
  same("the tiles that were opened", await all(), there);
  for (const [kind, code] of [
    ["phux.terminal/shell", 2],
    ["nobody.here/thing", 2],
    ["phux.agent/session", 2],
  ] as const)
    same(
      `no tile of ${kind}`,
      (await p.phux(["resource", "open", kind, "--session", "tiles"])).code,
      code,
    );
  same("nothing is left of those", await all(), there);

  const key = "5a".repeat(16);
  same("a key of nothing", (await p.phux(["resource", "made", key])).code, 1);
  const own = await p.does(
    "spawn",
    "--session",
    "tiles",
    "--idempotency-key",
    key,
    "--",
    "sleep",
    "9",
  );
  same("what a key made", (await p.does("resource", "made", key)).out, own.out);
  await p.does("kill", "--yes", own.out.trim());

  const text = await p.does("resource", "call", page, "text", '{"up":0,"then":9}', "--json");
  const said = JSON.parse(text.out) as { method: string; result: { up: number } };
  same("what a tile answers", [said.method, said.result.up], ["text", 0]);
  const read = ["resource", "call", chat, "read"];
  same("arguments under no name", (await p.phux([...read, '{"after":0}'])).code, 2);
  await p.does(...read, '{"after":0}', "--format", "chat.read/1");
  const codes: number[] = [];
  for (const words of [["nope"], ["text", "{"]])
    codes.push((await p.phux(["resource", "call", page, ...words])).code);
  const end = await p.phux(["resource", "call", shell, "end", "--json"]);
  const no = JSON.parse(end.err) as { error: { code: string } };
  same("a dangerous one without a yes", no.error.code, "confirmation_required");
  same("no such method, no JSON, no yes", [...codes, end.code], [2, 2, 2]);
  same("it still runs", await all(), there);
  await p.does("kill", "--yes", "tiles");
}

/** An agent in a tab of its own that is there when it has ended, and that asking twice starts once. */
async function launches(p: Person): Promise<void> {
  const acme = plugin(p, "example.acme", "acme");
  p.write(
    "example.acme/integrations/acme.toml",
    `schema_version = 1
id = "acme"
display_name = "Acme"
kind = "terminal-agent"
[session_identity]
mode = "native-or-phux"
native_env = "PHUX_ACME_SESSION_ID"
restore = "external-cli"
fresh_args = ["--session-id", "\${PHUX_AGENT_SESSION_ID}"]
resume_args = ["--resume", "\${PHUX_AGENT_SESSION_ID}"]
[agent_identity]
name = "acme"
kind = "acme"
[launch]
command = ["/bin/sh", "\${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
`,
  );
  p.write("example.acme/agent.sh", 'echo ran >> "$HOME/acme.ran"\n');
  await p.does("plugin", "link", acme);
  await p.does("new", "--json", "-s", "agents", "--", "sleep", "600");
  const key = "0123456789abcdef0123456789abcdef";
  const args = ["launch", "acme", "--session", "agents", "--name", "the task", "--retain"];
  const start = async (): Promise<unknown> =>
    table(JSON.parse((await p.does(...args, "--idempotency-key", key, "--json")).out))[
      "terminal_id"
    ];
  const first = await start();
  await until(
    () => existsSync(p.at("acme.ran")),
    () => "the agent",
  );
  same("asked again under its key", await start(), first);
  same("how often the agent ran", p.text("acme.ran"), "ran\n");
  await p.does("kill", "--yes", "agents:the task");
  await p.does("kill", "--yes", "agents");
  await p.does("plugin", "unlink", "example.acme");
}

/** A program in a block may do no more through a plugin than by itself. */
async function agent(p: Person): Promise<void> {
  const socket = p.at("run/phux2.sock");
  const server = Bun.spawn([p.home.phux, "--socket", socket, "server", "--no-seed"], {
    // A block also gets what /etc/environment says, and GitHub's names a folder for the settings there.
    env: { ...p.home.env, XDG_CONFIG_HOME: p.at(".config") },
    cwd: p.home.folder,
    stdio: ["ignore", "ignore", "ignore"],
  });
  try {
    await until(
      () => existsSync(socket),
      () => "the server",
    );
    await keeps(p);
    await values(p);
    await tiles(p);
    await launches(p);
    const ended = (await p.does("spawn", "--retain", "--", "true")).out.trim();
    const said: string[] = [];
    for (const [name, typed] of [
      ["itself", "relaunch --approve-raw"],
      ["plugin", "board agree"],
    ] as const) {
      const script = p.write(
        `${name}.sh`,
        `"$HOME/bin/phux" ${typed} '${ended}' > "$HOME/part" 2>&1; echo "code $?" >> "$HOME/part"; mv "$HOME/part" "$HOME/${name}.said"\n`,
      );
      await p.does("spawn", "--retain", "--", "sh", script);
      await until(
        () => existsSync(p.at(`${name}.said`)),
        () => `what ${name} was told`,
      );
      said.push(p.text(`${name}.said`));
    }
    same("what an agent is told through a plugin", said[1], said[0]);
    if (said[0]?.includes("code 0") !== false) throw new Failure(`it agreed: ${String(said[0])}`);
  } finally {
    server.kill("SIGTERM");
    await server.exited;
  }
}

export async function wordsCheck(program: string, say: (line: string) => void): Promise<void> {
  const p = new Person(program);
  try {
    await words(p);
    say("ok  words: a plugin that is on answers to its word, and phux's own words stay phux's");
    await agent(p);
    say("ok  words: an agent may do no more through one");
    // It is for Omarchy, which is a Linux.
    if (process.platform !== "linux") return;
    await desktops(program);
    say("ok  words: phux omarchy puts itself into a desktop and takes itself out again");
  } finally {
    p.gone();
  }
}
