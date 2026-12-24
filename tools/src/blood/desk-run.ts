// Runs the desktop app under a script, against a phux server of its own that ends with it.
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure, required, UsageError } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { desk } from "./desk.ts";
import { Server } from "./rig.ts";

/** The app must be done by then, or it hangs. */
const LIMIT_MS = 60_000;

/** The app that DESK names, or else a new build if anything changed. */
function app(): string | number {
  const given = process.env["DESK"];
  if (given !== undefined) return resolve(given);
  const program = join(ROOT, "blood/.work/desk/desk");
  const built = desk(["build", "desk.main", "-o", program]);
  return built === 0 ? program : built;
}

/** Ends the servers that the script started as other computers, each at `NAME/s` in its home. */
async function stopOthers(server: Server, home: string): Promise<void> {
  if (!existsSync(home)) return;
  for (const name of readdirSync(home)) {
    const socket = join(home, name, "s");
    if (!existsSync(socket)) continue;
    const { stdout } = await server.try("status", "--json", "--socket", socket);
    const pid = Number(/"pid":\s*(\d+)/.exec(stdout)?.[1] ?? 0);
    if (pid > 1) process.kill(pid, "SIGTERM");
  }
}

/** `SCRIPT [CONFIG]`: answers what the app exits with. */
export async function deskRun(args: readonly string[]): Promise<number> {
  const [script, config, ...rest] = args;
  if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
  const path = resolve(required(script, "SCRIPT"));
  const phux = process.env["PHUX"] ?? Bun.which("phux");
  if (phux === null) throw new Failure("no phux to run a server with; set PHUX");
  const program = app();
  if (typeof program === "number") return program;
  const extra = config === undefined ? "" : await Bun.file(resolve(config)).text();
  // phux takes no socket in a folder that others may write to.
  const mask = process.umask(0o022);
  const folder = mkdtempSync(join(tmpdir(), "desk-"));
  const server = await Server.start(phux, folder, extra);
  try {
    await server.create("work");
    const bin = join(folder, "bin");
    mkdirSync(bin);
    symlinkSync(phux, join(bin, "phux"));
    // Only this server's environment: one of the person's own is never reached.
    const env = { ...server.env, PATH: `${bin}:${server.env["PATH"] ?? ""}` };
    const app = Bun.spawn([program, "--session", "work", "--script", path], {
      env,
      stdio: ["ignore", "inherit", "inherit"],
      timeout: LIMIT_MS,
    });
    return await app.exited;
  } finally {
    await stopOthers(server, join(folder, "home"));
    await server.stop();
    rmSync(folder, { recursive: true, force: true });
    process.umask(mask);
  }
}
