// Installs a packed archive of the `blood` channel into a HOME of its own and attaches with it, as a
// person would, to see which terminal UI runs.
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

/** The Blood client that `parent` runs. */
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
    this.terminal = new Bun.Terminal({
      cols: 100,
      rows: 30,
      data: (_, data) => {
        this.output += decoder.decode(data, { stream: true });
      },
    });
    this.before = modes(this.terminal);
    this.child = Bun.spawn([program, ...args], {
      env: { ...home.env, ...env },
      cwd: home.folder,
      terminal: this.terminal,
    });
  }

  /** Waits for the shell in the session, and says whether the Blood client drew it. */
  async shown(): Promise<boolean> {
    await until(
      () => this.output.includes("ready>"),
      () => `the session:\n${this.output}`,
    );
    return (await clientOf(this.child.pid)) !== undefined;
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
    const [, sha, target = ""] = /^phux-blood\.([0-9a-f]{40})-(.*)\.tar\.gz$/.exec(name) ?? [];
    if (sha === undefined) throw new Failure("ARCHIVE must be phux-blood.COMMIT-TARGET.tar.gz");
    const bytes = readFileSync(archive);
    writeFileSync(join(served, name), bytes);
    const golden = readFileSync(repoPath("packaging/release-manifest/blood.json"), "utf8");
    const manifest = table(JSON.parse(golden));
    const product = table(table(manifest["products"])["phux"]);
    product["sha"] = sha;
    table(table(product["artifacts"])[target])["sha256"] = new Bun.CryptoHasher("sha256")
      .update(bytes)
      .digest("hex");
    writeFileSync(join(served, "blood.json"), `${JSON.stringify(manifest, null, 2)}\n`);
    writeFileSync(join(tools, "curl"), CURL);
    chmodSync(join(tools, "curl"), 0o755);
    const [cpu = "", , system] = target.split("-");
    const host = system === "darwin" ? ["darwin", "arm64"] : ["linux", cpu];
    const installer = ["sh", repoPath("scripts/install.sh"), "--channel", "blood"];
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
    if (!version.includes("+blood.")) throw new Failure(`not a build of the channel: ${version}`);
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
  /** Attaches, sees which UI it is, detaches, and lets `also` look at what came of it. */
  const uses = async (
    ui: string,
    what: string,
    args: readonly string[],
    env: Env = {},
    also: (said: string) => void = () => {},
    program = home.phux,
  ) => {
    const check = async (one: Attach) => {
      const drew = (await one.shown()) ? "Blood" : "Rust";
      if (drew !== ui) throw new Failure(`this is the ${drew} UI:\n${one.output}`);
      await one.detach();
      also(one.output);
    };
    await attempt(`${what}: ${ui}`, args, check, env, program);
  };
  const session = ["attach", SESSION];
  await uses("Blood", "phux", []);
  await uses("Blood", "phux attach SESSION", session);
  const first = home.recording("first");
  await uses("Blood", "phux attach --rec", [...session, "--rec", first], {}, () => recorded(first));
  const far = ["attach", "--ssh", "far", SESSION];
  const link = { PHUX_SSH: home.script("ssh", ssh(home.phux, home.env["PHUX_SOCKET"] ?? "")) };
  await uses("Blood", "phux attach --ssh", far, link);
  await uses("Blood", "phux new", ["new", "another"]);
  await uses("Rust", "PHUX_UI=rust", session, { PHUX_UI: "rust" });
  home.configure("[labs]\nblood-ui = false\n");
  await uses("Rust", "labs.blood-ui = false", session);
  await uses("Blood", "PHUX_UI=blood over the setting", session, { PHUX_UI: "blood" });
  home.configure();

  // Nowhere to put the client: a file is where its directory should be.
  const directory = join(home.folder, ".local/state/phux/blood-ui");
  if (!existsSync(directory)) throw new Failure(`the client is not in ${directory}`);
  rmSync(directory, { recursive: true });
  writeFileSync(directory, "");
  const reasoned = async (what: string, args: readonly string[], env?: Env, program?: string) => {
    const once = (said: string) => {
      const why = said.split("\n").filter((line) => line.includes("the Blood UI cannot start"));
      if (why.length !== 1) throw new Failure(`not one line with the reason:\n${said}`);
    };
    await uses("Rust", what, args, env, once, program);
  };
  await reasoned("a client that cannot be written", session);
  await reasoned("the same with --ssh", far, link);
  const second = home.recording("second");
  await uses("Rust", "the same with --rec", [...session, "--rec", second], {}, () =>
    recorded(second),
  );
  rmSync(directory);

  if (Bun.which("bwrap") === null) say("not run, without bwrap: a read-only HOME");
  else {
    const bound = `exec bwrap --dev-bind / / --ro-bind '${home.folder}' '${home.folder}'`;
    const sealed = home.script("sealed", `#!/bin/sh\n${bound} '${home.phux}' "$@"\n`);
    await reasoned("a read-only HOME", session, {}, sealed);
    await reasoned("the same with --ssh", far, link, sealed);
  }
  await uses("Blood", "a client written anew", session);
  for (const name of readdirSync(directory)) chmodSync(join(directory, name), 0o600);
  await uses("Blood", "a client that may not be run is written anew", session);
  rmSync(directory, { recursive: true });

  await attempt("a client that fails at once: Rust", session, async (one) => {
    await one.crash();
    await until(
      () => one.output.includes("using the Rust UI"),
      () => `word of the crash:\n${one.output}`,
    );
    one.output = one.output.slice(one.output.indexOf("using the Rust UI"));
    if (await one.shown()) throw new Failure("the Rust UI did not take over");
    await one.detach();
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
    if (!(await one.shown())) throw new Failure("the Blood client did not come back");
    await Bun.sleep(SETTLED);
    await one.crash();
    await one.ended(1);
    await until(
      () => one.output.includes("PHUX_UI=rust"),
      () => `the way out:\n${one.output}`,
    );
  });
  return failed;
}

/** Fails unless ARCHIVE attaches with its own Blood client, and with the Rust UI when it should. */
export async function packedCheck(archive: string, say: (line: string) => void): Promise<void> {
  // Short: a socket's path has a limit of about a hundred bytes.
  const home = new Home(mkdtempSync(join(tmpdir(), "bp.")));
  let server: Bun.Subprocess | undefined;
  try {
    await home.install(resolve(archive));
    home.configure();
    server = Bun.spawn([home.phux, "server", "--exit-after-idle", "120s"], {
      env: home.env,
      cwd: home.folder,
      stdin: "ignore",
      stdout: "ignore",
      stderr: "ignore",
    });
    await until(
      () => existsSync(join(home.folder, "run/s")),
      () => "the server",
    );
    await run([home.phux, "new", "--json", "-s", SESSION, "--", "/bin/sh"], home.env);
    const failed = await cases(home, say);
    if (failed > 0) throw new Failure(`${String(failed)} cases failed`);
  } finally {
    server?.kill("SIGTERM");
    await server?.exited;
    rmSync(home.folder, { recursive: true, force: true });
  }
}
