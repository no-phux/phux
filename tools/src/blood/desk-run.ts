// Runs the desktop app under a script, against a phux server of its own that ends with it.
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { Failure, required, UsageError } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { desk } from "./desk.ts";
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

/** Ends the servers that the script started as other computers, each at `NAME/s` in its home. */
async function stopOthers(server: Server, home: string): Promise<void> {
  if (!existsSync(home)) return;
  for (const name of readdirSync(home)) await stopAt(server, join(home, name, "s"));
}

/** The command that a script says it needs, `# needs COMMAND`, when this phux is older than that. */
async function lacking(phux: string, script: string): Promise<string> {
  const command = /^# needs (\S+)$/m.exec(await Bun.file(script).text())?.[1] ?? "";
  if (command === "") return "";
  const asked = Bun.spawn([phux, command, "--help"], { stdio: ["ignore", "ignore", "ignore"] });
  return (await asked.exited) === 0 ? "" : command;
}

/** `SCRIPT [CONFIG]`: builds the app if anything changed, unless `DESK` names one, and answers what it exits with. */
export async function deskRun(args: readonly string[]): Promise<number> {
  const [script, config, ...rest] = args;
  if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
  const path = resolve(required(script, "SCRIPT"));
  const phux = process.env["PHUX"] ?? Bun.which("phux");
  if (phux === null) throw new Failure("no phux to run a server with; set PHUX");
  const lacks = await lacking(phux, path);
  if (lacks !== "") {
    process.stdout.write(`skipped: ${phux} has no ${lacks}. Set PHUX to a newer one.\n`);
    return 0;
  }
  const given = process.env["DESK"];
  const program = given ?? join(ROOT, "blood/.work/desk/desk");
  const built = given === undefined ? desk(["build", "desk.main", "-o", program]) : 0;
  if (built !== 0) return built;
  const extra = config === undefined ? "" : await Bun.file(resolve(config)).text();
  // phux takes no socket in a folder that others may write to.
  const mask = process.umask(0o022);
  // Several worktrees run this on one machine: the name says whose it is.
  const folder = mkdtempSync(join(tmpdir(), `desk-${basename(ROOT)}-`));
  const server = await Server.start(phux, folder, extra);
  try {
    // A script that says `# no server` begins as the app does for a person who never ran phux.
    const script = await Bun.file(path).text();
    const alone = /^# no server$/m.test(script);
    // One that says `# keeps windows` has a file of windows, and can start a second app on it.
    const state = join(folder, "home", "windows", "desktop.json");
    const keeps = /^# keeps windows$/m.test(script) ? ["--state", state] : [];
    if (alone) await server.stop();
    else await server.create("work");
    const bin = join(folder, "bin");
    mkdirSync(bin);
    symlinkSync(phux, join(bin, "phux"));
    // Only this server's environment: one of the person's own is never reached.
    const env = {
      ...server.env,
      PATH: `${bin}:${server.env["PATH"] ?? ""}`,
      DESK: program,
      DESK_STATE: state,
    };
    const app = Bun.spawn(
      [program, ...(alone ? [] : ["--session", "work"]), ...keeps, "--script", path],
      {
        env,
        stdio: ["ignore", "inherit", "inherit"],
        timeout: LIMIT_MS,
      },
    );
    const status = await app.exited;
    if (app.signalCode !== null) throw new Failure(`the script was ended by ${app.signalCode}`);
    return status;
  } finally {
    await stopOthers(server, join(folder, "home"));
    await server.stop();
    // The app may have started another in its place.
    await stopAt(server, server.env["PHUX_SOCKET"] ?? "");
    rmSync(folder, { recursive: true, force: true });
    process.umask(mask);
  }
}
