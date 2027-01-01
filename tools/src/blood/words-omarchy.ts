// `phux omarchy` in homes that look like an Omarchy desktop.
import { existsSync, lstatSync, mkdirSync, readFileSync, symlinkSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { run } from "./packed.ts";
import { has, Person, same } from "./words-home.ts";

const MENU = ".config/omarchy/extensions/omarchy-menu.jsonc";
const HOOK = ".config/omarchy/hooks/theme-set.d/phux";
const CONFIG = ".config/phux/config.toml";
const THEME = ".local/state/omarchy/current/theme/colors.toml";
const MENU_OF_MINE = '{\n  // a note\n  "mine": {"label":"Mine"}\n}\n';
const BEGINS = ">>> phux: managed by `phux omarchy setup`; `phux omarchy remove` deletes it";
const COLORS = ["accent", "foreground", "background", "cursor"]
  .concat(Array.from({ length: 16 }, (_, i) => `color${String(i)}`))
  .map((name) => `${name} = "#7aa2f7"\n`)
  .join("");

function desktop(program: string, kind: "lua" | "conf"): Person {
  const p = new Person(program);
  mkdirSync(p.at(".local/share/omarchy"), { recursive: true });
  p.write(THEME, COLORS);
  p.write(`.config/hypr/hyprland.${kind}`, "");
  return p;
}

const status = async (p: Person): Promise<unknown> =>
  JSON.parse((await p.does("omarchy", "status", "--json")).out);

async function usual(p: Person): Promise<void> {
  const binds = ".config/hypr/bindings.lua";
  const was = { [binds]: "-- mine\nx = 1\n", [MENU]: MENU_OF_MINE };
  p.write(MENU, MENU_OF_MINE);
  // As it is for those who keep their settings in a repository.
  const real = p.write("dotfiles/bindings.lua", was[binds] ?? "");
  symlinkSync(real, p.at(binds));
  const all = () =>
    Object.keys(was)
      .concat(CONFIG, ".config/hypr/autostart.lua", HOOK)
      .map((path) => p.text(path));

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
  same("what is in place", await status(p), { schema_version: 1, checks: every });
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

/** What phux 2.0.2 wrote, with `phux` as its path. */
function written(phux: string): Map<string, string> {
  const text = readFileSync(repoPath("tools/src/blood/omarchy-2.0.2.txt"), "utf8");
  return new Map(
    text
      .replaceAll("{PHUX}", phux)
      .split(/^=== /m)
      .slice(1)
      .map((part) => [part.slice(0, part.indexOf("\n")), part.slice(part.indexOf("\n") + 1)]),
  );
}

/** A desktop that phux 2.0.2 was set up on, with `mine` before its lines and `after` behind them. */
async function older(p: Person, kind: "lua" | "conf"): Promise<void> {
  const [binds, starts] = [`.config/hypr/bindings.${kind}`, `.config/hypr/autostart.${kind}`];
  const old = written(p.home.phux);
  const had = new Map([
    [binds, `mine\n\n${old.get(binds) ?? ""}after\n`],
    [starts, old.get(starts) ?? ""],
    [MENU, old.get(MENU) ?? ""],
    [HOOK, old.get(HOOK) ?? ""],
  ]);
  for (const [path, text] of had) p.write(path, text);
  await p.does("omarchy", "setup");
  for (const [path, text] of had) same(`${path} of 2.0.2 after a setup`, p.text(path), text);
  await p.does("omarchy", "remove");
  same("what 2.0.2 had put between", p.text(binds), "mine\nafter\n");
  same("what 2.0.2 had put alone", p.text(starts), "");
  same("the menu of 2.0.2", p.text(MENU), "{\n}\n");
  same("the hook of 2.0.2", existsSync(p.at(HOOK)), false);
}

/** Files as people have them, and what was chosen before. */
async function kept(p: Person): Promise<void> {
  const binds = ".config/hypr/bindings.conf";
  p.write(binds, "no newline");
  p.write(MENU, "");
  await p.does("config", "distro", "use", "starter");
  const base = /^extends = .*$/m.exec(p.text(CONFIG))?.[0];
  const own = p.write("own/colors.toml", COLORS);
  await p.does("theme", "set", "--file", own);
  await p.does("omarchy", "setup");
  const [first = ""] = [written(p.home.phux).get(binds)];
  same("a file without a last newline", p.text(binds), `no newline\n\n${first}`);
  // Omarchy takes the commas before a brace away itself.
  const rows = p
    .text(MENU)
    .replace(/^\/\/.*$/gm, "")
    .replace(/,\s*}\s*$/, "}");
  same("the rows of an empty menu", Object.keys(JSON.parse(rows) as object), [
    "install.ai.phux-rune",
    "learn.phux-keybindings",
  ]);
  has("a theme of one's own", p.text(CONFIG), `file = "${own}"`);
  await p.does("omarchy", "remove");
  same("a file without a last newline, afterwards", p.text(binds), "no newline\n");
  same("the distro from before", /^extends = .*$/m.exec(p.text(CONFIG))?.[0], base);
  has("a theme of one's own, afterwards", p.text(CONFIG), `file = "${own}"`);
}

/** No folder for the menu, and a theme that the config names beside the file. */
async function bare(p: Person): Promise<void> {
  await p.does("omarchy", "setup");
  same("no menu", existsSync(p.at(MENU)), false);
  p.write(CONFIG, p.text(CONFIG).replace("[theme]\n", '[theme]\nname = "nord"\n'));
  await p.does("omarchy", "remove");
  const now = p.text(CONFIG);
  has("the theme that is named", now, 'name = "nord"');
  same("the theme of Omarchy", now.includes("colors.toml"), false);
  await p.does("theme", "off");
  same("no theme at all", p.text(CONFIG).includes("nord"), false);
}

export async function desktops(program: string): Promise<void> {
  const each: [(p: Person) => Promise<void>, "lua" | "conf"][] = [
    [usual, "lua"],
    [(p) => older(p, "lua"), "lua"],
    [(p) => older(p, "conf"), "conf"],
    [kept, "conf"],
    [bare, "lua"],
  ];
  for (const [check, kind] of each) {
    const p = desktop(program, kind);
    try {
      await check(p);
    } finally {
      p.gone();
    }
  }
}
