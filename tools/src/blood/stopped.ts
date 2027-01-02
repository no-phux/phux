// Stops the real server at the writes of its store, and looks whether a later start has all that it said it did.
//
// The kernel does the stopping: a program that may write a file only so far ends with SIGXFSZ at the first write past
// that, after the part before it went through. This is a program that dies, not a machine that loses power.
import {
  chmodSync,
  copyFileSync,
  existsSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { Missed } from "./rig.ts";

/** How far apart the stops are. Less than half a page of SQLite, so that it ends within pages and between them. */
const STEP = 1536;
/** What `ulimit -f` of `sh` counts in. */
const UNIT = 512;
const AT_ONCE = 8;
/** An empty one is answered after a single commit: nothing that comes later could hide that it was said too early. */
const NAMES = ["empty-1", "one", "empty-2", "two", "empty-3", "empty-4"];
const isEmpty = (name: string): boolean => name.startsWith("empty");

interface Run {
  readonly folder: string;
  readonly env: Record<string, string>;
}

export function place(folder: string): Run {
  for (const name of ["home", "config/phux", "state", "data", "run"])
    mkdirSync(join(folder, name), { recursive: true });
  chmodSync(folder, 0o700);
  const config = '[defaults]\nshell = "/bin/sh"\n[restore]\non-start = false\n';
  writeFileSync(join(folder, "config/phux/config.toml"), config);
  // Nothing of the caller's environment, which may belong to a live phux.
  const env = {
    PATH: "/usr/bin:/bin",
    HOME: join(folder, "home"),
    XDG_CONFIG_HOME: join(folder, "config"),
    XDG_STATE_HOME: join(folder, "state"),
    XDG_DATA_HOME: join(folder, "data"),
    XDG_RUNTIME_DIR: join(folder, "run"),
    SHELL: "/bin/sh",
    LANG: "C.UTF-8",
    PHUX_SOCKET: join(folder, "s"),
    PHUX_NO_UPDATE_CHECK: "1",
  };
  return { folder, env };
}

/**
 * What the server at `from` left, for one at `to`: a folder of its state is named after the socket. The edge that it
 * keeps there is larger than any store, and would be the first to meet the limit.
 */
function carry(from: string, to: string, withStore: boolean): void {
  for (const name of readdirSync(join(from, "state"), { recursive: true, encoding: "utf8" })) {
    const old = join(from, "state", name);
    if (!statSync(old).isFile() || (!withStore && !name.includes("/builds/"))) continue;
    const at = join(to, "state", name.replace(`%2F${basename(from)}%2F`, `%2F${basename(to)}%2F`));
    mkdirSync(dirname(at), { recursive: true, mode: 0o700 });
    if (name.includes("/builds/")) linkSync(old, at);
    else copyFileSync(old, at);
  }
}

/** Every file of the server's state that is a store or belongs to one. */
function files(folder: string): string[] {
  const all = readdirSync(join(folder, "state"), { recursive: true, encoding: "utf8" });
  return all.map((name) => join(folder, "state", name));
}

const sizes = (folder: string): number =>
  Math.max(
    0,
    ...files(folder)
      .filter((name) => /\.sqlite3(-wal)?$/.test(name))
      .map((name) => statSync(name).size),
  );

export class Tried {
  /** They would look for a server that is gone for a while. */
  private readonly asking = new Set<Bun.Subprocess>();

  private constructor(
    private readonly phux: string,
    private readonly at: Run,
    private readonly server: Bun.Subprocess,
  ) {}

  /** `most`: how many units of a file it may write. */
  static start(phux: string, at: Run, most?: number, err: "ignore" | "pipe" = "ignore"): Tried {
    const limit = most === undefined ? "" : `ulimit -c 0; ulimit -f ${String(most)}; `;
    const command = ["/bin/sh", "-c", `${limit}exec "$0" server --exit-after-idle 120s`, phux];
    const { env, folder } = at;
    const out = "ignore" as const;
    const server = Bun.spawn(command, {
      env,
      cwd: folder,
      stdin: out,
      stdout: out,
      stderr: err,
      detached: true,
    });
    return new Tried(phux, at, server);
  }

  get pid(): number {
    return this.server.pid;
  }

  /** What it said, if it was started so that somebody hears it. */
  async said(): Promise<string> {
    const { stderr } = this.server;
    return stderr instanceof ReadableStream ? await new Response(stderr).text() : "";
  }

  /** Ends it as the limit does, and waits until the system is done with it. */
  async falls(): Promise<void> {
    this.server.kill("SIGXFSZ");
    await this.server.exited;
  }

  get isGone(): boolean {
    return this.server.exitCode !== null || this.server.signalCode !== null;
  }

  async phuxSays(...args: string[]): Promise<string | undefined> {
    const { env, folder } = this.at;
    // It starts a server where it finds none. That one may write nothing, and ends before it is one.
    const ran = Bun.spawn(
      ["/bin/sh", "-c", 'ulimit -c 0; ulimit -f 0; exec "$0" "$@"', this.phux, ...args],
      {
        env,
        cwd: folder,
        stdin: "ignore",
        stdout: "pipe",
        stderr: "ignore",
        timeout: 20_000,
      },
    );
    this.asking.add(ran);
    const text = await ran.stdout.text();
    this.asking.delete(ran);
    return (await ran.exited) === 0 ? text : undefined;
  }

  /** Whether it came up. */
  async answers(): Promise<boolean> {
    for (let n = 0; n < 400 && !this.isGone; n += 1) {
      // A command that finds no server starts one, and that would have no limit.
      if (existsSync(join(this.at.folder, "s")) && (await this.phuxSays("ls", "-q")) !== undefined)
        return true;
      await Bun.sleep(25);
    }
    return false;
  }

  /** The sessions that it said it made, until it is gone. */
  async makes(names: readonly string[]): Promise<string[]> {
    const made: string[] = [];
    for (const name of names) {
      if (this.isGone) break;
      if (
        (await this.phuxSays(
          "new",
          "--json",
          "-s",
          name,
          ...(isEmpty(name) ? ["--empty"] : []),
        )) !== undefined
      )
        made.push(name);
    }
    return made;
  }

  async ended(): Promise<void> {
    await this.server.exited;
  }

  async kill(): Promise<boolean> {
    const byItself = this.isGone;
    if (!byItself) this.server.kill("SIGKILL");
    await this.server.exited;
    for (const one of this.asking) one.kill();
    return byItself;
  }
}

async function look(phux: string, at: Run, wanted: readonly string[], when: string): Promise<void> {
  const server = Tried.start(phux, at);
  try {
    if (!(await server.answers()))
      throw new Missed(`${when}: the next server does not start (${at.folder})`);
    const there = ((await server.phuxSays("ls", "-q")) ?? "")
      .split("\n")
      .filter((name) => name !== "");
    const lost = wanted.filter((name) => !there.includes(name));
    if (lost.length > 0)
      throw new Missed(
        `${when}: it said that it has ${lost.join(", ")}, and they are gone (${at.folder})`,
      );
    // A session, its tab and its block are written together.
    for (const name of there.filter((one) => [...wanted, ...NAMES].includes(one))) {
      const list = JSON.parse((await server.phuxSays("ls", name, "--json")) ?? "{}") as {
        blocks?: unknown[];
      };
      if (list.blocks?.length !== (isEmpty(name) ? 0 : 1))
        throw new Missed(`${when}: half of ${name} is there (${at.folder})`);
    }
    const broken = files(at.folder).filter((name) => name.includes("damaged-"));
    if (broken.length > 0) throw new Missed(`${when}: it calls its store damaged (${at.folder})`);
  } finally {
    await server.kill();
  }
}

interface Tally {
  stopped: number;
  partly: number;
  whole: number;
}

/** Stops a server at `most` units of a file, or after `ms`, and looks at what is left. */
async function once(
  phux: string,
  base: string,
  root: string,
  had: readonly string[],
  most: number,
  tally: Tally,
): Promise<void> {
  const when = `stopped at byte ${String(most * UNIT)}`;
  const folder = mkdtempSync(join(root, "r"));
  carry(base, folder, had.length > 0);
  const at = place(folder);
  const server = Tried.start(phux, at, most);
  let made: string[] = [];
  let byItself = false;
  try {
    if (await server.answers()) made = await server.makes(NAMES);
  } finally {
    byItself = await server.kill();
  }
  if (byItself) tally.stopped += 1;
  if (made.length === NAMES.length) tally.whole += 1;
  else if (made.length > 0) tally.partly += 1;
  await look(phux, at, [...had, ...made], when);
  rmSync(folder, { recursive: true });
}

/** Each of `all`, a few at a time. After a failure the others end first, so that no server is left. */
async function each<T>(all: readonly T[], run: (one: T) => Promise<void>): Promise<void> {
  const left = [...all];
  const ran = await Promise.allSettled(
    Array.from({ length: AT_ONCE }, async () => {
      for (let one = left.shift(); one !== undefined; one = left.shift()) await run(one);
    }),
  );
  for (const one of ran) if (one.status === "rejected") throw one.reason;
}

const upTo = (bytes: number): number[] =>
  Array.from({ length: Math.ceil(bytes / STEP) + 1 }, (_, n) => (n * STEP) / UNIT);

/** Starts two servers at once, each time after a kill: one of them has the socket and the store, and the other ends. */
async function two(phux: string, root: string, times: number): Promise<void> {
  const at = place(mkdtempSync(join(root, "t")));
  const made: string[] = [];
  for (let n = 0; n < times; n += 1) {
    const both = [Tried.start(phux, at), Tried.start(phux, at)];
    try {
      const up = await Promise.all(both.map((one) => one.answers()));
      await Promise.race([...both.map((one) => one.ended()), Bun.sleep(8000)]);
      const left = both.filter((one) => !one.isGone);
      if (!up.includes(true) || left.length !== 1)
        throw new Missed(
          `one of two servers, not ${String(left.length)}, time ${String(n)} (${at.folder})`,
        );
      made.push(...((await left[0]?.makes([`empty-two-${String(n)}`])) ?? []));
    } finally {
      for (const one of both) await one.kill();
    }
    if (made.length !== n + 1) throw new Missed(`a session, time ${String(n)}`);
    await look(phux, at, made, `two at once, time ${String(n)}`);
  }
  console.log(
    `two servers started at once ${String(times)} times: one stayed, with all that was there`,
  );
}

/**
 * Kills a server while it starts programs, and starts the next one at once. What was just being started has a copy of the
 * open lock until it runs its own program, and must not keep the next server out.
 */
async function again(phux: string, root: string, times: number): Promise<void> {
  const at = place(mkdtempSync(join(root, "a")));
  let server = Tried.start(phux, at);
  try {
    if (!(await server.answers())) throw new Missed("the server to start");
    for (let n = 0; n < times; n += 1) {
      if (!(await server.answers()))
        throw new Missed(`the server to start again, time ${String(n)} (${at.folder})`);
      const begins = Array.from({ length: 6 }, (_, i) =>
        server.makes([`s${String(n)}-${String(i)}`]),
      );
      await Bun.sleep((n * 7) % 60);
      await server.kill();
      server = Tried.start(phux, at);
      await Promise.all(begins);
    }
  } finally {
    await server.kill();
  }
  console.log(`killed ${String(times)} times while programs began: the next one came`);
}

/** Answers 0 when nothing that was said to be there is ever lost. */
export async function stopped(given: string): Promise<number> {
  const root = mkdtempSync(join(tmpdir(), "ps-"));
  // On the disk of the stores, where a server needs no copy of its programs, only links.
  const phux = join(root, "phux");
  copyFileSync(given, phux);
  const edge = join(dirname(given), "phux-edge");
  if (existsSync(edge)) copyFileSync(edge, join(root, "phux-edge"));
  const had = ["before", "also-before"];
  // One that was killed: its last commits are only in the log beside the store.
  const base = place(join(root, "base"));
  const first = Tried.start(phux, base);
  try {
    if (!(await first.answers())) throw new Missed("the server to start");
    if ((await first.makes(had)).length !== had.length) throw new Missed("the first sessions");
  } finally {
    await first.kill();
  }
  for (const [what, names] of [
    ["a new store", []],
    ["a store that was in use", had],
  ] as const) {
    // How much a run without a limit writes.
    const folder = mkdtempSync(join(root, "m"));
    carry(base.folder, folder, names.length > 0);
    const whole = Tried.start(phux, place(folder));
    let most = 0;
    try {
      if (!(await whole.answers()) || (await whole.makes(NAMES)).length !== NAMES.length)
        throw new Missed("a run without a limit");
      most = sizes(folder);
    } finally {
      await whole.kill();
    }
    const tally: Tally = { stopped: 0, partly: 0, whole: 0 };
    await each(upTo(most + STEP), (units) => once(phux, base.folder, root, names, units, tally));
    const { stopped: ended, partly } = tally;
    console.log(
      `${what}: ${String(ended)} stops in ${String(most)} bytes, ${String(partly)} between two sessions, ${String(tally.whole)} after the last`,
    );
    if (ended < 20 || partly < 5 || tally.whole === 0)
      throw new Missed(`stops at all kinds of writes of ${what}`);
  }
  await again(phux, root, 60);
  await two(phux, root, 10);
  rmSync(root, { recursive: true });
  return 0;
}
