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
import { oldPhux } from "../dev/old-phux.ts";
import { ROOT } from "../lib/repo.ts";
import { table } from "../lib/value.ts";
import { desk } from "./desk.ts";
import { detour, lateBy, lateServer, wrapPhux } from "./late.ts";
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

/** What a server's socket is called, so another computer has the same name. */
const SOCKET = "phux2.sock";
/** `~/ask ARGS` asks with `phux ask` and prints the answer. */
const ASK = '#!/bin/sh\nexec phux ask --wait "$@"\n';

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
 * Why a script is not for this system, as it says with `# only linux: WHY`, empty when it is.
 */
export function elsewhere(text: string, system: string = process.platform): string {
  const [, only = system, why = ""] = /^# only (linux|darwin): (\S.*)$/m.exec(text) ?? [];
  return only === system ? "" : `only for ${only}: ${why}`;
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
  readonly program: string;
  readonly config: string | undefined;
  /** Each script gets a folder of its name there, with its `log` and its pictures. */
  readonly out: string | undefined;
};

/** The phux of this tree, never the one on PATH: an older one lacks commands, and then scripts are skipped. */
function ownPhux(): string {
  const phux = resolve(process.env["PHUX"] ?? join(ROOT, "target/blood/phux"));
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
  if (table(protocol)["major"] !== 2) return `${phux} started no 2.0 server`;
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
  const own = required(server.env["PHUX_SOCKET"], "the socket of the server");
  const way = late > 0 && !alone ? detour(own, join(folder, "late")) : undefined;
  if (late > 0 || client !== undefined) wrapPhux(phux, folder, bin, late, { client, way });
  else symlinkSync(phux, join(bin, "phux"));
  writeFileSync(join(folder, "home", "ask"), ASK, { mode: 0o755 });
  // Only this server's environment: one of the person's own is never reached.
  const env: Record<string, string> = {
    ...server.env,
    DESK: program,
    // For a script that runs one of the tools of this tree.
    BUN: process.execPath,
    REPO: ROOT,
    SOCK: SOCKET,
    DESK_STATE: state,
    // What the app shows, for a second start of it.
    DESK_SOCKET: way?.socket ?? own,
    // No script hears a microphone or needs the model: one writes a stand-in there (`speak.sh`).
    DESK_VOICE: process.env["DESK_VOICE"] ?? join(folder, "home", "phux-voice"),
  };
  // A released 1.x, for a server that this phux can't be any more.
  if (text.includes("$OLD_PHUX")) env["OLD_PHUX"] = oldPhux();
  const place = out === undefined ? process.cwd() : join(out, basename(path, ".desk"));
  mkdirSync(place, { recursive: true });
  const log = out === undefined ? undefined : openSync(join(place, "log"), "w");
  let agent: Bun.Subprocess | undefined;
  let endWay: (() => void) | undefined;
  try {
    if (way !== undefined) endWay = await lateServer(way, late);
    const by = way === undefined ? [] : ["--socket", way.socket];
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
    endWay?.();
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
  const only = elsewhere(text);
  if (only !== "") return { name, status: "elsewhere", why: only };
  const lacks = await lacking(options.phux, path);
  if (lacks !== "") return { name, status: "skipped", why: `${options.phux} has no \`${lacks}\`` };
  // What a script needs of the server is in a file of its name.
  const own = path.replace(/\.desk$/, ".toml");
  const from = options.config ?? (existsSync(own) ? own : undefined);
  const extra = from === undefined ? "" : await Bun.file(from).text();
  // Several worktrees run this on one machine: the end of the name says whose it is. All of it would leave a Mac, whose
  // folder for this is long already, no room for the path of a socket.
  const folder = mkdtempSync(join(tmpdir(), `desk-${basename(ROOT).slice(-8)}-`));
  const server = await Server.start(options.phux, folder, extra, SOCKET);
  try {
    const why = await drive(server, folder, path, options);
    if (why !== "") keep(name, folder, options.out);
    return why === "" ? { name, status: "passed" } : { name, status: "failed", why };
  } finally {
    await stopOthers(server, join(folder, "home"), SOCKET);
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

/** Scripts by name, and why each may end otherwise than passed. */
type Reasons = ReadonlyMap<string, string>;

/** `NAME=REASON` each: the scripts that CI may skip with `--may-skip`, or that are red for now with `--red`. */
export function reasons(given: readonly string[], option: string): Reasons {
  return new Map(
    given.map((entry) => {
      const [, name, reason] = /^([^=]+)=\s*(\S.*)$/.exec(entry) ?? [];
      if (name === undefined || reason === undefined)
        throw new UsageError(`${option} needs NAME=REASON, not ${entry}`);
      return [name, reason];
    }),
  );
}

/** Each script that did not pass, with its reason, and then the counts. One that is `red` for now and passed is named too. */
export function summary(
  endings: readonly Ending[],
  allowed: Reasons,
  red: Reasons = new Map(),
): readonly string[] {
  const lines = endings.flatMap((ending) => {
    if (ending.status === "passed")
      return red.has(ending.name) ? [`passed: ${ending.name}: take it out of --red`] : [];
    const known = { skipped: allowed, failed: red, elsewhere: undefined }[ending.status];
    const reason = known?.get(ending.name);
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

/** Whether nothing failed but what is red for now, which has to, and in CI also nothing was skipped but what is allowed. */
export function isGood(
  endings: readonly Ending[],
  allowed: Reasons,
  place: "ci" | "here",
  red: Reasons = new Map(),
): boolean {
  return endings.every(
    ({ name, status }) =>
      (status === "passed" && !red.has(name)) ||
      (status === "failed" && red.has(name)) ||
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
      red: { type: "string", multiple: true, default: [] },
    },
  });
}

/** Builds the app if anything changed, unless `DESK` names one, and drives it by each script. */
export async function deskRun(args: readonly string[]): Promise<number> {
  const { values, positionals } = parse(args);
  required(positionals[0], "SCRIPT");
  const jobs = Number(values.jobs);
  if (!Number.isInteger(jobs) || jobs < 1) throw new UsageError(`--jobs cannot be ${values.jobs}`);
  const allowed = reasons(values["may-skip"], "--may-skip");
  const red = reasons(values.red, "--red");
  const phux = ownPhux();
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
    const endings = await runAll(paths, jobs, { phux, program, config, out });
    if (out !== undefined) printLogs(endings, out);
    process.stdout.write(`${summary(endings, allowed, red).join("\n")}\n`);
    if (olderThanTree(phux)) process.stdout.write(`${phux} is older than crates/ of this tree.\n`);
    return isGood(endings, allowed, process.env["CI"] === undefined ? "here" : "ci", red) ? 0 : 1;
  } finally {
    process.umask(mask);
  }
}
