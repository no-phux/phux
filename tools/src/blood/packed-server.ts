// Installs a packed archive of any channel into a HOME of its own and lives on its 2.0 server:
// `phux` starts it, it takes what is typed, a second build takes over from it, and it comes back when it is killed.
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { name, replace } from "../release/build-name.ts";
import { killedCheck } from "./killed.ts";
import { deviceCheck } from "./packed-device.ts";
import { webCheck } from "./packed-web.ts";
import { isInBlood } from "./carried.ts";
import { Attach, Home, run, until } from "./packed.ts";
import { sidesCheck } from "./sides.ts";

/** The server is a 2.0 one because its socket is called so (crates/phux-config-core). */
const SOCKET = "phux2.sock";
/** No commit is called so. */
const SECOND = "2".repeat(40);

/** The channel and commit of an archive. A numbered release has no commit in it, and its second build is of next. */
export function buildOf(archive: string): { channel: string; commit: string } {
  const [, channel = "next", commit = ""] =
    /phux-(next|blood)\.([0-9a-f]{40})-/.exec(archive) ?? [];
  return { channel, commit };
}

/** Puts another build in the place of the installed one, as `phux update` does: this one by another name. */
function second(home: Home, channel: string, commit: string): void {
  const program = readFileSync(home.phux);
  if (!program.includes(commit)) throw new Failure(`phux does not know that it is ${commit}`);
  name(program, channel, SECOND, []);
  replace(home.phux, program);
}

/** Whoever names no server gets a 2.0 one, and nothing of 1.x. */
async function ordinary(folder: string, say: (line: string) => void): Promise<void> {
  const home = new Home(folder);
  delete home.env["PHUX_SOCKET"];
  const socket = join(home.folder, "run/phux", SOCKET);
  const ways: [string, () => Promise<unknown>][] = [
    [
      "phux",
      async () => {
        const one = new Attach(home, [], {}, home.phux);
        try {
          await one.shown();
          await one.detach();
        } finally {
          await one.close();
        }
      },
    ],
    // As the app starts it.
    ["phux server --ensure", () => run([home.phux, "server", "--ensure"], home.env)],
    ["phux new", () => run([home.phux, "new", "--json", "-s", "usual"], home.env)],
  ];
  const stop = () => run([home.phux, "server", "stop", "--yes"], home.env);
  for (const [what, start] of ways) {
    try {
      await start();
      if (!existsSync(socket)) throw new Failure(`${what} started no server at ${socket}`);
    } catch (error) {
      await stop().catch(() => "");
      throw error;
    }
    await stop();
    const files = readdirSync(home.folder, { recursive: true, encoding: "utf8" });
    const one = files.filter((name) => /phux\.sock|v1\.sqlite3/.test(name));
    if (one.length > 0) throw new Failure(`${what} left something of 1.x: ${one.join(", ")}`);
    say(`ok  ${what}: a 2.0 server`);
  }
}

export async function packedServerCheck(
  archive: string,
  say: (line: string) => void,
): Promise<void> {
  const { channel, commit } = buildOf(archive);
  const home = new Home(mkdtempSync(join(tmpdir(), "b2.")), SOCKET);
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const shows = (target: string, text: string) =>
    until(
      async () => (await phux("snapshot", target)).includes(text),
      () => `${text} in ${target}`,
    );
  try {
    await home.install(resolve(archive));
    home.configure();
    await ordinary(home.folder, say);
    const first = new Attach(home, [], {}, home.phux);
    try {
      await first.shown();
      say("ok  2.0: `phux` starts the server and shows a session");
      first.type("echo typed\r");
      await until(
        () => first.output.includes("typed"),
        () => `what was typed:\n${first.output}`,
      );
      await first.detach();
      say("ok  2.0: what is typed arrives, and the terminal is given back");
    } finally {
      await first.close();
    }
    await webCheck(home, say);
    await phux("new", "--json", "-s", "work", "--", "/bin/sh", "-c", "echo pid $$; exec cat");
    await shows("work", "pid ");
    const before = await phux("snapshot", "work");
    say("ok  2.0: phux new");
    second(home, channel, commit);
    await phux("upgrade", "--json");
    const serves = String(table(JSON.parse(await phux("status", "--json")))["server_version"]);
    if (!serves.includes(`+${channel}.${SECOND.slice(0, 7)}`))
      throw new Failure(`${serves} serves, not the second build`);
    await phux("send-keys", "work", "after", "Enter");
    await shows("work", "after\nafter");
    if (!(await phux("snapshot", "work")).startsWith(before.trimEnd())) {
      throw new Failure("the program did not go on");
    }
    say("ok  2.0: a second build takes over, and the program goes on");
    await deviceCheck(home.phux, say);
    await killedCheck(home.phux, 3, say);
    // Only the phux in Blood has an edge.
    if (isInBlood(readFileSync(home.phux))) await sidesCheck(home.phux, say);
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    rmSync(home.folder, { recursive: true, force: true });
  }
}
