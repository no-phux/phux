// The terminal itself: what a program draws, what it is typed, and what the
// client leaves behind.
import { cleanEnd, focused, gaveBack, ready, split, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

/** Runs a program that prints each byte it gets, after sending `setup` to the terminal. */
async function cat(c: Client, setup = ""): Promise<string> {
  const pane = await ready(c);
  c.line(`stty raw -echo; printf '${setup}cat:'; cat -v`);
  await until(async () => `\n${await c.server.text(pane)}`.includes("\ncat:"), "cat to start", {
    show: c.screen,
  });
  await Bun.sleep(300);
  return pane;
}

async function got(c: Client, pane: string, text: string): Promise<void> {
  await until(async () => (await c.server.text(pane)).includes(text), `the program to get ${text}`, {
    show: async () => c.server.text(pane),
  });
}

function click(c: Client, { x, y }: { x: number; y: number }): void {
  c.type(`\x1b[<0;${x + 1};${y + 1}M\x1b[<0;${x + 1};${y + 1}m`);
}

export const TERMINAL: Record<string, Probe> = {
  "paint-on-attach": {
    covers: [
      "frame:HELLO_OK",
      "frame:BOOTSTRAP_BEGIN",
      "frame:BOOTSTRAP_CHUNK",
      "frame:BOOTSTRAP_READY",
    ],
    seed: "echo before; exec sh",
    async run(c) {
      await c.sees("before", "$");
    },
  },
  "type-and-read": {
    covers: ["frame:RESOURCE_OUTPUT", "input:keys"],
    async run(c) {
      const pane = await ready(c);
      c.line("echo $((6 * 7)) forty-two");
      await c.sees("42 forty-two");
      c.type("mark");
      await c.sees("$ mark");
      const { x, y } = await c.find("$ mark");
      await Bun.sleep(200);
      const { cursor } = await c.glass.screen(c.pane);
      expect(cursor.visible, "the cursor to show");
      expect(cursor.x === x + 6 && cursor.y === y, "the cursor to follow the typing");
      expect((await c.server.screen(pane)).cursor.x === 6, "the pane's cursor to be there too");
    },
  },
  "special-keys": {
    covers: ["input:keys"],
    async run(c) {
      const pane = await cat(c);
      const keys = [
        ["\x03", "^C"],
        ["\x1b[A", "^[[A"],
        ["\x1b[15~", "^[[15~"],
        ["\x1bx", "^[x"],
        ["\x7f", "^?"],
        ["\x1b[1;5C", "^[[1;5C"],
        ["é漢", 'M-CM-)M-fM-<M-"'],
      ] as const;
      for (const [sent, want] of keys) {
        c.type(sent);
        await got(c, pane, want);
      }
    },
  },
  "application-cursor-keys": {
    covers: ["input:keys"],
    async run(c) {
      const pane = await cat(c, String.raw`\033[?1h`);
      c.type("\x1b[A");
      await got(c, pane, "^[OA");
    },
  },
  "prefix-twice": {
    covers: ["input:keys"],
    async run(c) {
      const pane = await cat(c);
      await c.leader("\x01");
      await got(c, pane, "^A");
    },
  },
  paste: {
    covers: ["input:paste"],
    async run(c) {
      const pane = await cat(c, String.raw`\033[?2004h`);
      c.type("\x1b[200~one two\x1b[201~");
      await got(c, pane, "^[[200~one two^[[201~");
    },
  },
  "mouse-reaches-a-program": {
    covers: ["input:mouse", "config:defaults.mouse"],
    async run(c) {
      const pane = await cat(c, String.raw`\033[?1000h\033[?1006h`);
      const { x, y } = await c.find("cat:");
      click(c, { x: x + 2, y });
      await got(c, pane, "^[[<0;3;");
    },
  },
  "click-focuses": {
    covers: ["input:mouse"],
    async run(c) {
      const [first] = await split(c, "%");
      click(c, await c.find("ready"));
      await Bun.sleep(300);
      expect((await focused(c, "clicked")) === first, "a click to focus the pane under it");
    },
  },
  "wheel-scrolls-history": {
    covers: ["input:mouse", "frame:HISTORY_PAGE"],
    async run(c) {
      await ready(c);
      c.line("i=0; while [ $i -lt 90 ]; do i=$((i+1)); echo row-$i-; done");
      await c.sees("row-90-");
      const { x, y } = await c.find("row-90-");
      for (let turn = 0; turn < 40 && !(await c.screen()).includes("row-30-"); turn++) {
        c.type(`\x1b[<64;${x + 1};${y - 3}M`);
      }
      await c.sees("row-30-");
    },
  },
  "colours-and-styles": {
    covers: ["frame:RESOURCE_OUTPUT"],
    async run(c) {
      const pane = await ready(c);
      const styled = ["31mred", "1mbold", "38;2;1;2;3mrgb"].map((s) => String.raw`\033[${s}\033[0m`);
      c.line(`clear; printf '${styled.join(" ")}\\n'`);
      await until(async () => (await c.screen()).includes("red bold rgb\n"), "the styled words", {
        show: c.screen,
      });
      const { x, y } = await c.find("red bold rgb");
      const inner = await c.server.screen(pane, true);
      const outer = await c.glass.screen(c.pane, true);
      const row = inner.lines.findIndex((line) => line.startsWith("red bold rgb"));
      for (const column of [0, 4, 9]) {
        const want = JSON.stringify(inner.styles.get(`${row},${column}`));
        const have = JSON.stringify(outer.styles.get(`${y},${x + column}`));
        expect(want !== undefined && want === have, `cell ${column} drawn as ${want}, not ${have}`);
      }
    },
  },
  "wide-text": {
    covers: ["frame:RESOURCE_OUTPUT"],
    async run(c) {
      await ready(c);
      c.line("clear; echo 漢字 é 👍 end");
      await until(
        async () => (await c.lines()).some((line) => /(^|[^o] ?)漢字 é 👍 end/.test(line)),
        "the wide text",
        { show: c.screen },
      );
    },
  },
  "full-screen-program": {
    covers: ["frame:RESOURCE_OUTPUT"],
    async run(c) {
      await ready(c);
      const enter = String.raw`\033[?1049h\033[H\033[2J\033[5;5Hinside`;
      c.line(`printf '${enter}'; read x; printf '\\033[?1049l'`);
      await c.loses("ready");
      await c.sees("inside");
      c.type("\r");
      await c.sees("ready");
    },
  },
  "follow-the-window": {
    covers: ["input:resize"],
    async run(c) {
      const pane = await ready(c);
      const before = await c.server.screen(pane);
      await c.resize(130, 40);
      const grew = async (): Promise<boolean> => {
        const { cols, rows } = await c.server.screen(pane);
        return cols >= before.cols + 25 && rows >= before.rows + 8;
      };
      await until(grew, "the pane to grow", { show: c.screen });
      await c.resize(60, 15);
      const shrank = async (): Promise<boolean> => {
        const { cols, rows } = await c.server.screen(pane);
        return cols <= 60 && rows <= 15;
      };
      await until(shrank, "the pane to shrink", { show: c.screen });
      await focused(c, "smaller");
      await c.sees("smaller");
    },
  },
  bell: {
    covers: ["frame:BELL"],
    async run(c) {
      await ready(c);
      // Not the BEL that ends an OSC.
      const rings = (): number => c.wrote().replace(/\x1b\][^\x07\x1b]*\x07/g, "").split("\x07").length;
      const before = rings();
      c.line(String.raw`printf '\007'`);
      await until(() => rings() > before, "the bell to ring");
    },
  },
  "program-copies": {
    covers: ["config:defaults.clipboard-write"],
    async run(c) {
      await ready(c);
      c.line(String.raw`printf '\033]52;c;aGVsbG8=\007'`);
      await until(() => c.wrote().includes("]52;c;aGVsbG8="), "the copy to reach the terminal");
    },
  },
  "copy-mode": {
    covers: [
      "action:copy-mode",
      "action:copy-mode-key",
      "action:clear-selection",
      "overlay:CopyModeOverlay",
    ],
    async run(c) {
      await ready(c);
      c.line("clear; echo copy-this-line");
      await until(async () => (await c.screen()).includes("copy-this-line\n"), "the line");
      await c.leader("[");
      await Bun.sleep(300);
      // Up from the prompt to the output, its start, then select to its end.
      for (const key of "k0v$y") {
        c.type(key);
        await Bun.sleep(100);
      }
      await until(() => c.wrote().includes("]52;c;Y29weS10aGlzLWxpbmU"), "the line to be copied", {
        show: c.screen,
      });
      c.type("\x1b");
      await Bun.sleep(200);
      await focused(c, "typing-again");
    },
  },
  terminated: {
    covers: ["input:signals"],
    async run(c) {
      await ready(c);
      process.kill(c.pid(), "SIGTERM");
      await gaveBack(c, (await c.ended()).cooked);
    },
  },
  "server-stops": {
    covers: ["frame:DETACHED"],
    async run(c) {
      await ready(c);
      await c.server.stop();
      const { cooked } = await c.ended(20);
      await gaveBack(c, cooked);
    },
  },
  "bad-setting-still-attaches": {
    covers: ["overlay:ToastOverlay"],
    config: '[keybindings.prefix-table]\n"m" = "no-such-action"\n',
    async run(c) {
      await ready(c);
      await c.leader("d");
      await cleanEnd(c);
    },
  },
};
