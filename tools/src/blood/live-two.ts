// Drives the Blood client against a throwaway server of protocol 2.0. Its splits are made by the
// Rust client of 2.0, and what both draw of a pane is compared.
import {
  existsSync,
  appendFileSync,
  mkdtempSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { Server, until } from "./live.ts";
import { installTalk, talksTwo, TALK_KEYS } from "./live-talk.ts";
import { paths, PLUGIN, plugins, sizes, switches, WORK } from "./live-two-more.ts";
import { Peer, shell } from "./two-peer.ts";

const OURS = "ours";
const RUST = "rust";

/** The three programs of 2.0 that this is about. */
export interface Two {
  readonly client: string;
  readonly server: string;
  readonly rust: string;
}

export async function twoCheck(two: Two, phux: string, say: (line: string) => void): Promise<void> {
  // Each client runs in a pane of this 1.x server, which says what is on its screen.
  const desk = new Server(phux);
  const config = join(desk.dir, "CONFIG/phux/config.toml");
  // The server names the first session. By default that is the folder of whoever runs this.
  appendFileSync(config, `session-name-template = "${WORK}"\n`);
  const dir = mkdtempSync(join(tmpdir(), "bphux2-"));
  const home = join(dir, "server");
  mkdirSync(home, { mode: 0o700 });
  const boot = (): Bun.Subprocess =>
    Bun.spawn([resolve(two.server), "--dir", home, "--name", "here"], {
      env: desk.env,
      stdio: ["ignore", "ignore", "ignore"],
    });
  let server = boot();
  const stop = async (signal: "SIGTERM" | "SIGKILL"): Promise<void> => {
    server.kill(signal);
    await server.exited;
  };
  const socket = join(home, "phux2.sock");
  const text = (on = OURS): string => desk.screen(on).lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", OURS, ...sent);
  const rust = (...sent: string[]): void => void desk.run("send-keys", RUST, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      const why = error instanceof Error ? error.message : String(error);
      throw new Failure(`${why}\n--- bphux\n${text()}\n--- phux2-attach\n${text(RUST)}`);
    }
    say(`ok  ${what}`);
  };
  /** The rows of the screen, left (0) or right (1) of the divider. */
  const half = (side: 0 | 1): string[] =>
    desk.screen(OURS).lines.map((line) => line.split("│").at(side === 0 ? -2 : -1) ?? "");
  const right = (): string[] => half(1);
  const divided = (): boolean =>
    desk.screen(OURS).lines.filter((line) => line.split("│").length > 2).length > 12;
  /** Whether the right half has one pane above another. */
  const stacked = (): boolean =>
    desk.screen(OURS).lines.filter((line) => line.includes("├")).length > 1;
  const pidFile = join(dir, "client.pid");
  const start = (...way: string[]): void =>
    keys(
      `clear; sh -c 'echo $$ >${pidFile}; exec env PHUX_BIN=${resolve(phux)} ${resolve(two.client)} attach ${socket} ${way.join(" ")}'; echo rc=$?`,
      "Enter",
    );
  const left = (status: number): boolean =>
    text().includes(`rc=${status}`) && !text().includes("+ session");
  /** Panes and tabs that this client opens, sizes, names, moves and closes. */
  const changes = async (): Promise<void> => {
    // Typed at once, so it comes before the pane does.
    keys("C-a", '"');
    keys("echo do''wn", "Enter");
    await step("a split opens, and what was typed ahead is in it", () =>
      right().some((line) => line.trim() === "down"),
    );
    await step("the Rust client has it too", () => text(RUST).includes("down"));
    const rows = (): number => {
      keys("clear; stty size", "Enter");
      return Number(
        [
          ...right()
            .join("\n")
            .matchAll(/^(\d+) \d+/gm),
        ].at(-1)?.[1] ?? 0,
      );
    };
    let high = 0;
    await step("it is half as high", () => (high = rows()) > 5 && high < 14);
    keys("C-a", "K");
    // The one above it says 22, and is all there is while this one is cleared.
    await step("its divider moves up", () => {
      const now = rows();
      return now > high + 3 && now < 20;
    });
    keys("C-a", "x");
    await step("closing it asks first", () => text().includes("Kill pane @"));
    keys("y");
    await step("and then it is gone", () => !stacked() && rows() > 20);
    keys("C-a", "c");
    keys("echo ta''b", "Enter");
    await step("a tab opens with the keyboard", () => /^.*│\s*tab\s*$/m.test(text()) && !divided());
    keys("C-a", ",");
    await step("a name is asked for", () => text().includes("Tab name"));
    keys("C-u", "extra", "Enter");
    await step(
      "both clients show it",
      () => text().includes("1 extra") && text(RUST).includes("extra"),
    );
    keys("C-a", "<");
    await step("it moves to the front", () => text().includes("0 extra"));
    keys("C-a", "X");
    await step("closing a tab asks too", () => text().includes("Kill tab extra"));
    keys("y");
    await step("and leaves the other one", () => !text().includes("extra") && divided());
  };
  /** What only the keys of a config do, and what is older than a picture has. */
  const further = async (): Promise<void> => {
    keys("seq 1 8000", "Enter");
    await step("many lines", () => right().some((line) => line.trim() === "8000"));
    keys("C-a", "V");
    await step(
      "a hidden pane leaves both clients",
      () => !divided() && !text(RUST).includes("8000"),
    );
    // The number of its tab is pressed at once, so it comes before the tab does.
    keys("C-a", "E", "C-a", "1");
    // The clock has digits too, and a name has spaces.
    await step("it comes back in a tab of its own", () => /│ 0 \S.* 1 \S.* \+/.test(text()));
    await step("which is shown, with what it showed", () => text().includes("8000"));
    keys("C-a", "M");
    await step("where to move it is asked", () => /pane 1/i.test(text()));
    keys("Enter");
    await step(
      "and it is beside the other one again",
      () => divided() && right().join("\n").includes("8000"),
    );

    keys("C-a", "d");
    await step("detached with exit 0", () => left(0));
    start();
    await step("attached to look back", () => text().includes("8000"));
    keys("C-a", "b");
    await step("with its side panel", divided);
    keys("C-a", "l");
    keys("C-a", "[");
    keys("g");
    await step("lines that its picture left out come", () =>
      right().some((line) => line.trim() === "3"),
    );
    keys("q");
    await step("and the newest are back", () => right().some((line) => line.trim() === "8000"));
  };

  /** A client in a terminal of its own, to see what it writes to it. */
  const watch = () => {
    const wrote: Uint8Array[] = [];
    const child = Bun.spawn([resolve(two.client), "attach", socket, "--name", WORK], {
      env: { ...desk.env, TERM: "xterm-256color" },
      terminal: { cols: 80, rows: 24, data: (_, bytes) => void wrote.push(bytes.slice()) },
    });
    const end = async (): Promise<void> => {
      child.kill("SIGTERM");
      await child.exited;
    };
    return { child, sent: (): string => Buffer.concat(wrote).toString(), end };
  };

  /** The person's own popups: one that is typed into, one that fails and one that ends well. */
  const boxes = async (): Promise<void> => {
    const box = (): boolean => /[╭┌].*[╮┐]/.test(text());
    keys("C-a", "P");
    await step("a popup of our own opens", () => box() && text().includes("read a;"));
    keys("yes", "Enter");
    await step("it is typed into, fails and stays to say so", () => text().includes("exited 3"));
    keys("q");
    await step("any key takes it away", () => !box() && divided());
    keys("C-a", "O");
    await step("one that ends well opens too", box);
    writeFileSync(join(home, "box-end"), "");
    await step("and leaves nothing", () => !box());
  };

  /** A bell and a notification from a tab that nobody shows. */
  const tells = async (): Promise<void> => {
    const outside = watch();
    try {
      await until("a second client", () => outside.sent().includes("+ session"));
      keys("C-a", "c");
      await step("a tab to ring in", () => !divided());
      // It rings when the server knows that the other tab is in view, however long that takes: what
      // is typed there comes after that.
      const away = join(home, "away");
      keys(
        `until test -e ${away}; do sleep .1; done; printf '\\a\\033]777;notify;Hey;there\\007'`,
        "Enter",
      );
      keys("C-a", "0");
      keys(`touch ${away}; clear; echo le''ft`, "Enter");
      await step("its bell marks the tab", () => divided() && /│ 0 .*1 [^+]*•/.test(text()));
      await step("its notification reaches the person's terminal", () =>
        /\](9|777;notify);Hey[:;] ?there/.test(outside.sent()),
      );
      keys("C-a", "1");
      await step("looking takes the mark away", () => !divided() && !text().includes("•"));
      keys("C-a", "X");
      await step("closing it asks", () => text().includes("Kill this tab"));
      keys("y");
      await step("and it is gone", () => divided());
    } finally {
      await outside.end();
    }
  };

  /** What is copied goes to the terminal that the client runs in, so this one is read directly. */
  const copies = async (): Promise<void> => {
    const { child, sent, end } = watch();
    try {
      await until("a second client", () => sent().includes("+ session") && sent().includes("left"));
      for (const key of ["\x01[", "k", "0", "v", "$", "y"]) child.terminal?.write(key);
      const copy = Buffer.from("left").toString("base64");
      await step("a selected line is copied", () => sent().includes(`\x1b]52;c;${copy}\x07`));
    } finally {
      await end();
    }
  };

  /** A picture that a program shows while the client watches. */
  const pictures = async (): Promise<void> => {
    const outside = watch();
    try {
      await until("a second client", () => outside.sent().includes("+ session"));
      const pixels = Buffer.from("twelve bytes").toString("base64");
      keys(`printf '\\033_Ga=T,f=24,s=2,v=2,c=4,r=2,i=7,q=2;${pixels}\\033\\\\'`, "Enter");
      const commands = (from = outside): string[] => from.sent().split("\x1b_G").slice(1);
      await step("a program's picture reaches the person's terminal", () =>
        commands().some((it) => it.includes(`;${pixels}\x1b`)),
      );
      await step("where it stands, in as many cells", () =>
        commands().some((it) => it.startsWith("a=p") && it.includes("c=4,r=2,")),
      );
      const later = watch();
      try {
        await step("one that attaches later gets it too", () =>
          commands(later).some((it) => it.includes(`;${pixels}\x1b`)),
        );
      } finally {
        await later.end();
      }
    } finally {
      await outside.end();
    }
  };

  /** What no client here can ask for yet, asked for by a third one. */
  const asked = async (): Promise<void> => {
    const { peer, number } = await Peer.greet(socket);
    try {
      const layout = { leaf: { blocks: [shell], front: 0 } };
      const name = {
        name: WORK,
        lifetime: "persistent",
        attrs: {},
        tabs: [{ locked: false, layout }],
      };
      const { session } = await peer.apply({ session_ensure: name }, true);
      if (session === undefined) throw new Failure("the server named no session");
      const blocks = (await peer.view(session)).blocks.map((row) => row.block);
      const [first, second] = blocks.sort((a, b) => a.alias - b.alias);
      if (first === undefined || second === undefined) throw new Failure("two blocks were there");
      await peer.apply({ place: { block: second.key, at: { stack: { with: first.key } } } });
      await step("two blocks in one spot are one pane", () => !divided());
      const many = (): boolean => /^.*│\s*8000\s*$/m.test(text());
      await step("the one with the keyboard is in front", many);
      keys("C-a", "}");
      await step("the keys show the other one", () => !many() && text().includes("left"));
      keys("C-a", "{");
      await step("and the first again", many);
      await peer.apply({
        place: { block: second.key, at: { beside: { block: first.key, side: "right" } } },
      });
      await step("unstacked, both are drawn", () => divided());

      const why = { popup: { client: String(number - 1) } };
      await peer.apply({ open: { block: shell, at: { detached: { session, why } } } }, true);
      await step("a popup opens over them", () => /[╭┌].*[╮┐]/.test(text()));
      keys("echo po''pped", "Enter");
      await step("it has the keyboard", () => text().includes("popped"));
      await step("it is not on the other client", () => !text(RUST).includes("popped"));
      keys("C-a", "x");
      await step("and is closed", () => !text().includes("popped") && divided());
    } finally {
      peer.close();
    }
  };
  try {
    // The server takes the shell from the account. Whichever it is asks nothing and says "$ ".
    for (const file of [".zshrc", ".bashrc"]) {
      writeFileSync(join(desk.dir, "home", file), "PS1='$ '\n");
    }
    // What has no key of its own by default.
    appendFileSync(
      config,
      '[keybindings.prefix-table]\nV = "close-view"\nE = "reopen-views"\nM = "move-pane"\n' +
        'L = "lock-size"\nU = "unlock-size"\n' +
        'T = { action = "plugin-pane", plugin = "live.two", pane = "tab" }\n' +
        'Y = { action = "plugin-pane", plugin = "live.two", pane = "zoomed" }\n' +
        'W = { action = "plugin-pane", plugin = "live.two", pane = "overlay" }\n' +
        'P = { action = "popup", command = "read a; echo $a; exit 3" }\n' +
        `O = { action = "popup", command = "until test -e ${join(home, "box-end")}; do sleep .1; done" }\n` +
        'Q = { action = "kill-session", name = "side" }\n' +
        TALK_KEYS +
        '[[plugins]]\nmanifest = "plugin/phux-plugin.toml"\n' +
        '[[plugins]]\nmanifest = "talk/phux-plugin.toml"\n',
    );
    const plugin = join(desk.dir, "CONFIG/phux/plugin");
    mkdirSync(plugin);
    writeFileSync(join(plugin, "phux-plugin.toml"), PLUGIN);
    installTalk(join(desk.dir, "CONFIG/phux"));
    await desk.start();
    // Tabs are named after their folder, and the bar has no room for the name of any checkout.
    const work = join(dir, "work");
    mkdirSync(work);
    for (const name of [OURS, RUST])
      desk.run("new", "--json", "-s", name, "-c", work, "--", "/bin/sh");
    keys("tty", "Enter");
    await step("a terminal to draw on", () => /\/dev\/[a-z0-9/]+/.test(text()));
    // A program that was just built takes macOS a while to start.
    await step("a server to draw from", () => existsSync(socket));
    const tty = /\/dev\/[a-z0-9/]+/.exec(text())?.[0] ?? "";
    const flag = process.platform === "darwin" ? "-f" : "-F";
    const size = (cols: number, rows: number): string =>
      capture(["stty", flag, tty, "cols", `${cols}`, "rows", `${rows}`]);

    start();
    await step("the client begins a session where there is none", () =>
      text().includes("+ session"),
    );
    keys("Enter");
    // A terminal as narrow as this one shows the side panel when asked.
    keys("C-a", "b");
    keys("stty size; echo fir''st", "Enter");
    await step("typing reaches its shell", () => /^\W*first/m.test(text()));
    rust(`clear; ${resolve(two.rust)} --dir ${home} --session ${WORK}`, "Enter");
    await step("the Rust client shows the same", () => text(RUST).includes("first"));
    rust("C-a", "%");
    await step("a split made there is here too", () => divided());
    rust("echo sec''ond", "Enter");
    await step("with what is in it", () => right().some((line) => line.includes("second")));
    keys("echo le''ft", "Enter");
    await step("the keyboard stayed here", () => half(0).some((line) => line.includes("left")));
    keys("C-a", "l");
    keys("echo ri''ght", "Enter");
    await step("and goes right", () => right().some((line) => line.includes("right")));
    desk.run("paste", OURS, "echo pas''ted");
    keys("Enter");
    await step("a paste reaches that program", () =>
      right().some((line) => line.startsWith("pasted")),
    );
    const cells = (): number => {
      keys("clear; stty size", "Enter");
      return Number(/^\d+ (\d+)/m.exec(right().join("\n"))?.[1] ?? 0);
    };
    let before = 0;
    await step("its terminal is as wide as its half", () => {
      before = cells();
      return before > 20 && before < 60;
    });
    size(70, 19);
    await step("a smaller window makes it narrower", () => cells() < before);
    // The window has the pixels it had, so a cell is larger now.
    keys(
      "clear; bash -c 'stty -echo; printf \"\\033[16t\"; read -rd t it; stty echo; echo ${it:2}'",
      "Enter",
    );
    await step("a program there is told how large a cell is", () => {
      const [, tall, wide] = /6;(\d+);(\d+)/.exec(right().join("\n")) ?? [];
      return Number(wide) > 8 && Number(tall) > 16;
    });
    size(80, 24);
    await step("and the old one as it was", () => cells() === before);
    keys("C-a", "z");
    await step("zoom fills the tab", () => !divided());
    keys("C-a", "z");
    await step("and gives it back", () => divided());
    await sizes({ keys, rust, right, step });
    await changes();
    await further();
    // It takes the client that came last for ours.
    await asked();
    await copies();
    await pictures();
    await tells();
    await boxes();
    await plugins({ keys, step }, text, divided);
    await talksTwo(
      { keys, step, text, divided },
      join(desk.dir, "CONFIG/phux"),
      dir,
      desk.env["XDG_STATE_HOME"] ?? "",
    );
    await paths({ keys, right, step }, text, divided, dir);
    await switches({ keys, step }, text, divided);
    keys("C-a", "d");
    await step("detach gives the terminal back and exits 0", () => left(0));
    keys("stty -a", "Enter");
    await step(
      "which is cooked again",
      () => /(^| )icanon/m.test(text()) && /(^| )echo /m.test(text()),
    );

    start("--name", WORK);
    await step("attached again, all of it is there", () => text().includes("left"));
    keys("C-a", "b");
    await step("side by side", divided);
    await stop("SIGKILL");
    await step("a server that dies is said to be gone", () => text().includes("trying again"));
    keys("Enter", "echo st''ray", "Enter");
    server = boot();
    await step("what was typed for a program that has ended is left out", () =>
      text().includes("Left out: what you typed"),
    );
    await step(
      "and is attached to again when it returns",
      () => !text().includes("trying again") && text().includes("+ session") && divided(),
    );
    await step("its programs ended with it, and it says so", () =>
      half(0).join("").includes("Press Enter"),
    );
    await step("what they showed last is still there", () =>
      half(0).some((line) => line.trim() === "left"),
    );
    // What is typed at once comes before the program runs, and is for it.
    keys("Enter", "echo at o''nce", "Enter");
    await step("Enter starts one again, with what was typed at once", () =>
      half(0).some((line) => line.trim() === "at once"),
    );
    keys("C-a", "l");
    keys("Enter");
    const prompt = (): boolean =>
      right().some((line) => line.trim() === "$") && !right().join("").includes("Press Enter");
    await step("the other one starts too", prompt);
    keys("echo ba''ck", "Enter");
    await step("typing works again", () => right().some((line) => line.trim() === "back"));
    process.kill(Number(readFileSync(pidFile, "utf8")), "SIGTERM");
    await step("SIGTERM gives the terminal back", () => left(143));
  } finally {
    await stop("SIGTERM");
    await desk.close();
    rmSync(dir, { recursive: true, force: true });
  }
}
