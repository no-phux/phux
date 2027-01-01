// Throwaway phux servers, and clients attached to them that a probe can drive.
//
// A client runs in a pane of a second server, the glass. That pane is its
// terminal: phux's engine reads what the client draws, and `phux snapshot`
// says what is on the screen.
import {
  chmodSync,
  existsSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { list, str, strings, table, type Table } from "../lib/value.ts";

/** What a probe expected and did not see. */
export class Missed extends Error {}

export function expect(holds: boolean, what: string): void {
  if (!holds) throw new Missed(`expected ${what}`);
}

type Check<T> = () => T | Promise<T>;

/** Polls until `check` gives a truthy value, and fails naming `what` when it does not in time. */
export async function until<T>(
  check: Check<T>,
  what: string,
  { within = 8, show }: { within?: number; show?: Check<string> } = {},
): Promise<NonNullable<T>> {
  const deadline = Date.now() + within * 1000;
  for (;;) {
    const value = await check();
    if (value) return value;
    if (Date.now() > deadline) {
      const screen = show === undefined ? "" : `; the screen was:\n${await show()}`;
      throw new Missed(`waited ${within} s for ${what}${screen}`);
    }
    await Bun.sleep(100);
  }
}

/** Repeats `check` until what it expects holds, and fails as it does when that takes too long. */
export async function eventually(check: () => Promise<void>, within = 8): Promise<void> {
  const deadline = Date.now() + within * 1000;
  for (;;) {
    try {
      await check();
      return;
    } catch (error) {
      if (!(error instanceof Missed) || Date.now() > deadline) throw error;
    }
    await Bun.sleep(100);
  }
}

export interface Screen {
  readonly lines: string[];
  readonly cols: number;
  readonly rows: number;
  readonly cursor: { readonly x: number; readonly y: number; readonly visible: boolean };
  /** With `cells`: each cell's style, by `row,column`. */
  readonly styles: ReadonlyMap<string, Table>;
}

export type Doing = "working" | "blocked" | "done";

export class Server {
  /** More for its command line, from its next start on. */
  readonly flags: string[] = [];
  private readonly agents = new Set<string>();

  private constructor(
    readonly phux: string,
    readonly folder: string,
    readonly env: Record<string, string>,
    private process: Bun.Subprocess,
  ) {}

  get socket(): string {
    return this.env["PHUX_SOCKET"] ?? "";
  }

  static async start(phux: string, folder: string, config = "", socket = "s"): Promise<Server> {
    for (const name of ["home", "config/phux", "state", "run"]) {
      mkdirSync(join(folder, name), { recursive: true });
    }
    // The server puts its socket into no folder that others may look into.
    chmodSync(folder, 0o700);
    // Nothing of the caller's environment, which may belong to a live phux.
    const env = {
      // Whoever runs this may put its own phux there, for the panes too.
      PATH: `${join(folder, "bin")}:/usr/local/bin:/usr/bin:/bin`,
      HOME: join(folder, "home"),
      XDG_CONFIG_HOME: join(folder, "config"),
      XDG_STATE_HOME: join(folder, "state"),
      XDG_RUNTIME_DIR: join(folder, "run"),
      SHELL: "/bin/sh",
      PS1: "$ ",
      TERM: "xterm-256color",
      LANG: "C.UTF-8",
      PHUX_SOCKET: join(folder, socket),
      PHUX_NO_UPDATE_CHECK: "1",
    };
    // The login shell of whoever runs this would start otherwise.
    const shell = '[defaults]\nshell = "/bin/sh"\n';
    writeFileSync(join(folder, "config/phux/config.toml"), shell + config);
    const server = new Server(phux, folder, env, Server.spawn(phux, folder, env, []));
    await server.answers();
    return server;
  }

  private static spawn(
    phux: string,
    folder: string,
    env: Record<string, string>,
    flags: readonly string[],
  ): Bun.Subprocess {
    const log = openSync(join(folder, "server.log"), "a");
    return Bun.spawn([phux, "server", "--exit-after-idle", "120s", ...flags], {
      env,
      cwd: join(folder, "home"),
      stdin: "ignore",
      stdout: log,
      stderr: log,
      // A group of its own. Some scripts stop the server for a moment, and when a program ends whose group has a
      // stopped one in it, the system may hang up on all of that group: the shell or the runner that started this.
      detached: true,
    });
  }

  private async answers(): Promise<void> {
    await until(async () => (await this.try("ls", "-q")).code === 0, "the server to answer");
  }

  /** Ends the server and every program in it, and starts one that leaves them ended. */
  async restart(): Promise<void> {
    await this.stop();
    const config = join(this.folder, "config/phux/config.toml");
    writeFileSync(config, `${readFileSync(config, "utf8")}\n[restore]\non-start = false\n`);
    this.process = Server.spawn(this.phux, this.folder, this.env, this.flags);
    await this.answers();
  }

  async try(...args: string[]): Promise<{ code: number; stdout: string; stderr: string }> {
    const ran = Bun.spawn([this.phux, ...args], {
      env: this.env,
      cwd: this.env["HOME"] ?? this.folder,
      stdin: "ignore",
      stdout: "pipe",
      stderr: "pipe",
      timeout: 30_000,
    });
    const [stdout, stderr] = await Promise.all([ran.stdout.text(), ran.stderr.text()]);
    return { code: await ran.exited, stdout, stderr };
  }

  async run(...args: string[]): Promise<string> {
    const { code, stdout, stderr } = await this.try(...args);
    if (code !== 0) throw new Missed(`phux ${args.join(" ")} exited ${code}: ${stderr.trim()}`);
    return stdout;
  }

  async json(...args: string[]): Promise<Table> {
    return table(JSON.parse(await this.run(...args)));
  }

  /** Creates a session and returns its first pane, as `@N`. */
  async create(name: string, command: readonly string[] = []): Promise<string> {
    const seed = command.length === 0 ? [] : ["--", ...command];
    const made = await this.json("new", "--json", "-s", name, ...seed);
    return `@${String(made["terminal_id"])}`;
  }

  /** An agent of this name in a pane with a shell, whose hook says that it does this. */
  async agent(pane: string, name: string, does: Doing): Promise<void> {
    const bin = join(this.folder, "bin");
    mkdirSync(bin, { recursive: true });
    writeFileSync(join(bin, `does-${pane.slice(1)}`), does);
    if (!this.agents.has(pane)) {
      // An agent is known by its program. While it works its title moves: a hook's word alone does not last.
      const claude = `#!/bin/sh
while :; do
  for busy in ◐ ◑; do
    read -r does < '${bin}'/does-$PHUX_TERMINAL_ID
    [ "$does" = working ] || busy=✳
    printf '\\033]0;%s Claude Code\\007' "$busy"
    sleep 0.2
  done
done
`;
      writeFileSync(join(bin, "claude"), claude, { mode: 0o755 });
      await this.run("send-keys", pane, "claude", "Enter");
      await until(async () => (await this.run("agent", "show", pane)).includes("claude"), "claude");
      await this.run("agent", "set", "--name", name, pane);
      this.agents.add(pane);
    }
    // A busy title right after the hook would say that the agent went on, and undo what it said.
    await Bun.sleep(500);
    await this.run("agent", "report-state", pane, does);
  }

  private async session(name: string): Promise<Table> {
    return table(list((await this.json("ls", name, "--json"))["sessions"])[0]);
  }

  async panes(session: string): Promise<string[]> {
    const { blocks } = await this.json("ls", session, "--json");
    // An agent's conversation is a block too, and has nothing to show. A killed pane can still be undone.
    const shown = list(blocks)
      .map(table)
      .filter((block) => table(block["place"])["reason"] !== "no_view")
      .filter((block) => block["state"] !== "closing");
    return shown.map((block) => str(block["at"]) ?? "");
  }

  async tabs(session: string): Promise<number> {
    return Number((await this.session(session))["windows"]);
  }

  async sessions(): Promise<string[]> {
    return (await this.run("ls", "-q")).split("\n").filter((name) => name !== "");
  }

  async screen(pane: string, cells = false): Promise<Screen> {
    const read = await this.json("snapshot", "--json", ...(cells ? ["--cells"] : []), pane);
    const cursor = table(read["cursor"]);
    const styles = new Map<string, Table>();
    for (const cell of list(read["cells"]).map(table)) {
      const { row, col, ...style } = cell;
      styles.set(`${String(row)},${String(col)}`, style);
    }
    return {
      lines: strings(read["lines"]),
      cols: Number(read["cols"]),
      rows: Number(read["rows"]),
      cursor: {
        x: Number(cursor["x"]),
        y: Number(cursor["y"]),
        visible: cursor["visible"] === true,
      },
      styles,
    };
  }

  async text(pane: string): Promise<string> {
    return (await this.screen(pane)).lines.join("\n");
  }

  async stop(): Promise<void> {
    this.process.kill("SIGTERM");
    const ended = await Promise.race([this.process.exited, Bun.sleep(10_000)]);
    if (ended === undefined) this.process.kill("SIGKILL");
    await this.process.exited;
  }
}

export interface ClientOptions {
  /** The Blood client; the built-in terminal UI without it. */
  readonly blood?: string | undefined;
  /** Its `config.toml`. */
  readonly config?: string | undefined;
}

/** One client attached to `session`, in a pane of the glass. */
export class Client {
  private constructor(
    readonly server: Server,
    readonly glass: Server,
    readonly name: string,
    public session: string,
    readonly options: ClientOptions,
    readonly folder: string,
    readonly pane: string,
  ) {}

  static async attach(
    server: Server,
    glass: Server,
    name: string,
    session: string,
    options: ClientOptions,
  ): Promise<Client> {
    const folder = join(glass.folder, name);
    mkdirSync(join(folder, "config/phux"), { recursive: true });
    writeFileSync(join(folder, "config/phux/config.toml"), options.config ?? "");
    await Bun.$`mkfifo ${join(folder, "in")}`.quiet();
    // The pane's own variables name the glass, so phux would take this for a nested attach.
    const env = ["PHUX_ALLOW_NESTED=1", `PHUX_SOCKET=${server.socket}`];
    env.push(`XDG_CONFIG_HOME=${folder}/config`);
    if (options.blood !== undefined) env.push(`PHUX_BLOOD_TUI=${options.blood}`);
    const relay = [process.execPath, join(import.meta.dir, "relay.ts"), folder];
    const pane = await glass.create(name, [
      "/usr/bin/env",
      ...env,
      ...relay,
      server.phux,
      "attach",
      session,
    ]);
    const client = new Client(server, glass, name, session, options, folder, pane);
    await client.resize(100, 30);
    await until(() => existsSync(join(folder, "pid")), "the client to start");
    return client;
  }

  /** A second client, on the same session unless another is named. */
  async another(session = this.session): Promise<Client> {
    const { server, glass, name, options } = this;
    return Client.attach(server, glass, `${name}-again`, session, options);
  }

  /** Resizes the client's terminal, and waits until it has that size. */
  async resize(cols: number, rows: number): Promise<void> {
    await this.glass.run("resize", this.pane, `${cols}x${rows}`);
    const path = join(this.folder, "size");
    const text = `${cols}x${rows}`;
    writeFileSync(`${path}.new`, text);
    renameSync(`${path}.new`, path);
    const sized = `${path}d`;
    await until(
      () => existsSync(sized) && readFileSync(sized, "utf8") === text,
      `the terminal to be ${text}`,
    );
  }

  /** Types raw bytes at the client, as its terminal would. */
  type(keys: string): void {
    writeFileSync(join(this.folder, "in"), keys, { flag: "a" });
  }

  /** Presses the prefix before each key. */
  async leader(...keys: string[]): Promise<void> {
    for (const key of keys) {
      this.type("\x01");
      this.type(key);
      await Bun.sleep(150);
    }
  }

  /** Runs a shell line in the focused pane. */
  line(text: string): void {
    this.type(`${text}\r`);
  }

  readonly screen = async (): Promise<string> => this.glass.text(this.pane);

  async lines(): Promise<string[]> {
    return (await this.glass.screen(this.pane)).lines;
  }

  /** Where `text` last starts on the screen, counted in characters. */
  async find(text: string): Promise<{ x: number; y: number }> {
    const lines = await this.lines();
    const y = lines.findLastIndex((line) => line.includes(text));
    if (y < 0) throw new Missed(`expected ${text} on the screen:\n${lines.join("\n")}`);
    return { x: (lines[y] ?? "").indexOf(text), y };
  }

  /** Waits until every text is on the screen. */
  async sees(...texts: string[]): Promise<void> {
    await until(
      async () => {
        const screen = await this.screen();
        return texts.every((text) => screen.includes(text));
      },
      `${JSON.stringify(texts)} on the screen`,
      { show: this.screen },
    );
  }

  async loses(text: string): Promise<void> {
    await until(
      async () => !(await this.screen()).includes(text),
      `${JSON.stringify(text)} to leave the screen`,
      { show: this.screen },
    );
  }

  /** Every byte the client has sent its terminal, one character each. */
  wrote(): string {
    return readFileSync(join(this.folder, "out"), "latin1");
  }

  /** The client's process id. */
  pid(): number {
    return Number(readFileSync(join(this.folder, "pid"), "utf8"));
  }

  /** How the client ended, or undefined while it runs. */
  end(): { status: number; cooked: boolean } | undefined {
    const path = join(this.folder, "end");
    if (!existsSync(path)) return undefined;
    const [status, modes] = readFileSync(path, "utf8").trim().split(" ");
    return { status: Number(status), cooked: modes === "cooked" };
  }

  async ended(within = 8): Promise<{ status: number; cooked: boolean }> {
    return until(() => this.end(), "the client to end", { within, show: this.screen });
  }
}
