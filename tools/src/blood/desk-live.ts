// Keeps the desktop app of this checkout open while its source changes: each change builds it and starts it
// again with the windows it had. Blood can load new code into a running program (`--emit dylib`), but only while
// no type of its state changes, and it builds as long: what it would save is the start of the app.
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, watch } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { Failure, UsageError } from "../lib/command.ts";
import { status } from "../lib/output.ts";
import { ROOT } from "../lib/repo.ts";
import { desk } from "./desk.ts";
import { Server } from "./rig.ts";

/** Beside the workspace: a new file inside makes the compiler look at everything again. */
const PLACE = join(ROOT, "blood/.work/desk-live");
/** An editor saves in several steps, and a formatter comes after it. */
const SETTLE_MS = 60;
/** What says where the display is. The rest of the person's environment stays away from a throwaway server. */
const DISPLAY = ["DISPLAY", "XAUTHORITY"];

type Env = Record<string, string | undefined>;
/** Where the app runs: its options, its environment, and what is done afterwards. */
type Where = {
  readonly args: readonly string[];
  readonly env: Env;
  readonly leave: () => Promise<void>;
};

/** Whether a change of FILE, below a package, can change the app. The compiler keeps its store in `.blood`. */
export function counts(file: string): boolean {
  return !/(^|\/)(\.|scripts\/)|_tests\.blood$|\.md$|~$/.test(file);
}

/** The environment of a throwaway server, with the display of the person. */
export function shown(server: Env, own: Env): Env {
  const wayland = own["WAYLAND_DISPLAY"];
  const runtime = own["XDG_RUNTIME_DIR"];
  const env: Env = { ...server };
  for (const name of DISPLAY) env[name] = own[name];
  // A name alone is looked for in the runtime folder, which is another one here.
  if (wayland !== undefined) env["WAYLAND_DISPLAY"] = resolve(runtime ?? "/", wayland);
  return env;
}

/** The server that the person names, with their settings. Its windows are kept for the next time. */
function owned(socket: string | undefined, name: string): Where {
  const named = socket === undefined ? [] : ["--socket", resolve(socket)];
  return {
    args: ["--state", join(PLACE, `${name}.json`), ...named],
    env: { ...process.env, PHUX_NO_UPDATE_CHECK: "1" },
    leave: () => Promise.resolve(),
  };
}

/** A server, a home and settings that nobody used. They end with this. */
async function throwaway(): Promise<Where> {
  const built = join(ROOT, "target/blood/phux");
  const phux = process.env["PHUX"] ?? (existsSync(built) ? built : Bun.which("phux"));
  if (phux === null) throw new Failure("no phux on the PATH: install it, or name one with PHUX");
  const folder = mkdtempSync(join(tmpdir(), "desk-live-"));
  const server = await Server.start(resolve(phux), folder, "", "phux2.sock");
  return {
    args: ["--state", join(folder, "desktop.json")],
    env: { ...shown(server.env, process.env), PHUX_BIN: resolve(phux) },
    async leave() {
      await server.stop();
      rmSync(folder, { recursive: true, force: true });
    },
  };
}

function sum(path: string): string {
  return existsSync(path) ? Bun.hash(readFileSync(path)).toString() : "";
}

/** Runs the app until the person quits it or ends this. One that fails waits for the next change. */
async function keepOpen(program: string, where: Where, build: () => number): Promise<void> {
  const start = () =>
    Bun.spawn([program, ...where.args], {
      env: where.env,
      stdio: ["ignore", "inherit", "inherit"],
    });
  let changed = Promise.withResolvers<"changed">();
  const told = Promise.withResolvers<"told">();
  const watchers = ["client", "desktop"].map((name) =>
    watch(join(ROOT, "blood", name), { recursive: true }, (_, file) => {
      if (file !== null && counts(file)) changed.resolve("changed");
    }),
  );
  const tell = () => told.resolve("told");
  process.on("SIGINT", tell).on("SIGTERM", tell);
  let app = start();
  try {
    for (;;) {
      const left = app.exited.then((code) => (code === 0 ? "quit" : changed.promise));
      if ((await Promise.race([changed.promise, told.promise, left])) !== "changed") return;
      const since = performance.now();
      await Bun.sleep(SETTLE_MS);
      changed = Promise.withResolvers();
      const was = sum(program);
      // The compiler has said why. The app stays as it is.
      if (build() !== 0 || sum(program) === was) continue;
      app.kill();
      await app.exited;
      app = start();
      status(
        "ok",
        `started again, ${((performance.now() - since) / 1000).toFixed(1)} s after the change`,
      );
    }
  } finally {
    for (const watcher of watchers) watcher.close();
    app.kill();
    await app.exited;
  }
}

export function previewArgs(device?: string): string[] {
  if (device === undefined) return [];
  if (device !== "phone" && device !== "duo") throw new UsageError("--preview takes phone or duo");
  return ["--preview", device, "--size", device === "phone" ? "402x874" : "951x669"];
}

/** Builds the app, opens it beside the installed one, and again after each change of its source. */
export async function deskLive(args: readonly string[]): Promise<number> {
  const { values } = parseArgs({
    args: [...args],
    options: {
      own: { type: "boolean", default: false },
      socket: { type: "string" },
      preview: { type: "string" },
      release: { type: "boolean", default: false },
    },
  });
  if (values.own && values.socket !== undefined)
    throw new UsageError("--own is your own server and --socket another; give one of them");
  const preview = previewArgs(values.preview);
  mkdirSync(PLACE, { recursive: true });
  // A Mac shows the program's name in the menu bar and the Dock.
  const program = join(PLACE, values.preview ? `Phux Live ${values.preview}` : "Phux Live");
  const mode = values.release ? "--release" : "--dev";
  // One person waits for this build: it takes the whole machine, unless they say otherwise.
  process.env["BLOOD_JOBS"] ??= String(navigator.hardwareConcurrency);
  const build = () => desk(["build", "desk.main", mode, "-o", program]);
  const built = build();
  if (built !== 0) return built;
  const where =
    values.own || values.socket !== undefined
      ? owned(values.socket, values.preview ?? "desktop")
      : await throwaway();
  try {
    await keepOpen(program, { ...where, args: [...where.args, ...preview] }, build);
    return 0;
  } finally {
    await where.leave();
  }
}
