// Runs the desktop app under scripts, each against a phux server of its own that ends with it.
import {
  copyFileSync,
  closeSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { Failure, required, UsageError } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import { desk } from "./desk.ts";
import { lateBy, lateServer, wrapPhux } from "./late.ts";
import { Server } from "./rig.ts";

/** The app must be done by then, or it hangs. Each wait of a script has a limit of its own. */
const LIMIT_MS = 180_000;

/** Ends the server that answers at a socket of this run, if one does. */
async function stopAt(server: Server, socket: string): Promise<void> {
  if (!existsSync(socket)) return;
  const { stdout } = await server.try("status", "--json", "--socket", socket);
  const pid = Number(/"pid":\s*(\d+)/.exec(stdout)?.[1] ?? 0);
  if (pid > 1) process.kill(pid, "SIGTERM");
}

/** What a server's socket is called. That says which phux it is of, so another computer has the same name. */
const SOCKETS = { "1.x": "s", "2.0": "phux2.sock" } as const;
/** `~/ask ARGS` asks with `phux ask` and prints the answer. A 1.x server types it, a 2.0 one gives it to who asked. */
const ASKS = {
  "1.x": '#!/bin/sh\nphux ask "$@" >&2 && read -r answer && printf "%s\\n" "$answer"\n',
  "2.0": '#!/bin/sh\nexec phux ask --wait "$@"\n',
} as const;

/** Ends the servers that the script started as other computers, each at `NAME/$SOCK` in its home. */
async function stopOthers(server: Server, home: string, socket: string): Promise<void> {
  if (!existsSync(home)) return;
  for (const name of readdirSync(home)) await stopAt(server, join(home, name, socket));
}

/** The command that a script says it needs, `# needs COMMAND [SUBCOMMAND]`, when this phux is older than that. */
async function lacking(phux: string, script: string): Promise<string> {
  const command = /^# needs (.+)$/m.exec(await Bun.file(script).text())?.[1] ?? "";
  if (command === "") return "";
  const asked = Bun.spawn([phux, ...command.split(" "), "--help"], {
    stdio: ["ignore", "ignore", "ignore"],
  });
  return (await asked.exited) === 0 ? "" : command;
}

/**
 * Why a script is not for this system or server, as it says with `# only linux: WHY` or
 * `# only 2.0: WHY`, empty when it is.
 */
export function elsewhere(
  text: string,
  system: string = process.platform,
  server: keyof typeof SOCKETS = "2.0",
): string {
  const [, only = system, why = ""] = /^# only (linux|darwin|1\.x|2\.0): (\S.*)$/m.exec(text) ?? [];
  return only === system || only === server ? "" : `only for ${only}: ${why}`;
}

/**
 * The waits of a script that the line typed before them ends at once, as the pane shows it before the command
 * has run. A `gone` between them helps when it is for something of the screen before, which the command clears.
 * One for a part of the line does not: it passes while the shell has not shown the line yet.
 */
export function idleWaits(text: string): string[] {
  const found: string[] = [];
  let [typed, sent] = ["", ""];
  for (const [at, whole] of text.split("\n").entries()) {
    const [, verb = "", rest = ""] = /^(?:(?:mac|linux) )?(\S+) ?(.*)$/.exec(whole.trim()) ?? [];
    if (["", "sleep", "shot"].includes(verb) || verb.startsWith("#")) continue;
    if (verb === "wait") {
      if (sent.includes(rest)) found.push(`line ${at + 1}: ${whole.trim()}`);
      continue;
    }
    if (verb === "gone" && sent.includes(rest)) continue;
    sent = verb === "key" && rest === "enter" ? typed : "";
    typed = verb === "type" ? typed + rest : "";
  }
  return found;
}

/** An ssh-agent of this run with one key, `id` in the home of the run. */
function startAgent(server: Server, socket: string): Bun.Subprocess {
  const agent = Bun.spawn(["ssh-agent", "-D", "-a", socket], {
    env: server.env,
    stdio: ["ignore", "ignore", "inherit"],
  });
  const make =
    'ssh-keygen -q -t ed25519 -N "" -C desk -f "$HOME/id" && until ssh-add -q "$HOME/id"; do sleep 0.1; done && rm "$HOME/id"';
  const made = Bun.spawnSync(["sh", "-c", make], {
    env: { ...server.env, SSH_AUTH_SOCK: socket },
    stdio: ["ignore", "ignore", "ignore"],
    timeout: 10_000,
  });
  if (!made.success) {
    agent.kill();
    throw new Failure("no ssh-agent could be started");
  }
  return agent;
}

/** What came of a script. One that was left out never counts as passed. */
type Ending =
  | { readonly name: string; readonly status: "passed" }
  | {
      readonly name: string;
      /** `skipped` for what this phux lacks, `elsewhere` for a script of another system. */
      readonly status: "failed" | "skipped" | "elsewhere";
      readonly why: string;
    };

type Options = {
  readonly phux: string;
  /** Which phux the servers are of, from `DESK_LINE`. */
  readonly line: keyof typeof SOCKETS;
  readonly program: string;
  readonly config: string | undefined;
  /** Each script gets a folder of its name there, with its `log` and its pictures. */
  readonly out: string | undefined;
};

/** The phux of this tree, never the one on PATH: an older one lacks commands, and then scripts are skipped. */
function ownPhux(): string {
  const phux = resolve(process.env["PHUX"] ?? join(ROOT, "target/debug/phux"));
  if (existsSync(phux)) return phux;
  throw new Failure(`no phux at ${phux}: build it from this tree, or name one with PHUX`);
}

/** Whether something under `crates` was committed after this program was built. */
function olderThanTree(phux: string): boolean {
  const last = Bun.spawnSync(["git", "log", "-1", "--format=%ct", "--", "crates"], { cwd: ROOT });
  return statSync(phux).mtimeMs / 1000 < Number(last.stdout.toString().trim());
}

/** Drives the app by the script at `path`, and answers why that failed, if it did. */
async function drive(
  server: Server,
  folder: string,
  path: string,
  options: Options,
): Promise<string> {
  const { phux, program, out } = options;
  const text = await Bun.file(path).text();
  const { protocol } = await server.json("status", "--json");
  if (table(protocol)["major"] !== Number(options.line[0])) {
    return `${phux} started no ${options.line} server; --features line2 gives it 2.0`;
  }
  // A script that says `# no server` begins as the app does for a person who never ran phux.
  const alone = /^# no server$/m.test(text);
  // One that says `# keeps windows` has a file of windows, and can start a second app on it.
  const state = join(folder, "home", "windows", "desktop.json");
  const keeps = /^# keeps windows$/m.test(text) ? ["--state", state] : [];
  if (alone) await server.stop();
  else await server.create("work");
  const bin = join(folder, "bin");
  mkdirSync(bin, { recursive: true });
  const late = lateBy(process.env["DESK_LATE"]);
  const client = process.env["BPHUX"];
  if (late > 0 || client !== undefined) wrapPhux(phux, folder, bin, late, client);
  else symlinkSync(phux, join(bin, "phux"));
  writeFileSync(join(folder, "home", "ask"), ASKS[options.line], { mode: 0o755 });
  // Only this server's environment: one of the person's own is never reached.
  const env: Record<string, string> = {
    ...server.env,
    DESK: program,
    REPO: ROOT,
    SOCK: SOCKETS[options.line],
    DESK_STATE: state,
  };
  const place = out === undefined ? process.cwd() : join(out, basename(path, ".desk"));
  mkdirSync(place, { recursive: true });
  const log = out === undefined ? undefined : openSync(join(place, "log"), "w");
  let agent: Bun.Subprocess | undefined;
  let slow: Awaited<ReturnType<typeof lateServer>> | undefined;
  try {
    if (late > 0 && !alone) {
      const own = required(server.env["PHUX_SOCKET"], "the socket of the server");
      slow = await lateServer(own, join(folder, "late"), late);
    }
    const by = slow === undefined ? [] : ["--socket", slow.socket];
    if (/^# ssh agent$/m.test(text)) {
      env["SSH_AUTH_SOCK"] = join(folder, "agent");
      agent = startAgent(server, env["SSH_AUTH_SOCK"]);
    }
    // What is there before the app starts: `# before SHELL COMMAND`.
    for (const [, before] of text.matchAll(/^# before (.+)$/gm)) {
      const did = Bun.spawnSync(["sh", "-c", before ?? ""], {
        env,
        cwd: place,
        stdio: ["ignore", log ?? "inherit", log ?? "inherit"],
        timeout: 10_000,
      });
      if (!did.success) return `could not do before the script: ${before}`;
    }
    // Windows from before say themselves what they show.
    const start = alone || existsSync(state) ? [] : ["--session", "work"];
    const app = Bun.spawn([program, ...by, ...start, ...keeps, "--script", path], {
      env,
      cwd: place,
      stdio: ["ignore", log ?? "inherit", log ?? "inherit"],
      timeout: LIMIT_MS,
    });
    const status = await app.exited;
    if (app.signalCode !== null) return `ended by ${app.signalCode}`;
    return status === 0 ? "" : `exit ${status}`;
  } finally {
    agent?.kill();
    slow?.listener.close();
    if (log !== undefined) closeSync(log);
  }
}

/**
 * Keeps what a failed script said, and its server, where the next run does not write over it:
 * `failed/NAME-TIME`. A fault that comes once in twenty runs has no other witness.
 */
function keep(name: string, folder: string, out: string | undefined): void {
  if (out === undefined) return;
  const time = new Date().toISOString().replace(/\W/g, "-");
  const place = join(out, "failed", `${name}-${time}`);
  mkdirSync(place, { recursive: true });
  for (const from of [join(out, name, "log"), join(folder, "server.log")])
    if (existsSync(from)) copyFileSync(from, join(place, basename(from)));
  process.stdout.write(`kept: ${place}\n`);
}

/** Runs one script against a server of its own. */
async function runOne(path: string, options: Options): Promise<Ending> {
  const name = basename(path, ".desk");
  const text = await Bun.file(path).text();
  const [idle] = idleWaits(text);
  if (idle !== undefined) {
    return { name, status: "failed", why: `${idle}: the line typed before it shows that already` };
  }
  const only = elsewhere(text, process.platform, options.line);
  if (only !== "") return { name, status: "elsewhere", why: only };
  const lacks = await lacking(options.phux, path);
  if (lacks !== "") return { name, status: "skipped", why: `${options.phux} has no \`${lacks}\`` };
  // What a script needs of the server is in a file of its name.
  const own = path.replace(/\.desk$/, ".toml");
  const from = options.config ?? (existsSync(own) ? own : undefined);
  const extra = from === undefined ? "" : await Bun.file(from).text();
  // Several worktrees run this on one machine: the name says whose it is.
  const folder = mkdtempSync(join(tmpdir(), `desk-${basename(ROOT)}-`));
  const server = await Server.start(options.phux, folder, extra, SOCKETS[options.line]);
  try {
    const why = await drive(server, folder, path, options);
    if (why !== "") keep(name, folder, options.out);
    return why === "" ? { name, status: "passed" } : { name, status: "failed", why };
  } finally {
    await stopOthers(server, join(folder, "home"), SOCKETS[options.line]);
    await server.stop();
    // One from before 2.0, which a script started beside it.
    await stopAt(server, join(folder, "phux.sock"));
    // The app may have started another in its place.
    await stopAt(server, server.env["PHUX_SOCKET"] ?? "");
    rmSync(folder, { recursive: true, force: true });
  }
}

/** What breaks outside of the app counts for its script alone, and the others still run. */
async function runSafely(path: string, options: Options): Promise<Ending> {
  try {
    return await runOne(path, options);
  } catch (error) {
    const why = error instanceof Error ? error.message : String(error);
    return { name: basename(path, ".desk"), status: "failed", why };
  }
}

/** Runs `jobs` scripts at a time. The endings are in the order of the scripts. */
async function runAll(paths: readonly string[], jobs: number, options: Options): Promise<Ending[]> {
  const endings: Ending[] = [];
  const waiting = [...paths.entries()];
  const worker = async (): Promise<void> => {
    for (let next = waiting.shift(); next !== undefined; next = waiting.shift())
      endings[next[0]] = await runSafely(next[1], options);
  };
  await Promise.all(Array.from({ length: jobs }, worker));
  return endings;
}

/** `NAME=REASON` each: the scripts that CI may skip, and why. */
export function allowedSkips(given: readonly string[]): ReadonlyMap<string, string> {
  return new Map(
    given.map((entry) => {
      const [, name, reason] = /^([^=]+)=\s*(\S.*)$/.exec(entry) ?? [];
      if (name === undefined || reason === undefined)
        throw new UsageError(`--may-skip needs NAME=REASON, not ${entry}`);
      return [name, reason];
    }),
  );
}

/** Each script that did not pass, with its reason, and then the counts. */
export function summary(
  endings: readonly Ending[],
  allowed: ReadonlyMap<string, string>,
): readonly string[] {
  const lines = endings.flatMap((ending) => {
    if (ending.status === "passed") return [];
    const reason = ending.status === "skipped" ? allowed.get(ending.name) : undefined;
    const may = reason === undefined ? "" : ` (allowed: ${reason})`;
    return [`${ending.status}: ${ending.name}: ${ending.why}${may}`];
  });
  const count = (status: Ending["status"]): number =>
    endings.filter((ending) => ending.status === status).length;
  const counts = (["passed", "skipped", "elsewhere", "failed"] as const).map(
    (status) => `${count(status)} ${status}`,
  );
  return [...lines, counts.join(", ")];
}

/** Whether nothing failed, and in CI also nothing was skipped but what is allowed. */
export function isGood(
  endings: readonly Ending[],
  allowed: ReadonlyMap<string, string>,
  place: "ci" | "here",
): boolean {
  return endings.every(
    ({ name, status }) =>
      status === "passed" ||
      status === "elsewhere" ||
      (status === "skipped" && (place === "here" || allowed.has(name))),
  );
}

/** The end of the log of each that failed. */
function printLogs(endings: readonly Ending[], out: string): void {
  for (const { name, status } of endings) {
    const log = join(out, name, "log");
    if (status !== "failed" || !existsSync(log)) continue;
    const tail = readFileSync(log, "utf8").split("\n").slice(-40).join("\n");
    process.stdout.write(`== ${log}\n${tail}\n`);
  }
}

function parse(args: readonly string[]) {
  return parseArgs({
    args: [...args],
    allowPositionals: true,
    options: {
      config: { type: "string" },
      out: { type: "string" },
      jobs: { type: "string", default: "1" },
      "may-skip": { type: "string", multiple: true, default: [] },
    },
  });
}

/** Builds the app if anything changed, unless `DESK` names one, and drives it by each script. */
export async function deskRun(args: readonly string[]): Promise<number> {
  const { values, positionals } = parse(args);
  required(positionals[0], "SCRIPT");
  const jobs = Number(values.jobs);
  if (!Number.isInteger(jobs) || jobs < 1) throw new UsageError(`--jobs cannot be ${values.jobs}`);
  const allowed = allowedSkips(values["may-skip"]);
  const phux = ownPhux();
  const line = process.env["DESK_LINE"] ?? "2.0";
  if (line !== "1.x" && line !== "2.0") throw new UsageError(`DESK_LINE cannot be ${line}`);
  const given = process.env["DESK"];
  const program = resolve(given ?? join(ROOT, "blood/.work/desk/desk"));
  const built = given === undefined ? desk(["build", "desk.main", "-o", program]) : 0;
  if (built !== 0) return built;
  const config = values.config === undefined ? undefined : resolve(values.config);
  // Several in one folder would write over each other's pictures.
  const many = positionals.length > 1 ? join(ROOT, "blood/.work/desk/scripts") : undefined;
  const wanted = values.out ?? many;
  const out = wanted === undefined ? undefined : resolve(wanted);
  // phux takes no socket in a folder that others may write to.
  const mask = process.umask(0o022);
  try {
    const paths = positionals.map((path) => resolve(path));
    const endings = await runAll(paths, jobs, { phux, line, program, config, out });
    if (out !== undefined) printLogs(endings, out);
    process.stdout.write(`${summary(endings, allowed).join("\n")}\n`);
    if (olderThanTree(phux)) process.stdout.write(`${phux} is older than crates/ of this tree.\n`);
    return isGood(endings, allowed, process.env["CI"] === undefined ? "here" : "ci") ? 0 : 1;
  } finally {
    process.umask(mask);
  }
}
