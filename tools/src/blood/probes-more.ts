// What was there before the attach, a client that falls behind, and the last of the settings.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { answered, focused, has, listens, ready, secondTab, type Probe } from "./probe.ts";
import { eventually, expect, until, type Client } from "./rig.ts";

/** Another client on the session, which learns by asking what the first was told as it happened. */
async function newcomer(c: Client): Promise<Client> {
  const other = await c.another();
  await other.sees("ready");
  return other;
}

const barOnly = (widget: string): string => `[status]\nleft = [${widget}]\nright = []\n`;

/** Where the palette starts, from the corner of the panes' own area. */
async function palette(c: Client): Promise<{ x: number; y: number }> {
  await answered(c, async () => c.leader(":"));
  await c.sees("Commands");
  const [at, corner] = [await c.find("Commands"), await c.find("├─ home")];
  return { x: at.x - corner.x, y: at.y - corner.y };
}

/** A session whose pane is `cols` columns wide and has printed 9,000 lines. */
async function thin(c: Client, cols: number): Promise<Client> {
  const { server } = c;
  const pane = await server.create("thin", ["/bin/sh", "-c", "read x; seq 9000; exec cat"]);
  await server.run("resize", pane, `${String(cols)}x20`);
  await server.run("send-keys", pane, "go", "Enter");
  await until(async () => (await server.text(pane)).includes("9000"), "the lines to be there");
  return c.another("thin");
}

const TOP = '[keybindings.global]\n"F1" = "scroll-to-top"\n';

export const MORE: Record<string, Probe> = {
  // The narrower a pane, the more rows the server keeps in one piece: here too many for a page of
  // the size first asked for, and below for any page.
  "history-asked-for-again": {
    covers: ["frame:HISTORY_REJECTED"],
    config: TOP,
    async run(first) {
      await ready(first);
      const c = await thin(first, 24);
      await c.sees("9000");
      await eventually(async () => {
        c.type("\x1bOP");
        await until(async () => /(^|\D)2\s*$/m.test(await c.screen()), "the oldest lines", {
          within: 2,
          show: c.screen,
        });
      });
    },
  },
  "history-that-ends-early": {
    covers: ["frame:HISTORY_TOMBSTONE"],
    config: TOP,
    async run(first) {
      await ready(first);
      const c = await thin(first, 10);
      await c.sees("9000");
      // The key does nothing before the first of the history is there.
      await eventually(async () => {
        c.type("\x1bOP");
        const gone = async (): Promise<boolean> => !(await c.screen()).includes("9000");
        await until(gone, "the newest line to leave the screen", { within: 2, show: c.screen });
      });
      c.line("still here");
      await c.sees("still here");
    },
  },
  "agent-from-before": {
    covers: ["frame:METADATA_VALUE"],
    async run(c) {
      const pane = await ready(c);
      await c.server.run("agent", "set", "--name", "wizard", "--state", "working", pane);
      await (await newcomer(c)).sees("wizard");
    },
  },
  "question-from-before": {
    covers: ["frame:COMMAND_RESULT"],
    async run(c) {
      const pane = await ready(c);
      await listens(c, pane);
      await c.server.run("ask", pane, "--suggest", "yes", "Was it here before?");
      const other = await newcomer(c);
      await eventually(async () => {
        await other.leader("q");
        const shown = async (): Promise<boolean> => (await other.screen()).includes("Was it here");
        await until(shown, "the question", { within: 2, show: other.screen });
      });
    },
  },
  "input-refused": {
    covers: ["frame:ERROR"],
    async run(c) {
      const pane = await ready(c);
      c.line("stty raw -echo; echo deaf; sleep 600");
      await until(async () => (await c.server.text(pane)).includes("\ndeaf"), "it to stop reading");
      // Fill what a program that reads nothing leaves room for. The server refuses keys after five seconds of that.
      c.type(`\x1b[200~${"x".repeat(64 * 1024)}\x1b[201~`);
      await eventually(async () => {
        // What waits is counted in messages, and keys that come together may travel as one.
        for (let i = 0; i < 50; i += 1) {
          c.type("y");
          await Bun.sleep(4);
        }
        const now = await c.screen();
        expect(now.includes("server error"), `the refusal to be shown:\n${now}`);
      }, 20);
    },
  },
  "falls-behind": {
    covers: ["frame:BOOTSTRAP_TOMBSTONE"],
    async run(c) {
      const pane = await ready(c);
      // The whole group: the client may be a child of the process that was started.
      process.kill(-c.pid(), "SIGSTOP");
      try {
        await c.server.run("send-keys", pane, "seq 1 600000; echo all-out", "Enter");
        const out = async (): Promise<boolean> => (await c.server.text(pane)).includes("\nall-out");
        await until(out, "the program to finish", { within: 40 });
      } finally {
        process.kill(-c.pid(), "SIGCONT");
      }
      const skipped = /pump\.gap_resync +[1-9]/.test(await c.server.run("perf"));
      expect(skipped, "the server to have skipped output for the client");
      await c.sees("599999", "600000", "all-out");
      await focused(c, "caught-up");
      await c.sees("caught-up");
    },
  },
  "no-default-keys": {
    covers: ["config:keybindings.defaults"],
    config:
      "[keybindings]\ndefaults = false\n[keybindings.prefix-table]\n" +
      '"m" = { action = "split-pane", direction = "vertical" }\n',
    async run(c) {
      await ready(c);
      await c.leader("%", '"', "c");
      await c.leader("m");
      await has(c, 2);
      expect((await c.server.tabs(c.session)) === 1, "none of phux's own keys to work");
    },
  },
  "list-agents": {
    covers: ["action:agent-fleet"],
    async run(c) {
      const pane = await ready(c);
      const far = await c.server.create("other", ["/bin/sh", "-c", "echo over-here; exec sh"]);
      await c.server.run("agent", "set", "--name", "wizard", "--state", "working", pane);
      await c.server.run("agent", "set", "--name", "druid", "--state", "blocked", far);
      await c.sees("wizard", "druid");
      await answered(c, async () => c.leader("A"));
      await answered(c, () => c.type("druid"));
      c.type("\r");
      await c.sees("over-here");
    },
  },
  "copy-text": {
    covers: ["action:copy-text"],
    config: '[keybindings.global]\n"F1" = { action = "copy-text", text = "from-a-key" }\n',
    async run(c) {
      await ready(c);
      c.type("\x1bOP");
      const text = Buffer.from("from-a-key").toString("base64").replace(/=+$/, "");
      await until(() => c.wrote().includes(`\x1b]52;c;${text}`), "the text to be copied");
    },
  },
  "clear-selection": {
    covers: ["action:clear-selection"],
    config: '[keybindings.modes.copy-mode]\n"C-g" = "clear-selection"\n',
    async run(c) {
      await ready(c);
      c.line("clear; echo first second");
      await until(async () => (await c.screen()).includes("first second\n"), "the line");
      await answered(c, async () => c.leader("["));
      // The first selection is dropped, and copy mode goes on to make another.
      for (const key of ["k", "0", "v", "w", "\x07", "v", "$", "y"]) {
        c.type(key);
        await Bun.sleep(100);
      }
      const text = Buffer.from("second").toString("base64").replace(/=+$/, "");
      await until(() => c.wrote().includes(`\x1b]52;c;${text}`), "the second selection alone", {
        show: c.screen,
      });
    },
  },
  "bar-directory": {
    covers: ["widget:cwd"],
    config: barOnly('{ kind = "cwd", format = "at-{cwd}-" }'),
    async run(c) {
      await ready(c);
      c.line("cd /usr");
      await c.sees("at-/usr-");
      c.line("cd /");
      await c.sees("at-/-");
    },
  },
  "bar-exit-code": {
    covers: ["widget:exit"],
    config: barOnly('{ kind = "exit", format = "code-{code}-" }'),
    async run(c) {
      await ready(c);
      for (const code of ["3", "0"]) {
        c.line(`printf '\\033]133;C\\007\\033]133;D;%s\\007' ${code}`);
        await c.sees(`code-${code}-`);
      }
    },
  },
  "floating-lists": {
    covers: ["config:[chrome]", "config:chrome.compact-cols", "config:chrome.compact-rows"],
    async run(c) {
      await ready(c);
      const { x, y } = await palette(c);
      expect(x > 10 && y > 1, `the palette to float, not to start at ${x},${y}`);
    },
  },
  "wide-lists": {
    covers: ["config:[chrome]", "config:chrome.compact-cols"],
    config: "[chrome]\ncompact-cols = 200\n",
    async run(c) {
      await ready(c);
      const { x } = await palette(c);
      expect(x < 5, `the palette to start at the left edge, not at ${x}`);
    },
  },
  "tall-lists": {
    covers: ["config:[chrome]", "config:chrome.compact-rows"],
    config: "[chrome]\ncompact-rows = 200\n",
    async run(c) {
      await ready(c);
      const { y } = await palette(c);
      expect(y < 2, `the palette to start at the top, not at ${y}`);
    },
  },
  "program-reads-the-clipboard": {
    covers: ["config:defaults.clipboard-read"],
    config: '[defaults]\nclipboard-read = "allow"\n',
    async run(c) {
      const pane = await ready(c);
      c.line(`${c.server.phux} clipboard paste; echo`);
      await until(() => c.wrote().includes("\x1b]52;c;?"), "the terminal to be asked", {
        show: c.screen,
      });
      c.type(`\x1b]52;c;${Buffer.from("from-outside").toString("base64")}\x07`);
      await until(async () => (await c.server.text(pane)).includes("from-outside"), "the answer", {
        show: c.screen,
      });
    },
  },
  "clipboard-kept-back": {
    covers: ["config:defaults.clipboard-read"],
    async run(c) {
      const pane = await ready(c);
      c.line(`${c.server.phux} clipboard paste; echo it-said-$?-`);
      const over = async (): Promise<boolean> => /it-said-[1-9]/.test(await c.server.text(pane));
      await until(over, "the program to be refused", { show: c.screen });
      expect(!c.wrote().includes("\x1b]52;c;?"), "the terminal not to be asked");
      await secondTab(c);
    },
  },
  "phux-is-killed": {
    covers: ["attach:killed"],
    async run(c) {
      const pane = await ready(c);
      const { phux } = c.server;
      await c.server.create("inner", []);
      // From a shell, which has the terminal back once phux is gone.
      const file = join(c.folder, "inner");
      const env = `PHUX_ALLOW_NESTED=1 PHUX_BLOOD_TUI=${c.options.blood ?? ""}`;
      c.line(`sh -c 'echo $$ > ${file}; ${env} exec ${phux} attach inner'`);
      const client = await until(() => {
        const [found] = existsSync(file) ? childrenOf(Number(readFileSync(file, "utf8"))) : [];
        return found;
      }, "a client inside the pane");
      await until(async () => (await c.server.text(pane)).includes("inner"), "it to draw");
      process.kill(Number(readFileSync(file, "utf8")), "SIGKILL");
      await until(() => !alive(client), "the client to end with phux", { show: c.screen });
      c.line("echo back-$((1+1))");
      await c.sees("back-2");
    },
  },
};

function childrenOf(pid: number): number[] {
  const found = Bun.spawnSync(["pgrep", "-P", String(pid)]).stdout.toString();
  return found.split("\n").filter(Boolean).map(Number);
}

function alive(pid: number): boolean {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
}
