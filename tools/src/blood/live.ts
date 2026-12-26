// Drives the Blood client (`blood/client`) against a throwaway phux server and compares what it
// draws with `phux snapshot`. The client runs in a pane of a second throwaway server, so the
// screen it draws is read the same way: two terminal engines, two paths, one text.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { list, str, strings, table } from "../lib/value.ts";

const STEP_MS = 20_000;
const DESK = "desk";
const WORK = "work";

export interface Screen {
  readonly cols: number;
  readonly rows: number;
  readonly lines: readonly string[];
  readonly title: string;
}

/** One throwaway server with its own home, stopped by its own pid. */
export class Server {
  readonly dir = mkdtempSync(join(tmpdir(), "bphux-"));
  readonly env: Record<string, string>;
  #process: Bun.Subprocess | undefined;
  /** The one that runs was started by `phux server restart`, so it is no child of this. */
  #restarted = false;
  /** What the socket is called says which protocol `phux server` speaks at it. */
  static socketName = "s";
  readonly socket = join(this.dir, Server.socketName);

  constructor(readonly phux: string) {
    const kept = Object.entries(process.env).filter(
      (entry): entry is [string, string] =>
        entry[1] !== undefined && !entry[0].startsWith("PHUX_") && !entry[0].startsWith("XDG_"),
    );
    const own: Record<string, string> = { HOME: "home", XDG_RUNTIME_DIR: "run" };
    for (const kind of ["STATE", "DATA", "CONFIG", "CACHE"]) own[`XDG_${kind}_HOME`] = kind;
    for (const name of Object.values(own)) mkdirSync(join(this.dir, name), { mode: 0o700 });
    this.env = {
      ...Object.fromEntries(kept),
      ...Object.fromEntries(Object.entries(own).map(([key, name]) => [key, join(this.dir, name)])),
      SHELL: "/bin/sh",
      PS1: "$ ",
    };
    // The login shell of whoever runs this would start otherwise.
    mkdirSync(join(this.dir, "CONFIG/phux"));
    writeFileSync(join(this.dir, "CONFIG/phux/config.toml"), '[defaults]\nshell = "/bin/sh"\n');
  }

  async start(...more: string[]): Promise<void> {
    this.#process = Bun.spawn([this.phux, "--socket", this.socket, "server", ...more], {
      env: this.env,
      stdio: ["ignore", "ignore", "ignore"],
    });
    await until("the server to answer", () => this.run("ls").length > 0);
  }

  async stop(signal: "SIGTERM" | "SIGKILL" = "SIGTERM"): Promise<void> {
    if (this.#restarted) this.run("kill", "--server");
    this.#restarted = false;
    this.#process?.kill(signal);
    await this.#process?.exited;
    this.#process = undefined;
  }

  async restart(): Promise<void> {
    this.#restarted = true;
    this.run("server", "restart");
    await this.#process?.exited;
    this.#process = undefined;
  }

  /** Where it keeps its things, for a client that starts the next one. */
  get home(): string {
    const names = Object.entries(this.env).filter(([name]) => /^(HOME|XDG_.*)$/.test(name));
    return names.map(([name, at]) => `${name}=${at}`).join(" ");
  }

  /** It falls, and whoever is attached starts the next one. */
  async fall(): Promise<void> {
    this.#process?.kill("SIGKILL");
    await this.#process?.exited;
    this.#process = undefined;
    this.#restarted = true;
  }

  async close(): Promise<void> {
    await this.stop();
    rmSync(this.dir, { recursive: true, force: true });
  }

  run(...args: string[]): string {
    return capture([this.phux, "--socket", this.socket, ...args], {
      env: this.env,
      timeoutMs: STEP_MS,
    });
  }

  screen(target: string): Screen {
    const shot = table(JSON.parse(this.run("snapshot", "--json", target)));
    return {
      cols: Number(shot["cols"]),
      rows: Number(shot["rows"]),
      lines: strings(shot["lines"]),
      title: str(shot["title"]) ?? "",
    };
  }

  /** The panes of `session`, oldest first. */
  panes(session: string): string[] {
    const all = table(JSON.parse(this.run("ls", "--json", session)));
    // A 2.0 server lists blocks, by session and place.
    if (all["blocks"] === undefined) return list(all["terminals"]).map((id) => str(id) ?? "");
    return list(all["blocks"])
      .map((block) => str(table(block)["at"]) ?? "")
      .sort((a, b) => Number(a.slice(1)) - Number(b.slice(1)));
  }
}

/** Polls `ready`, treating a throw as not yet, and says what never happened. */
export async function until(what: string, ready: () => boolean): Promise<void> {
  const deadline = Date.now() + STEP_MS;
  let last: unknown;
  while (Date.now() < deadline) {
    try {
      if (ready()) return;
    } catch (error) {
      last = error;
    }
    await Bun.sleep(60);
  }
  throw new Failure(
    `waited in vain for ${what}${last instanceof Error ? `: ${last.message}` : ""}`,
  );
}

/** Whether `inner` is drawn in `outer` somewhere, every row at the same column. */
export function drawn(outer: Screen, inner: Screen): boolean {
  const cells = outer.lines.map((line) => Array.from(line.padEnd(outer.cols)));
  const want = inner.lines.map((line) => Array.from(line.padEnd(inner.cols)).join(""));
  for (let y = 0; y + inner.rows <= outer.rows; y++) {
    for (let x = 0; x + inner.cols <= outer.cols; x++) {
      const same = want.every(
        (line, row) => cells[y + row]?.slice(x, x + inner.cols).join("") === line,
      );
      if (same) return true;
    }
  }
  return false;
}

/** Runs every step, and throws at the first that does not come to what it should. */
export async function liveCheck(
  client: string,
  phux: string,
  say: (line: string) => void,
): Promise<void> {
  // The client runs in a pane of its own server, so stopping the one it is attached to leaves the
  // screen it drew.
  const desk = new Server(phux);
  const server = new Server(phux);
  const screen = (): Screen => desk.screen(DESK);
  const text = (): string => screen().lines.join("\n");
  const keys = (...sent: string[]): void => void desk.run("send-keys", DESK, ...sent);
  const step = async (what: string, ready: () => boolean): Promise<void> => {
    try {
      await until(what, ready);
    } catch (error) {
      throw new Failure(`${error instanceof Error ? error.message : String(error)}\n${text()}`);
    }
    say(`ok  ${what}`);
  };
  const pane = (index: number): string => server.panes(WORK)[index] ?? "none";
  const count = (): number => server.panes(WORK).length;
  /** Every one of these panes is on the client's screen, cell for cell. */
  const shows = (...ids: string[]): boolean => {
    const outer = screen();
    return ids.every((id) => drawn(outer, server.screen(id)));
  };
  const says = (id: string, line: string): boolean => server.screen(id).lines.includes(line);
  /** The client's process id is left in a file, so it can be signalled. */
  const pidFile = join(desk.dir, "client.pid");
  /** `bin` is what it starts a 2.0 server with that fell: nothing, so that one stays away. */
  const start = (session = WORK, bin = "/bin/false"): void =>
    keys(
      `clear; sh -c 'echo $$ >${pidFile}; exec env ${server.home} PHUX_BIN=${bin} ${resolve(client)} attach ${server.socket} --name ${session}'; echo rc=$?`,
      "Enter",
    );
  /** The session is made anew, or is there and its shell is started again. */
  const revive = async (): Promise<void> => {
    await server.start();
    if (!server.run("ls").includes(WORK)) server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
  };
  const left = (status: number): boolean =>
    text().includes(`rc=${status}`) && !text().includes("+ session");
  try {
    await desk.start();
    await server.start();
    desk.run("new", "--json", "-s", DESK, "--", "/bin/sh");
    server.run("new", "--json", "-s", WORK, "--", "/bin/sh");
    keys("tty", "Enter");
    await step("a terminal to draw on", () => /\/dev\/[a-z0-9/]+/.test(text()));
    const tty = /\/dev\/[a-z0-9/]+/.exec(text())?.[0] ?? "";
    const size = (cols: number, rows: number): string =>
      capture([
        "stty",
        process.platform === "darwin" ? "-f" : "-F",
        tty,
        "cols",
        `${cols}`,
        "rows",
        `${rows}`,
      ]);

    start();
    // Any key puts the card away, and still reaches the program.
    const card = (): boolean => text().includes("Your session is live");
    await step("a fresh home's first attach says how to leave", card);
    keys("Enter");
    await step("a key puts that away", () => !card());
    await step(
      "one pane is drawn as the server has it",
      () => shows(pane(0)) && text().includes(WORK),
    );
    keys("seq 1 40; echo first", "Enter");
    await step("output scrolls", () => says(pane(0), "first") && shows(pane(0)));

    keys("C-a", "|");
    await step("a side-by-side split", () => count() === 2 && shows(pane(0), pane(1)));
    keys("echo second", "Enter");
    await step(
      "typing goes to the new pane",
      () => says(pane(1), "second") && shows(pane(0), pane(1)),
    );
    keys("C-a", "-");
    await step("a stacked split", () => count() === 3 && shows(pane(0), pane(1), pane(2)));

    keys("C-a", "h");
    keys("echo left", "Enter");
    await step("focus moves left", () => says(pane(0), "left") && shows(pane(0)));
    const wide = server.screen(pane(0)).cols;
    keys("C-a", "L");
    await step(
      "a divider moves",
      () =>
        Math.abs(server.screen(pane(0)).cols - wide - 5) <= 1 && shows(pane(0), pane(1), pane(2)),
    );

    keys("C-a", "c");
    await step("a new tab", () => count() === 4 && shows(pane(3)));
    keys("echo fourth", "Enter");
    await step("the new tab takes the keys", () => says(pane(3), "fourth") && shows(pane(3)));
    keys("C-a", "p");
    await step(
      "back to the first tab",
      () => shows(pane(0), pane(1), pane(2)) && !text().includes("fourth"),
    );
    keys("C-a", "z");
    await step(
      "zoom fills the tab",
      () => server.screen(pane(0)).cols > wide + 9 && shows(pane(0)),
    );
    keys("C-a", "z");
    await step(
      "and gives it back",
      () => server.screen(pane(0)).cols < wide + 9 && shows(pane(0), pane(1), pane(2)),
    );

    size(70, 19);
    await step(
      "a window made smaller while attached",
      () => server.screen(pane(0)).rows < 19 && shows(pane(0), pane(1), pane(2)),
    );
    size(80, 24);
    await step(
      "and made larger again",
      () => server.screen(pane(0)).rows > 19 && shows(pane(0), pane(1), pane(2)),
    );

    keys("C-a", "l");
    keys("exit", "Enter");
    await step("a pane goes when its program ends", () => count() === 3 && shows(pane(0), pane(1)));
    keys("C-a", "l");
    keys("C-a", "x");
    await step("it asks first", () => text().includes("Cancel"));
    keys("y");
    await step("a pane is closed", () => count() === 2 && shows(pane(0)));
    keys("C-a", "d");
    await step("detach gives the terminal back and exits 0", () => left(0));

    start();
    await step("attached again, both tabs there", () => count() === 2 && shows(pane(0)));
    await step("and the card stays away", () => text().includes("+ session") && !card());
    keys("C-a", "n");
    await step("the other tab", () => text().includes("fourth") && shows(pane(1)));
    keys("C-a", "X");
    await step("it asks first", () => text().includes("Cancel"));
    keys("y");
    await step(
      "closing a tab shows the one that is left",
      () => count() === 1 && says(pane(0), "left") && shows(pane(0)),
    );

    await step("the client asks for nothing it was not told to", () => !text().includes("config:"));
    // The palette runs what is picked; the session picker goes there and `)` comes back.
    keys("C-a", "|");
    await step("a split to zoom", () => count() === 2 && shows(pane(0), pane(1)));
    const half = server.screen(pane(1)).cols;
    keys("C-a", "Space");
    await step("the palette opens", () => text().includes("Commands"));
    keys("zoom");
    keys("Enter");
    await step("the palette zooms", () => server.screen(pane(1)).cols > half + 9 && shows(pane(1)));
    server.run("new", "--json", "-s", "other", "--", "/bin/sh");
    server.run("send-keys", "other", "echo elsewhere", "Enter");
    keys("C-a", "s");
    await step("the session picker lists it", () => text().includes("other"));
    keys("other");
    keys("Enter");
    await step("another session", () => text().includes("elsewhere"));
    keys("C-a", ")");
    await step("and back to the last one", () => !text().includes("elsewhere") && shows(pane(0)));
    keys("C-a", "l");
    keys("C-a", "x");
    await step("it asks first", () => text().includes("Cancel"));
    keys("y");
    await step("one pane again", () => count() === 1 && shows(pane(0)));
    // The server sends a resized pane again with only its newest rows; the client has the rest.
    keys("clear; seq 70001 73000", "Enter");
    await step("many lines", () => says(pane(0), "73000") && shows(pane(0)));
    size(70, 20);
    await step("a smaller window", () => server.screen(pane(0)).rows < 20 && shows(pane(0)));
    size(80, 24);
    await step("the window as it was", () => server.screen(pane(0)).rows > 20 && shows(pane(0)));
    keys("C-a", "[");
    keys("g");
    await step("copy mode still reaches lines from before the resize", () =>
      /\b700\d\d\b/.test(text()),
    );
    keys("q");
    await step("and the newest are back", () => shows(pane(0)));
    keys("printf '\\033[?1049h\\033[H\\033[2Jfull'; read x; printf '\\033[?1049l'", "Enter");
    await step("a full-screen program", () => says(pane(0), "full") && shows(pane(0)));
    size(70, 20);
    await step("resized under it", () => server.screen(pane(0)).rows < 20 && shows(pane(0)));
    size(80, 24);
    await step("and back", () => server.screen(pane(0)).rows > 20 && shows(pane(0)));
    keys("Enter");
    await step(
      "the screen from before it returns",
      () => says(pane(0), "73000") && text().includes("73000"),
    );
    keys("C-a", "[");
    keys("g");
    await step("with all of its history", () => /\b700\d\d\b/.test(text()));
    keys("q");
    desk.run("paste", DESK, "echo pasted text");
    await step(
      "a paste reaches the program",
      () => says(pane(0), "$ echo pasted text") && shows(pane(0)),
    );
    keys("Enter");
    await step("and runs", () => says(pane(0), "pasted text"));
    keys("C-a", ",");
    await step("a tab's new name is asked for", () => /rename/i.test(text()));
    keys("C-u", "build");
    keys("Enter");
    await step("and the tab takes it", () => screen().lines[0]?.includes("0 build") === true);
    keys("C-a", "d");
    await step("detached with exit 0", () => left(0));
    start();
    await step("attached to end by signal", () => shows(pane(0)) && text().includes("+ session"));
    process.kill(Number(readFileSync(pidFile, "utf8")), "SIGTERM");
    await step("SIGTERM gives the terminal back", () => left(143));

    start();
    await step("attached a third time", () => shows(pane(0)) && text().includes("+ session"));
    await server.stop();
    await step(
      "a server that shuts down ends the client with its reason",
      () => left(0) && text().includes("the server is shutting down"),
    );
    keys("stty -a", "Enter");
    await step(
      "the terminal is cooked again",
      () => /(^| )icanon/m.test(text()) && /(^| )echo /m.test(text()),
    );

    await server.start();
    server.run("new", "--json", "-s", "short", "--ephemeral", "--", "/bin/sh");
    start("short");
    await step("a session that ends with its last program", () =>
      shows(server.panes("short")[0] ?? "none"),
    );
    keys("exit 3", "Enter");
    // A 2.0 server does not say how.
    const over = /the last pane exited 3|the session has ended/;
    await step("ends the client", () => left(0) && over.test(text()));

    await server.stop();
    await revive();
    start();
    await step(
      "attached to the server that came back",
      () => text().includes("+ session") && shows(pane(0)),
    );
    await server.stop("SIGKILL");
    await step("a server that dies is said to be gone", () => text().includes("trying again"));
    keys("echo st''ray", "Enter");
    await revive();
    await step("what was typed for a program that has ended is left out", () =>
      text().includes("did not arrive. Pause"),
    );
    // So is the end of a line that a person is still typing then.
    await Bun.sleep(800);
    await step(
      "and is attached to again when it returns",
      () => !text().includes("trying again") && text().includes("+ session") && shows(pane(0)),
    );
    keys("echo back", "Enter");
    await step("typing works again", () => says(pane(0), "back") && shows(pane(0)));
    await step("and nothing typed before it ran", () => !says(pane(0), "stray"));
    if (Server.socketName === "s") {
      await server.stop("SIGKILL");
      await step(
        "a server that stays away ends the client with a reason",
        () => left(69) && text().includes("went away"),
      );
      return;
    }
    // A 2.0 server that fell gets a minute to come back.
    keys("C-a", "d");
    await step("detached from the server that returned", () => left(0));
    start(WORK, resolve(phux));
    await step("attached once more", () => text().includes("+ session") && shows(pane(0)));
    await server.fall();
    await step(
      "a server that fell is started again, and that is said",
      () => text().includes("was started again") && shows(pane(0)),
    );
    keys("echo before", "Enter");
    await until("a line to be gone", () => says(pane(0), "before"));
    await server.restart();
    await step("a restart keeps the client", () => !says(pane(0), "before") && shows(pane(0)));
    keys("echo again", "Enter");
    await step("which types on", () => says(pane(0), "again") && shows(pane(0)));
    await server.stop();
    await step(
      "a server that is ended ends it, and says so",
      () => left(0) && text().includes("the server is shutting down"),
    );
  } finally {
    await server.close();
    await desk.close();
  }
}
