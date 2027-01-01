// The words that plugins bring to phux, as somebody types them: who answers to one, and that what runs is the script and
// nothing of phux in between. Then `phux omarchy` in a home that looks like an Omarchy desktop.
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync } from "node:fs";
import { copyFileSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { Home, run, until } from "./packed.ts";

interface Ran {
  code: number;
  out: string;
  err: string;
}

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

function same(what: string, got: unknown, want: unknown): void {
  const [a, b] = [JSON.stringify(got), JSON.stringify(want)];
  if (a !== b) throw new Failure(`${what}: ${a.slice(0, 2000)}, not ${b.slice(0, 2000)}`);
}

function has(what: string, text: string, part: string): void {
  if (!text.includes(part)) throw new Failure(`${what}: no ${part} in ${text.slice(0, 2000)}`);
}

class Person {
  readonly home = new Home(mkdtempSync(join(tmpdir(), "bw.")), "phux2.sock");

  constructor(program: string) {
    for (const name of ["run", "bin"]) mkdirSync(this.at(name), { mode: 0o700 });
    copyFileSync(program, this.home.phux);
  }

  at(path: string): string {
    return join(this.home.folder, path);
  }

  text(path: string): string {
    return readFileSync(this.at(path), "utf8");
  }

  write(path: string, text: string): string {
    mkdirSync(dirname(this.at(path)), { recursive: true });
    writeFileSync(this.at(path), text);
    return this.at(path);
  }

  async phux(args: readonly string[], input = ""): Promise<Ran> {
    const ran = Bun.spawn([this.home.phux, ...args], {
      env: this.home.env,
      cwd: this.home.folder,
      stdin: new TextEncoder().encode(input),
      stdout: "pipe",
      stderr: "pipe",
    });
    const [out, err, code] = await Promise.all([ran.stdout.text(), ran.stderr.text(), ran.exited]);
    return { code, out, err };
  }

  async does(...args: string[]): Promise<Ran> {
    const ran = await this.phux(args);
    if (ran.code !== 0) throw new Failure(`phux ${args.join(" ")} failed: ${ran.out}${ran.err}`);
    return ran;
  }

  plugin(id: string, word: string): string {
    this.write(`${id}/show.sh`, SHOW);
    this.write(`${id}/phux-plugin.toml`, manifest(id, word));
    return this.at(id);
  }
}

/** What a word runs, and when it runs nothing. */
async function words(p: Person): Promise<void> {
  const board = p.plugin("example.board", "board");
  await p.does("plugin", "link", "--disabled", board);
  const off = await p.phux(["board", "show"]);
  same("the word of a plugin that is off", [off.code, off.out], [2, ""]);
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

  const again = await p.does("plugin", "link", p.plugin("example.other", "board"));
  for (const id of ["example.board", "example.other"]) has("who turns on a second", again.err, id);
  const two = await p.phux(["board", "show"]);
  same("two with one word", [two.code, two.out], [2, ""]);
  for (const id of ["example.board", "example.other"]) has("two with one word", two.err, id);
  await p.does("plugin", "unlink", "example.other");

  for (const word of ["ls", "new", "mission"]) {
    const taken = await p.does("plugin", "link", p.plugin("example.taken", word));
    has("a word that is phux's", taken.err, `\`phux ${word}\` is phux's own`);
    has("a word that is phux's", (await p.phux([word, "show"])).err, "phux: error");
    await p.does("plugin", "unlink", "example.taken");
  }
  const bad = await p.phux(["plugin", "link", p.plugin("example.bad", "Bad Word")]);
  has("a word that is none", bad.err, "plugin command must be one word");
}

/** A program in a block may do no more through a plugin than by itself. */
async function agent(p: Person): Promise<void> {
  const socket = p.at("run/phux2.sock");
  const server = Bun.spawn([p.home.phux, "--socket", socket, "server", "--no-seed"], {
    env: p.home.env,
    cwd: p.home.folder,
    stdio: ["ignore", "ignore", "ignore"],
  });
  try {
    await until(
      () => existsSync(socket),
      () => "the server",
    );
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

const BEGINS = ">>> phux: managed by `phux omarchy setup`; `phux omarchy remove` deletes it";
const COLORS = ["accent", "foreground", "background", "cursor"]
  .concat(Array.from({ length: 16 }, (_, i) => `color${String(i)}`))
  .map((name) => `${name} = "#7aa2f7"\n`)
  .join("");

async function omarchy(p: Person): Promise<void> {
  const [binds, menu] = [
    ".config/hypr/bindings.lua",
    ".config/omarchy/extensions/omarchy-menu.jsonc",
  ];
  const was = {
    [binds]: "-- mine\nx = 1\n",
    [menu]: '{\n  // a note\n  "mine": {"label":"Mine"}\n}\n',
  };
  mkdirSync(p.at(".local/share/omarchy"), { recursive: true });
  p.write(".local/state/omarchy/current/theme/colors.toml", COLORS);
  p.write(".config/hypr/hyprland.lua", "");
  p.write(menu, was[menu] ?? "");
  // As it is for those who keep their settings in a repository.
  const real = p.write("dotfiles/bindings.lua", was[binds] ?? "");
  symlinkSync(real, p.at(binds));
  const all = () =>
    Object.keys(was)
      .concat(
        ".config/phux/config.toml",
        ".config/hypr/autostart.lua",
        ".config/omarchy/hooks/theme-set.d/phux",
      )
      .map((path) => p.text(path));
  const checks = async (): Promise<unknown> =>
    JSON.parse((await p.does("omarchy", "status", "--json")).out);

  const before = await run(
    ["find", p.at(".config"), "-type", "f", "-exec", "cksum", "{}", "+"],
    p.home.env,
  );
  await p.does("omarchy", "setup", "--dry-run");
  same(
    "a look changes nothing",
    await run(["find", p.at(".config"), "-type", "f", "-exec", "cksum", "{}", "+"], p.home.env),
    before,
  );

  await p.does("omarchy", "setup");
  const first = all();
  const every = {
    omarchy: true,
    distro: true,
    theme: true,
    theme_hook: true,
    desktop_keys: true,
    autostart: true,
    menu: true,
    hyprland_config: true,
  };
  same("what is in place", await checks(), { schema_version: 1, checks: every });
  await p.does("omarchy", "setup");
  same("a second time changes nothing", all(), first);
  same("a link stays one", lstatSync(p.at(binds)).isSymbolicLink(), true);
  has("what it leads to", readFileSync(real, "utf8"), `-- mine\nx = 1\n\n-- ${BEGINS}\n`);
  const { out } = await p.does("omarchy", "keys");
  has(
    "the keys",
    out,
    `${"PREFIX".padEnd(32)} → C-Space\nM-Enter${" ".repeat(25)} → Split below\n`,
  );

  // What its owner wrote behind a block that lost its end is not phux's to take.
  const broken = p.text(binds).replace("-- <<< phux\n", "y = 2\n");
  p.write(binds, broken);
  const rest = all();
  for (const action of ["setup", "remove"]) {
    const no = await p.phux(["omarchy", action]);
    same(`${action} with a block without an end`, no.code, 1);
    has(
      `${action} with a block without an end`,
      no.err,
      "bindings.lua: phux's block that begins at line 4 has no end",
    );
    same(`${action} with a block without an end`, all(), rest);
  }
  p.write(binds, first[0] ?? "");

  const gone: unknown = JSON.parse((await p.does("omarchy", "remove", "--json")).out);
  has("what remove says", JSON.stringify(gone), '"command":"omarchy remove","ok":true');
  for (const [path, text] of Object.entries(was)) same(`${path} afterwards`, p.text(path), text);
  has("a second time", (await p.does("omarchy", "remove")).out, "nothing to remove");
  same("an argument that it lacks", (await p.phux(["omarchy", "setup", "--jsn"])).code, 2);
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
    await omarchy(p);
    say("ok  words: phux omarchy puts itself into a desktop and takes itself out again");
  } finally {
    rmSync(p.home.folder, { recursive: true, force: true });
  }
}
