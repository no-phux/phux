// Ends the programs behind a program's own screen at a bad moment, one after the other, and looks at what is left:
// only that tile says so, it can be run again, and nothing that was started for it goes on.
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { Home, run, until } from "./packed.ts";

/** It is asked whether it is there, and has 20 seconds. */
const HANGS = 40_000;
/** The program that has them all. */
const MAKER = /creator window$/;
const EDGE = /\/phux-edge /;

/** `serves` starts the server, if that is a program of its own. */
export async function screensCheck(
  program: string,
  serves: string | undefined,
  say: (line: string) => void,
): Promise<void> {
  // The path of a socket in there has to be short.
  const home = new Home(mkdtempSync(join(tmpdir(), "bs.")), "phux2.sock");
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const socket = join(home.folder, "run/phux2.sock");
  let server: Bun.Subprocess | undefined;
  const boot = (): void => {
    const argv =
      serves === undefined
        ? [home.phux, "--socket", socket, "server", "--no-seed"]
        : [resolve(serves), "--socket", socket];
    server = Bun.spawn(argv, {
      env: home.env,
      cwd: home.folder,
      stdio: ["ignore", "ignore", "ignore"],
    });
  };
  /** Every program that names the folder of this test, and the one that has all screens. */
  const all = async (): Promise<{ pid: number; args: string }[]> => {
    const listed = await run(["ps", "-axo", "pid=,ppid=,args="], { PATH: "/usr/bin:/bin" });
    return listed.split("\n").flatMap((line) => {
      const [, pid = "", parent = "", args = ""] = /^\s*(\d+)\s+(\d+) (.*)$/.exec(line) ?? [];
      return Number(pid) !== server?.pid &&
        (args.includes(home.folder) || (Number(parent) === server?.pid && MAKER.test(args)))
        ? [{ pid: Number(pid), args }]
        : [];
    });
  };
  const one = async (what: RegExp): Promise<number> => {
    const found = (await all()).find(({ args }) => what.test(args));
    if (found === undefined) throw new Failure(`no ${String(what)} runs`);
    return found.pid;
  };
  const state = async (at: string): Promise<string> => {
    const { blocks } = table(JSON.parse(await phux("ls", "--json")));
    const found = Array.isArray(blocks)
      ? blocks.map(table).find((block) => block["at"] === at)
      : undefined;
    return String(found?.["state"]);
  };
  const nothing = async (within = 10_000): Promise<void> => {
    const end = Date.now() + within;
    for (;;) {
      const left = (await all()).filter(({ args }) => !MAKER.test(args) && !EDGE.test(args));
      if (left.length === 0) return;
      if (Date.now() > end)
        throw new Failure(`goes on: ${left.map(({ args }) => args).join("\n")}`);
      await Bun.sleep(100);
    }
  };
  const runs = (at: string) =>
    until(
      async () => (await state(at)) === "running",
      () => `${at} to run`,
    );
  const over = async (at: string): Promise<void> => {
    await until(
      async () => /^(?:ended|down)$/.test(await state(at)),
      () => `${at} to say that it is over`,
    );
  };
  try {
    for (const name of ["run", "bin"]) mkdirSync(join(home.folder, name), { mode: 0o700 });
    copyFileSync(program, home.phux);
    home.configure();
    // Its name says whose it is.
    const app = home.script("app", "#!/bin/sh\nwhile :; do sleep 1; done\n");
    boot();
    await until(
      () => existsSync(socket),
      () => "the server",
    );
    const at = (await phux("spawn", "--app", app)).trim();
    await runs(at);
    await one(/\/app$/);
    process.kill(await one(/--holds/), "SIGKILL");
    await over(at);
    await nothing();
    say("ok  screens: one is killed, its tile says so, and nothing of it goes on");
    await phux("relaunch", at);
    await runs(at);
    say("ok  screens: it is run again");

    process.kill(await one(/--holds/), "SIGSTOP");
    await phux("agent", "surface", "snapshot", at, "--out", join(home.folder, "no.png")).then(
      () => {
        throw new Failure("one that hangs gave a picture");
      },
      () => undefined,
    );
    await nothing(HANGS);
    await over(at);
    say("ok  screens: one that hangs is ended in time, with all it started");

    await phux("relaunch", at);
    await runs(at);
    // It comes back within a second or so, so each of them is looked for and not whether anything runs.
    const had = new Set((await all()).filter(({ args }) => !EDGE.test(args)).map(({ pid }) => pid));
    process.kill(await one(MAKER), "SIGKILL");
    await until(
      async () => !(await all()).some(({ pid }) => had.has(pid)),
      () => "all of it to end",
    );
    say("ok  screens: what has them all is killed, and nothing of them goes on");

    // It is started again by itself, and runs again what it had.
    await runs(at);
    await until(
      async () => (await all()).some(({ args }) => args.endsWith("/app")),
      () => "its program to run again",
    );
    say("ok  screens: it comes back by itself, and what it had runs again");

    server?.kill("SIGKILL");
    await server?.exited;
    await nothing(HANGS);
    say("ok  screens: so it is when the server is killed and does not come back");
  } finally {
    server?.kill("SIGTERM");
    await server?.exited;
    rmSync(home.folder, { recursive: true, force: true });
  }
}
