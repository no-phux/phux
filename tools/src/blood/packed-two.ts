// Installs a packed archive of the `blood` channel into a HOME of its own and lives on its 2.0 server:
// `phux` starts it, it takes what is typed, a second build takes over from it, and it comes back when it is killed.
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { killedCheck } from "./killed.ts";
import { deviceCheck } from "./packed-device.ts";
import { Attach, Home, run, until } from "./packed.ts";

/** The server is a 2.0 one because its socket is called so (crates/phux-config-core). */
const SOCKET = "phux2.sock";
/** How a build names itself: the channel and the start of the commit. No commit starts so. */
const named = (commit: string): Buffer => Buffer.from(`+blood.${commit.slice(0, 7)}`);
const SECOND = named("2".repeat(40));

/** Puts another build in the place of the installed one, as `phux update` does: this one by another name. */
async function second(home: Home, commit: string): Promise<void> {
  const program = readFileSync(home.phux);
  let at = program.indexOf(named(commit));
  if (at < 0) throw new Failure(`phux does not know that it is ${commit}`);
  for (; at >= 0; at = program.indexOf(named(commit), at + 1)) SECOND.copy(program, at);
  const next = `${home.phux}.next`;
  writeFileSync(next, program, { mode: 0o755 });
  // A Mac runs nothing whose bytes are not those that were signed.
  if (process.platform === "darwin") {
    await run(["codesign", "--force", "--sign", "-", next], { PATH: "/usr/bin:/bin" });
  }
  renameSync(next, home.phux);
}

/** Whoever does not name a 2.0 server gets a 1.x one, and nothing of the other. */
async function ordinary(folder: string, say: (line: string) => void): Promise<void> {
  const home = new Home(folder);
  delete home.env["PHUX_SOCKET"];
  const socket = join(home.folder, "run/phux/phux.sock");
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
    const two = files.filter((name) => /phux2|\.two(\/|$)/.test(name));
    if (two.length > 0) throw new Failure(`${what} left something of 2.0: ${two.join(", ")}`);
    say(`ok  ${what}: no 2.0 server`);
  }
}

export async function packedTwoCheck(archive: string, say: (line: string) => void): Promise<void> {
  const commit = /phux-blood\.([0-9a-f]{40})-/.exec(archive)?.[1] ?? "";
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
    await phux("new", "--json", "-s", "work", "--", "/bin/sh", "-c", "echo pid $$; exec cat");
    await shows("work", "pid ");
    const before = await phux("snapshot", "work");
    say("ok  2.0: phux new");
    await second(home, commit);
    await phux("upgrade", "--json");
    const serves = String(table(JSON.parse(await phux("status", "--json")))["server_version"]);
    if (!serves.includes(SECOND.toString()))
      throw new Failure(`${serves} serves, not the second build`);
    await phux("send-keys", "work", "after", "Enter");
    await shows("work", "after\nafter");
    if (!(await phux("snapshot", "work")).startsWith(before.trimEnd())) {
      throw new Failure("the program did not go on");
    }
    say("ok  2.0: a second build takes over, and the program goes on");
    await deviceCheck(home.phux, say);
    await killedCheck(home.phux, 3, say);
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    rmSync(home.folder, { recursive: true, force: true });
  }
}
