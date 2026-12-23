// What most people meet in a week: moving around, scrolling by key, finding
// things, key modes, and the look of the bar and the sidebar.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { focused, ready, secondTab, split, width, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

/** Types at a list that filters, then takes the first row. */
async function pick(c: Client, text: string): Promise<void> {
  await Bun.sleep(300);
  c.type(text);
  await Bun.sleep(500);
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
      await c.leader("w");
      await pick(c, "plumbing");
      await c.sees("ready");
      expect((await focused(c, "picked")) === first, "the picked tab to get the typing");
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
      expect((await focused(c, "moved")) === second, "the moved tab to be tab 0");
    },
  },
  "pane-numbers": {
    covers: ["action:display-panes", "overlay:PaneNumbers"],
    async run(c) {
      const [first, second] = await split(c, "%");
      expect((await focused(c, "right")) === second, "the new pane to have the focus");
      c.type("\x01i");
      await Bun.sleep(300);
      c.type("1");
      await Bun.sleep(300);
      expect((await focused(c, "numbered")) === first, "1 to go to the first pane");
    },
  },
  "kill-session": {
    covers: ["action:kill-session"],
    config: `[keybindings.prefix-table]\n${key("m", '"kill-session"')}`,
    async run(c) {
      await ready(c);
      await c.leader("m");
      await Bun.sleep(500);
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
      await c.leader("e");
      c.type("jk");
      await Bun.sleep(300);
      expect(!(await c.server.text(pane)).includes("jk"), "keys to stay out of the pane");
      c.type("\x1b");
      await Bun.sleep(300);
      expect((await focused(c, "back")) === pane, "Esc to go back to the pane");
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
      expect((await focused(c, "closed")) === pane, "Esc to go back to the pane");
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
      await c.leader("m");
      await Bun.sleep(300);
      c.type("needle\r");
      await Bun.sleep(1000);
      c.type("\r");
      await c.sees("needle\n");
    },
  },
  "pick-link": {
    covers: ["action:url-picker"],
    async run(c) {
      await ready(c);
      c.line("echo https://one.example/a");
      await c.sees("https://one.example/a");
      await Bun.sleep(300);
      await c.leader("U");
      await Bun.sleep(500);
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
      c.type("\r");
      await Bun.sleep(300);
      await focused(c, "typing-again");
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
      await Bun.sleep(500);
      await c.leader("M");
      await until(async () => (await c.server.tabs(c.session)) === 2, "the new key to work", {
        show: c.screen,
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
      await c.leader("[");
      await Bun.sleep(300);
      for (const each of "k0v$y") {
        c.type(each);
        await Bun.sleep(100);
      }
      await until(() => c.wrote().includes("\x1b]52;c;"), "a copy", { show: c.screen });
      c.type("jjj");
      await Bun.sleep(300);
      expect(!(await c.server.text(pane)).includes("jjj"), "copy mode to keep the keys");
      c.type("\x1b");
      await Bun.sleep(300);
      await focused(c, "typing-again");
    },
  },
  "sidebar-right": {
    covers: ["config:sidebar.position", "config:sidebar.width"],
    config: '[sidebar]\nposition = "right"\nwidth = 30\n',
    async run(c) {
      await width(c, await ready(c), (cols) => cols >= 66 && cols <= 71, "30 columns to be kept");
      expect((await c.find("ready")).x < 5, "the pane to be on the left");
      expect((await c.find("Sessions")).x >= 65, "the sidebar to be on the right");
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
      const typed = async (word: string): Promise<boolean> => {
        await c.server.try("send-keys", pane, `echo ${word}`, "Enter");
        await Bun.sleep(300);
        return (await c.server.text(pane)).includes(word);
      };
      expect(await typed("before"), "another client's typing to arrive");
      await c.leader("W");
      await Bun.sleep(300);
      expect(!(await typed("refused")), "it to be refused while this one has the keyboard");
      await c.leader("g");
      await Bun.sleep(300);
      expect(await typed("allowed"), "it to arrive again afterwards");
    },
  },
};
