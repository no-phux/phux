// Installs a packed archive of any channel into a HOME of its own and attaches with it, as a
// person would.
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { repoPath } from "../lib/repo.ts";
import { table } from "../lib/value.ts";

const SESSION = "packed";
/** After it, a client that fails is not taken for one that could not start. */
const SETTLED = 2500;
const LEFT = "\x1b[?1049l";
/**
 * PENDIN. The Mac's kernel sets it for every program that goes back to line mode without a flush, as
 * `stty` does, and takes it away at the next read. It is no setting, and no program can restore it.
 */
const KERNELS = process.platform === "darwin" ? 0x2000_0000 : 0;

type Env = Record<string, string>;

export async function until(
  done: () => boolean | Promise<boolean>,
  what: () => string,
): Promise<void> {
  const end = Date.now() + 20_000;
  while (!(await done())) {
    if (Date.now() > end) throw new Failure(`waited in vain for ${what()}`);
    await Bun.sleep(50);
  }
}

export async function run(argv: readonly string[], env: Env): Promise<string> {
  const ran = Bun.spawn([...argv], { env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const [out, err] = await Promise.all([ran.stdout.text(), ran.stderr.text()]);
  if ((await ran.exited) !== 0) throw new Failure(`${argv.join(" ")} failed: ${out}${err}`);
  return out;
}

/** The client that `parent` runs. */
async function clientOf(parent: number): Promise<number | undefined> {
  const all = await run(["ps", "-axo", "pid=,ppid=,args="], { PATH: "/usr/bin:/bin" });
  for (const line of all.split("\n")) {
    const [pid, ppid, program = "", verb] = line.trim().split(/\s+/);
    const attached = basename(program).startsWith("bphux-") && verb === "attach";
    if (Number(ppid) === parent && attached) return Number(pid);
  }
  return undefined;
}

/** What a program must give back. */
const modes = (terminal: Bun.Terminal): string =>
  Object.entries({
    input: terminal.inputFlags,
    output: terminal.outputFlags,
    control: terminal.controlFlags,
    local: terminal.localFlags & ~KERNELS,
  })
    .map(([name, flags]) => `${name} ${flags.toString(16)}`)
    .join(", ");

/** `phux ARGS` on a terminal of its own. */
export class Attach {
  output = "";
  private readonly child: Bun.Subprocess;
  private readonly terminal: Bun.Terminal;
  private readonly before: string;

  constructor(home: Home, args: readonly string[], env: Env, program: string) {
    const decoder = new TextDecoder();
    const options: Bun.TerminalOptions = {
      cols: 100,
      rows: 30,
      data: (_, data) => {
        this.output += decoder.decode(data, { stream: true });
      },
    };
    // As every new one is, and nothing has changed it yet.
    const untouched = new Bun.Terminal(options);
    this.before = modes(untouched);
    untouched.close();
    // Only one that Bun makes together with the program is its controlling terminal, as a person's is.
    this.child = Bun.spawn([program, ...args], {
      env: { ...home.env, ...env },
      cwd: home.folder,
      terminal: options,
    });
    if (this.child.terminal === undefined) throw new Failure("no terminal for phux");
    this.terminal = this.child.terminal;
  }

  /** Waits for the shell in the session, drawn by the client that phux carries. */
  async shown(): Promise<void> {
    await until(
      () => this.output.includes("ready>"),
      () => `the session:\n${this.output}`,
    );
    if ((await clientOf(this.child.pid)) === undefined)
      throw new Failure("no client of phux drew it");
  }

  /** Ends the client as a crash would. */
  async crash(): Promise<void> {
    let pid: number | undefined;
    await until(
      async () => (pid = await clientOf(this.child.pid)) !== undefined,
      () => "the Blood client",
    );
    if (pid !== undefined) process.kill(pid, "SIGSEGV");
  }

  type(text: string): void {
    this.terminal.write(text);
  }

  async detach(): Promise<void> {
    this.terminal.write("\x01d");
    await this.ended(0);
  }

  async ended(code: number): Promise<void> {
    const exited = await Promise.race([this.child.exited, Bun.sleep(20_000)]);
    if (exited === undefined) this.child.kill("SIGKILL");
    if (exited !== code) {
      throw new Failure(`phux exited ${String(exited)}, not ${String(code)}:\n${this.output}`);
    }
    const after = modes(this.terminal);
    if (after !== this.before) {
      throw new Failure(`the terminal was not given back: ${this.before}; now ${after}`);
    }
    // What a program writes last can be read here a moment after its exit.
    await until(
      () => this.output.lastIndexOf(LEFT) >= this.output.lastIndexOf("\x1b[?1049h"),
      () => "the end of the alternate screen",
    );
  }

  async close(): Promise<void> {
    if (this.child.exitCode === null) this.child.kill("SIGKILL");
    await this.child.exited;
    this.terminal.close();
  }
}

/** Answers the installer's downloads with files of ours. */
const CURL = `#!/bin/sh
out=- url=
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out="$2"; shift ;; https://*) url="$1" ;; esac
  shift
done
file="$SERVED/\${url##*/}"
[ -f "$file" ] || exit 22
if [ "$out" = - ]; then cat "$file"; else cp "$file" "$out"; fi
`;

/** An ssh to a machine that is this one: it answers phux's questions and carries the link. */
const ssh = (phux: string, socket: string): string => `#!/bin/sh
for last in "$@"; do
  case "$last" in
  -G) echo "hostname 127.0.0.1"; exit 0 ;;
  check) exit 1 ;;
  -N) exit 0 ;;
  esac
done
case "$last" in *stdio-bridge*) exec '${phux}' stdio-bridge --socket '${socket}' ;; esac
exit 1
`;

/** What the name of an archive says: phux-vX.Y.Z-TARGET.tar.gz, or phux-CHANNEL.COMMIT-TARGET.tar.gz. */
export function build(name: string): { channel: string; id: string; target: string } {
  const [, version, moving, sha, target = ""] =
    /^phux-(?:v(\d+\.\d+\.\d+)|(next|blood)\.([0-9a-f]{40}))-(.*)\.tar\.gz$/.exec(name) ?? [];
  const id = version ?? sha;
  if (id === undefined) throw new Failure(`${name} is not named like an archive of phux`);
  return { channel: moving ?? "stable", id, target };
}

export class Home {
  readonly phux: string;
  readonly env: Env;

  constructor(
    readonly folder: string,
    socket = "s",
  ) {
    this.phux = join(folder, "bin/phux");
    this.env = {
      HOME: folder,
      // By this phux knows a home that is for a try, and a Mac's is not /tmp.
      TMPDIR: tmpdir(),
      PATH: "/usr/bin:/bin",
      SHELL: "/bin/sh",
      PS1: "ready>",
      TERM: "xterm-256color",
      LANG: "C.UTF-8",
      XDG_RUNTIME_DIR: join(folder, "run"),
      PHUX_SOCKET: join(folder, "run", socket),
      PHUX_NO_UPDATE_CHECK: "1",
    };
  }

  /** A program of the test's own. */
  script(name: string, text: string): string {
    const path = join(this.folder, name);
    writeFileSync(path, text);
    chmodSync(path, 0o755);
    return path;
  }

  /** Runs the installer, for which `archive` is the newest build of the channel. */
  async install(archive: string): Promise<void> {
    const served = join(this.folder, "served");
    const tools = join(this.folder, "tools");
    for (const directory of [served, tools, join(this.folder, "run")]) {
      mkdirSync(directory, { mode: 0o700 });
    }
    const name = basename(archive);
    const { channel, id, target } = build(name);
    const bytes = readFileSync(archive);
    writeFileSync(join(served, name), bytes);
    const golden = readFileSync(repoPath(`packaging/release-manifest/${channel}.json`), "utf8");
    const manifest = table(JSON.parse(golden));
    const product = table(table(manifest["products"])["phux"]);
    if (channel === "stable") product["version"] = id;
    else product["sha"] = id;
    const digest = new Bun.CryptoHasher("sha256").update(bytes).digest("hex");
    table(table(product["artifacts"])[target])["sha256"] = digest;
    writeFileSync(join(served, `${channel}.json`), `${JSON.stringify(manifest, null, 2)}\n`);
    writeFileSync(join(tools, "curl"), CURL);
    chmodSync(join(tools, "curl"), 0o755);
    const [cpu = "", , system] = target.split("-");
    const host = system === "darwin" ? ["darwin", "arm64"] : ["linux", cpu];
    const installer = ["sh", repoPath("scripts/install.sh"), "--channel", channel];
    // The installer takes next for blood, unless a build is named.
    if (channel === "blood") installer.push("--revision", id, "--sha256", digest);
    installer.push("--os", host[0] ?? "", "--arch", host[1] ?? "");
    installer.push("--install-dir", join(this.folder, "bin"));
    await run(installer, {
      ...this.env,
      SERVED: served,
      PATH: `${tools}:/usr/bin:/bin`,
      PHUX_NO_SERVICE: "1",
      PHUX_NO_REPO: "1",
      PHUX_NO_MODIFY_PATH: "1",
    });
    const version = await run([this.phux, "--version"], this.env);
    const said = channel === "stable" ? ` ${id}` : `+${channel}.${id.slice(0, 7)}`;
    if (!version.trim().endsWith(said)) throw new Failure(`not a build of the channel: ${version}`);
  }

  /** Panes run a shell with the prompt that is looked for, whatever the login shell is. */
  configure(text = ""): void {
    const directory = join(this.folder, ".config/phux");
    mkdirSync(directory, { recursive: true });
    writeFileSync(join(directory, "config.toml"), `[defaults]\nshell = "/bin/sh"\n${text}`);
  }

  recording(name: string): string {
    return join(this.folder, `${name}.cast`);
  }
}

function recorded(path: string): void {
  if (!readFileSync(path, "utf8").includes("ready>")) {
    throw new Failure(`${path} does not hold the session`);
  }
}

/** Runs every case, also after one that fails, and gives how many failed. */
async function cases(home: Home, say: (line: string) => void): Promise<number> {
  let failed = 0;
  const attempt = async (
    what: string,
    args: readonly string[],
    check: (one: Attach) => Promise<void>,
    env: Env = {},
    program = home.phux,
  ) => {
    const one = new Attach(home, args, env, program);
    try {
      await check(one);
      say(`ok  ${what}`);
    } catch (error) {
      if (!(error instanceof Failure)) throw error;
      failed += 1;
      say(`not ok  ${what}: ${error.message}`);
    } finally {
      await one.close();
    }
  };
  const attaches = async (
    what: string,
    args: readonly string[],
    env: Env = {},
    program = home.phux,
  ) => {
    const check = async (one: Attach) => {
      await one.shown();
      await one.detach();
    };
    await attempt(what, args, check, env, program);
  };
  const session = ["attach", SESSION];
  await attaches("phux", []);
  await attaches("phux attach SESSION", session);
  const kept = home.recording("kept");
  await attempt("phux attach --rec", [...session, "--rec", kept], async (one) => {
    await one.shown();
    await one.detach();
    recorded(kept);
  });
  const far = ["attach", "--ssh", "far", SESSION];
  const link = { PHUX_SSH: home.script("ssh", ssh(home.phux, home.env["PHUX_SOCKET"] ?? "")) };
  await attaches("phux attach --ssh", far, link);
  await attaches("phux new", ["new", "another"]);

  // Nowhere to put the client: a file is where its directory should be.
  const directory = join(home.folder, ".local/state/phux/blood-ui");
  const beside = join(home.folder, "run/phux/blood-ui");
  if (!existsSync(directory)) throw new Failure(`the client is not in ${directory}`);
  rmSync(directory, { recursive: true });
  writeFileSync(directory, "");
  mkdirSync(join(home.folder, "run/phux"), { recursive: true, mode: 0o700 });
  await attaches("a client that has no place in the state directory", session);
  if (!existsSync(beside)) throw new Failure(`the client is not in ${beside}`);
  rmSync(beside, { recursive: true });
  writeFileSync(beside, "");
  const refused = async (one: Attach) => {
    await one.ended(1);
    const why = one.output.split("\n").filter((line) => line.includes("cannot start"));
    if (why.length !== 1) throw new Failure(`not one line with the reason:\n${one.output}`);
  };
  await attempt("a client that has no place at all", session, refused);
  await attempt("the same with --ssh", far, refused, link);
  rmSync(beside);
  rmSync(directory);

  if (Bun.which("bwrap") === null) say("not run, without bwrap: a read-only state directory");
  else {
    const local = join(home.folder, ".local");
    const bound = `exec bwrap --dev-bind / / --ro-bind '${local}' '${local}'`;
    const sealed = home.script("sealed", `#!/bin/sh\n${bound} '${home.phux}' "$@"\n`);
    await attaches("a read-only state directory", session, {}, sealed);
  }
  await attaches("a client written anew", session);
  for (const name of readdirSync(directory)) chmodSync(join(directory, name), 0o600);
  await attaches("a client that may not be run is written anew", session);
  rmSync(directory, { recursive: true });

  await attempt("a client that fails at once", session, async (one) => {
    await one.crash();
    await one.ended(1);
    await until(
      () => one.output.includes("the session is still on the server"),
      () => `what is left to do:\n${one.output}`,
    );
  });
  await attempt("a client that fails later comes back, but not for ever", session, async (one) => {
    await one.shown();
    await Bun.sleep(SETTLED);
    one.output = "";
    await one.crash();
    await until(
      () => one.output.includes("starts again"),
      () => `word of the new start:\n${one.output}`,
    );
    await one.shown();
    await Bun.sleep(SETTLED);
    await one.crash();
    await one.ended(1);
    await until(
      () => one.output.includes("the session is still on the server"),
      () => `the way out:\n${one.output}`,
    );
  });
  return failed;
}

/** A server of `home`, and what it said, for when nobody can reach it. */
export function serves(home: Home, args: readonly string[], env: Env) {
  const log = join(home.folder, "server.said");
  const server = Bun.spawn([home.phux, "server", ...args], {
    env,
    cwd: home.folder,
    stdin: "ignore",
    stdout: "ignore",
    stderr: Bun.file(log),
  });
  const said = () => {
    const end = server.exitCode ?? server.signalCode;
    const state = end === null ? "it runs" : `it ended with ${String(end)}`;
    return `${state}, and said: ${existsSync(log) ? readFileSync(log, "utf8") : ""}`;
  };
  return { server, said };
}

/** Fails unless ARCHIVE attaches with the client it carries, and says why when it cannot. */
export async function packedCheck(archive: string, say: (line: string) => void): Promise<void> {
  // Short: a socket's path has a limit of about a hundred bytes.
  const home = new Home(mkdtempSync(join(tmpdir(), "bp.")));
  let server: Bun.Subprocess | undefined;
  try {
    await home.install(resolve(archive));
    home.configure();
    const started = serves(home, ["--exit-after-idle", "120s"], home.env);
    server = started.server;
    await until(
      () => existsSync(join(home.folder, "run/s")) || server?.exitCode !== null,
      () => `the server: ${started.said()}`,
    );
    if (server.exitCode !== null) throw new Failure(`the server: ${started.said()}`);
    await run([home.phux, "new", "--json", "-s", SESSION, "--", "/bin/sh"], home.env);
    const failed = await cases(home, say);
    if (failed > 0) throw new Failure(`${String(failed)} cases failed`);
  } finally {
    server?.kill("SIGTERM");
    await server?.exited;
    rmSync(home.folder, { recursive: true, force: true });
  }
}
