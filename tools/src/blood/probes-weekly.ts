// What most people meet in a week: moving around, scrolling by key, finding
// things, key modes, and the look of the bar and the sidebar.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { answered, focused, reaches, ready, secondTab, split, width, type Probe } from "./probe.ts";
import { eventually, expect, until, type Client } from "./rig.ts";

/** Opens a list with a prefix key, types to filter it, then takes the first row. */
async function pick(c: Client, opens: string, text: string): Promise<void> {
  await answered(c, async () => c.leader(opens));
  await answered(c, () => c.type(text));
  c.type("\r");
}

/** The base64 a copy of `text` puts in an OSC 52, without its padding. */
const copied = (text: string): string =>
  `\x1b]52;c;${Buffer.from(text).toString("base64").replace(/=+$/, "")}`;

const key = (chord: string, action: string): string => `"${chord}" = ${action}\n`;

export const WEEKLY: Record<string, Probe> = {
  "pick-tab": {
    covers: ["action:tab-picker"],
    async run(c) {
      const first = await ready(c);
      await c.leader(",");
      c.type("\x15plumbing\r");
      await c.sees("plumbing");
      await secondTab(c);
      await pick(c, "w", "plumbing");
      await c.sees("ready");
      await reaches(c, "picked", first, "the picked tab to get the typing");
    },
  },
  "move-tab": {
    covers: ["action:move-tab"],
    async run(c) {
      await ready(c);
      const second = await secondTab(c);
      await c.leader("<", "1");
      await c.sees("ready");
      await c.leader("0");
      await c.sees("tab-two");
      await reaches(c, "moved", second, "the moved tab to be tab 0");
    },
  },
  "pane-numbers": {
    covers: ["action:display-panes", "overlay:PaneNumbers"],
    async run(c) {
      const [first, second] = await split(c, "%");
      await reaches(c, "right", second, "the new pane to have the focus");
      await answered(c, () => c.type("\x01i"));
      await answered(c, () => c.type("1"));
      await reaches(c, "numbered", first, "1 to go to the first pane");
    },
  },
  "kill-session": {
    covers: ["action:kill-session"],
    config: `[keybindings.prefix-table]\n${key("m", '"kill-session"')}`,
    async run(c) {
      await ready(c);
      await answered(c, async () => c.leader("m"));
      expect((await c.server.sessions()).includes("work"), "a question before it ends");
      c.type("y");
      await until(async () => !(await c.server.sessions()).includes("work"), "it to end", {
        show: c.screen,
      });
    },
  },
  "keyboard-in-sidebar": {
    covers: ["action:focus-sidebar", "overlay:SidebarCursor"],
    async run(c) {
      const pane = await ready(c);
      await answered(c, async () => c.leader("e"));
      // Nothing shows that a key was kept, so this waits long enough for it to arrive.
      c.type("jk");
      await Bun.sleep(500);
      expect(!(await c.server.text(pane)).includes("jk"), "keys to stay out of the pane");
      await answered(c, () => c.type("\x1b"));
      await reaches(c, "back", pane, "Esc to go back to the pane");
    },
  },
  "context-menu": {
    covers: ["action:context-menu", "overlay:ContextMenu"],
    config: `[keybindings.prefix-table]\n${key("m", '"context-menu"')}`,
    async run(c) {
      const pane = await ready(c);
      await c.leader("m");
      await c.sees("Zoom");
      c.type("\x1b");
      await c.loses("Zoom");
      await reaches(c, "closed", pane, "Esc to go back to the pane");
    },
  },
  "find-in-panes": {
    covers: ["action:find-in-panes", "action:find-jump"],
    config: `[keybindings.prefix-table]\n${key("m", '"find-in-panes"')}`,
    async run(c) {
      await ready(c);
      c.line("echo need''le; seq 100");
      await c.sees("100");
      await c.loses("needle");
      await answered(c, async () => c.leader("m"));
      c.type("needle\r");
      await c.sees("needle", " up");
      c.type("\r");
      await c.sees("needle\n");
    },
  },
  "jump-to-command": {
    covers: ["action:jump-to-command"],
    config: `[keybindings.prefix-table]\n${key("m", '"jump-to-command"')}`,
    async run(c) {
      await ready(c);
      // As `shell-integration` has dash mark its prompts.
      c.line(String.raw`PS1="$(printf '\033]133;D;0\007\033]133;A\007$ \033]133;B\007')"`);
      c.line("echo need''le; seq 3000");
      await c.sees("2999");
      c.line("echo later; seq 100");
      await c.sees("100");
      await answered(c, async () => c.leader("m"));
      await c.sees("Go to a command", "echo later", " up");
      c.type("need\r");
      // Only what it printed reads so.
      await c.sees("needle");
    },
  },
  "pick-link": {
    covers: ["action:url-picker"],
    async run(c) {
      await ready(c);
      c.line("echo https://one.example/a");
      await c.sees("https://one.example/a");
      await answered(c, async () => c.leader("U"));
      c.type("\r");
      await until(() => c.wrote().includes(copied("https://one.example/a")), "the link copied", {
        show: c.screen,
      });
    },
  },
  "key-mode": {
    covers: ["action:enter-mode", "action:exit-mode"],
    async run(c) {
      const [first] = await split(c, "%");
      await width(c, first, (cols) => cols < 60, "the split to be sized");
      const before = (await c.server.screen(first)).cols;
      await c.leader("R");
      c.type("HH");
      await width(c, first, (cols) => cols <= before - 8, "H twice to move the divider");
      await answered(c, () => c.type("\r"));
      await focused(c, "typing-again");
    },
  },
  "key-mode-stays": {
    covers: ["action:enter-mode", "action:exit-mode"],
    config: `[keybindings.modes.resize]\n${key("r", '"reload-config"')}`,
    async run(c) {
      const pane = await ready(c);
      await c.leader("R");
      await c.sees("resize");
      c.type("r");
      await c.sees("config reloaded");
      c.type("eaten");
      await c.server.run("upgrade", "--json");
      // Only a client that is back lists what was made since.
      await c.server.create("later");
      await c.sees("later", "resize");
      c.type("eaten");
      await answered(c, () => c.type("\r"));
      await c.loses("resize");
      await reaches(c, "left", pane, "typing to go to the pane again");
      expect(!(await c.server.text(pane)).includes("eaten"), "the mode to keep its keys");
    },
  },
  "reload-config": {
    covers: ["action:reload-config"],
    config: `[keybindings.prefix-table]\n${key("m", '"reload-config"')}`,
    async run(c) {
      await ready(c);
      const path = join(c.folder, "config/phux/config.toml");
      writeFileSync(path, `[keybindings.prefix-table]\n${key("M", '"new-tab"')}`);
      await c.leader("m");
      // Nothing need say that the new keys are in, so this presses one until it works.
      await eventually(async () => {
        await c.leader("M");
        expect((await c.server.tabs(c.session)) > 1, "the new key to work");
      });
    },
  },
  "scroll-keys": {
    covers: [
      "action:scroll-page-up",
      "action:scroll-page-down",
      "action:scroll-half-page-up",
      "action:scroll-half-page-down",
      "action:scroll-to-top",
      "action:scroll-to-bottom",
    ],
    config:
      "[keybindings.global]\n" +
      key("F5", '"scroll-page-up"') +
      key("F6", '"scroll-page-down"') +
      key("F7", '"scroll-half-page-up"') +
      key("F8", '"scroll-half-page-down"') +
      key("F9", '"scroll-to-top"') +
      key("F10", '"scroll-to-bottom"'),
    async run(c) {
      await ready(c);
      c.line("seq 1001 $((1100+100))");
      await c.sees("1200");
      const [pageUp, pageDown] = ["\x1b[15~", "\x1b[17~"];
      const [halfUp, halfDown] = ["\x1b[18~", "\x1b[19~"];
      const [top, bottom] = ["\x1b[20~", "\x1b[21~"];
      for (const [up, down] of [
        [pageUp, pageDown],
        [halfUp, halfDown],
        [top, bottom],
      ] as const) {
        c.type(up);
        await c.loses("1200");
        c.type(down);
        await c.sees("1200");
      }
      c.type(top);
      await c.sees("ready");
      c.type(bottom);
      await c.sees("1200");
    },
  },
  "type-to-all": {
    covers: ["action:sync-panes"],
    async run(c) {
      const [first, second] = await split(c, "%");
      const both = async (word: string): Promise<boolean> =>
        (await c.server.text(first)).includes(word) && (await c.server.text(second)).includes(word);
      await c.leader("y");
      c.line("echo everywhere");
      await until(async () => both("everywhere"), "both panes to get it", { show: c.screen });
      await c.leader("y");
      await focused(c, "one-only");
      expect(!(await both("one-only")), "only one pane to get it afterwards");
    },
  },
  "copy-mode-stays": {
    covers: ["config:keybindings.copy-mode-stay"],
    config: "[keybindings]\ncopy-mode-stay = true\n",
    async run(c) {
      const pane = await ready(c);
      await answered(c, async () => c.leader("["));
      for (const each of "k0v$y") {
        c.type(each);
        await Bun.sleep(100);
      }
      await until(() => c.wrote().includes("\x1b]52;c;"), "a copy", { show: c.screen });
      c.type("jjj");
      await Bun.sleep(500);
      expect(!(await c.server.text(pane)).includes("jjj"), "copy mode to keep the keys");
      await answered(c, () => c.type("\x1b"));
      await focused(c, "typing-again");
    },
  },
  "sidebar-right": {
    covers: ["config:sidebar.position", "config:sidebar.width"],
    config: '[sidebar]\nposition = "right"\nwidth = 30\n',
    async run(c) {
      const pane = await ready(c);
      // It opens by itself where the panes keep 80 columns.
      await c.resize(130, 30);
      await width(c, pane, (cols) => cols >= 96 && cols <= 101, "30 columns to be kept");
      await eventually(async () => {
        expect((await c.find("ready")).x < 5, "the pane to be on the left");
        expect((await c.find("Sessions")).x >= 95, "the sidebar to be on the right");
      });
    },
  },
  "small-terminal": {
    covers: ["config:chrome.min-pane-cols"],
    config: "[chrome]\nmin-pane-cols = 85\n",
    async run(c) {
      await width(c, await ready(c), (cols) => cols > 90, "the sidebar to give up its room");
    },
  },
  "bar-widgets": {
    covers: ["widget:text", "widget:time", "widget:button", "widget:spacer"],
    config:
      "[status]\n" +
      'left = [{ kind = "text", value = "LEFT" }, { kind = "spacer" }, ' +
      '{ kind = "button", label = "PRESS", action = "new-tab" }]\n' +
      'right = [{ kind = "time", format = "year-%Y" }]\n',
    async run(c) {
      await ready(c);
      await c.sees("LEFT", "PRESS", `year-${new Date().getFullYear()}`);
      const [left, press] = [await c.find("LEFT"), await c.find("PRESS")];
      expect(press.x - left.x >= 8, "the spacer to keep them apart");
      const at = `${press.x + 2};${press.y + 1}`;
      c.type(`\x1b[<0;${at}M\x1b[<0;${at}m`);
      await until(async () => (await c.server.tabs(c.session)) === 2, "a click to press it", {
        show: c.screen,
      });
    },
  },
  "theme-colour": {
    covers: ["config:[theme]"],
    config: '[theme]\naccent = "#12ab34"\n',
    async run(c) {
      await ready(c);
      await until(() => c.wrote().includes("8;2;18;171;52"), "the accent to be used");
    },
  },
  "take-the-keyboard": {
    covers: ["action:take-input", "action:give-input"],
    async run(c) {
      const pane = await ready(c);
      let turn = 0;
      // Whether another client's typing arrives, given a second for it.
      const typed = async (): Promise<boolean> => {
        const word = `word-${++turn}-`;
        await c.server.try("send-keys", pane, `echo ${word}`, "Enter");
        await Bun.sleep(1000);
        return (await c.server.text(pane)).includes(word);
      };
      await until(typed, "another client's typing to arrive");
      await c.leader("W");
      await until(async () => !(await typed()), "it to be refused while this one has the keyboard");
      expect(!(await typed()), "it to stay refused");
      await c.leader("g");
      await until(typed, "it to arrive again afterwards");
    },
  },
};
