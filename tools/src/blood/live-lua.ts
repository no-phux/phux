// The part of the live check about the person's init.lua: its keys, its questions, and what it has
// the client do, with the same files that the other clients are checked with.
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Server, until } from "./live.ts";
import { Failure } from "../lib/command.ts";
import type { Two } from "./live-two.ts";

const DESK = "desk";
const WORK = "work";
const SAMPLES = "blood/desktop/scripts/lua";

const INIT = `require("greet")
require("layer")
require("window")
package.loaded["sessions"] = nil
rex.unbind("ctrl+alt+s")
require("sessions")
rex.mode("walk", { exclusive = true })
rex.bind("ctrl+alt+n", "client.mode.enter", { name = "walk" })
rex.action{ name = "walked", title = "Walked", run = function() rex.log("warn", "walked") end }
rex.bind("walk/w", "walked")
rex.bind("walk/q", "client.mode.exit")
rex.bind("ctrl+alt+o", function()
  rex.log("warn", "hello " .. tostring(rex.ui.input{ title = "Your name", placeholder = "Ada" }))
end)
rex.bind("ctrl+alt+l", function() rex.log("warn", "off it goes") while true do end end)
rex.bind("ctrl+alt+p", function() while true do rex.log("warn", "on and on") end end)
rex.bind("ctrl+alt+d", "pane.split", { direction = "right" })
`;

/** A config with the init.lua above and the files that it takes. */
function prepare(config: string): void {
  mkdirSync(config, { recursive: true });
  writeFileSync(
    join(config, "config.toml"),
    '[defaults]\nshell = "/bin/sh"\n[keybindings.global]\n"C-M-r" = "reload-config"\n',
  );
  writeFileSync(join(config, "init.lua"), INIT);
  for (const name of ["greet", "layer", "window"])
    copyFileSync(join(SAMPLES, `${name}.lua`), join(config, `${name}.lua`));
  copyFileSync("examples/lua/sessions.lua", join(config, "sessions.lua"));
}

export async function luaCheck(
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
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n${text()}`);
    }
    say(`ok  ${what}`);
  };
  const config = join(desk.env["XDG_CONFIG_HOME"] ?? "", "phux");
  try {
    prepare(config);
    await desk.start();
    await server.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    server.run("new", "--json", "-s", "elsewhere", "--", "/bin/sh");
    keys(
      `clear; PHUX_BIN=${phux} ${resolve(client)} attach ${server.socket} --name ${WORK}`,
      "Enter",
    );
    await step("attached with an init.lua", () => text().includes("Your session is live"));
    keys("Enter");

    keys("C-M-g");
    await step("a Lua key asks for a choice", () => text().includes("Pick a greeting"));
    keys("hell");
    keys("Enter");
    await step("the choice comes back to Lua", () => text().includes("picked hello"));
    keys("C-M-o");
    await step("a key with a function asks for a line", () => text().includes("Your name"));
    keys("Grace", "Enter");
    await step("the line comes back too", () => text().includes("hello Grace"));

    keys("C-M-n");
    keys("w");
    await step("a key in a Lua mode runs", () => text().includes("walked"));
    keys("q");
    keys("C-M-d");
    await step("a Lua key splits a pane", () => server.panes(WORK).length === 2);

    keys("C-M-k");
    await step("a layer opens and closes by its id", () => text().includes("Layer closed by id"));
    keys("Escape");
    await step("its pane is gone", () => server.panes(WORK).length === 2);
    keys("C-M-w");
    await step("windows are made", () => text().includes("New windows returned"));
    keys("Escape");
    await step("with all their panes", () => server.panes(WORK).length === 5);

    for (const [key, said] of [
      ["C-M-l", "off it goes"],
      ["C-M-p", "on and on"],
    ] as const) {
      keys(key);
      await step(`${key} runs without an end`, () => text().includes(said));
      keys("C-M-r");
      await step("reading the file again stops it", () => text().includes("what still ran was"));
      keys("C-M-o");
      await step("and the keys work again", () => text().includes("Your name"));
      keys("Escape");
      await step("the question is gone", () => !text().includes("Your name"));
    }

    writeFileSync(join(config, "init.lua"), "this is no lua");
    keys("C-M-r");
    await step("a mistake in the file is said", () => text().includes("lua: "));
    keys("C-M-s");
    await step("the last good keys stay", () => text().includes("Switch session"));
    keys("else");
    keys("Enter");
    await step("sessions.lua goes to the session", () => /elsewhere .*\+ session/.test(text()));
    keys("C-a", "d");
    await step("detached after the Lua", () => !text().includes("+ new tab"));
  } finally {
    await server.close();
    await desk.close();
  }
}

/** The same against a server of protocol 2.0, for what the client does there in another way. */
export async function luaTwoCheck(
  two: Two,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  const desk = new Server(phux);
  const home = mkdtempSync(join(tmpdir(), "bphux2-"));
  const socket = join(home, "phux2.sock");
  const text = (): string => desk.screen(DESK).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const divided = (): boolean =>
    text()
      .split("\n")
      .filter((line) => line.split("│").length > 2).length > 12;
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n${text()}`);
    }
    say(`ok  ${what}`);
  };
  prepare(join(desk.env["XDG_CONFIG_HOME"] ?? "", "phux"));
  const server = Bun.spawn([resolve(two.server), "--dir", home, "--name", "here"], {
    env: desk.env,
    stdio: ["ignore", "ignore", "ignore"],
  });
  try {
    await desk.start();
    await until("the 2.0 server to be there", () => existsSync(socket));
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    keys(`clear; PHUX_BIN=${resolve(phux)} ${resolve(two.client)} attach ${socket}`, "Enter");
    await step("attached to a 2.0 server with an init.lua", () => text().includes("+ session"));
    keys("Enter");
    keys("C-M-g");
    await step("a Lua key asks there too", () => text().includes("Pick a greeting"));
    keys("hell");
    keys("Enter");
    await step("and hears the answer", () => text().includes("picked hello"));
    keys("C-M-n");
    keys("w");
    await step("a key in a Lua mode runs there", () => text().includes("walked"));
    keys("q");
    keys("C-M-d");
    await step("a Lua key splits a 2.0 pane", divided);
    keys("C-M-k");
    await step("a box opens there and closes by its id", () =>
      text().includes("Layer closed by id"),
    );
    keys("Escape");
    keys("C-a", "d");
    await step("detached after the Lua there", () => !text().includes("+ session"));
  } finally {
    server.kill("SIGTERM");
    await server.exited;
    await desk.close();
    rmSync(home, { recursive: true, force: true });
  }
}
