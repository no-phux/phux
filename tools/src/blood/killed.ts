// Kills a 2.0 server that has 20 panes at any moment, and looks at what the next `phux` finds: the same
// sessions, tabs, names and places, a prompt in the folder of each shell, and no program of before.
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { Attach, Home, run, until } from "./packed.ts";

const SHELLS = 16;
const BUSY = 4;

/** Whether it runs. In a container that collects nobody, one that has ended keeps its number. */
function isThere(pid: number): boolean {
  try {
    process.kill(pid, 0);
    if (process.platform !== "linux") return true;
    const stat = readFileSync(`/proc/${String(pid)}/stat`, "utf8");
    return !/^ [ZX]/.test(stat.slice(stat.lastIndexOf(")") + 1));
  } catch {
    return false;
  }
}

export async function killedCheck(
  program: string,
  rounds: number,
  say: (line: string) => void,
): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bk.")), "phux2.sock");
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const json = async (...args: string[]) => table(JSON.parse(await phux(...args, "--json")));
  const spawned = async (...args: string[]) => (await phux("spawn", ...args)).trim();
  try {
    for (const name of ["run", "bin"]) mkdirSync(join(home.folder, name), { mode: 0o700 });
    copyFileSync(program, home.phux);
    home.configure();
    const shells: { at: string; folder: string }[] = [];
    for (const name of ["one", "two"]) await phux("new", "--json", "-s", name);
    for (let n = 0; n < SHELLS; n += 1) {
      const made = join(home.folder, `folder ${String(n)}`);
      mkdirSync(made);
      // A shell that is started again knows it by its real name, which on a Mac is another.
      const folder = realpathSync(made);
      const last = shells.at(-1)?.at;
      const place =
        n % 2 === 0 || last === undefined
          ? ["--session", n % 4 === 0 ? "one" : "two"]
          : ["--target", last, "--split", "vertical"];
      const at = await spawned(...place);
      shells.push({ at, folder });
      await phux("rename", at, `name ${String(n)}`);
      await phux("send-keys", at, `cd '${folder}'`, "Enter");
    }
    const busy = `echo $$ >> '${join(home.folder, "busy")}'; while :; do seq 1 3000; done`;
    for (let n = 0; n < BUSY; n += 1)
      await spawned("--session", "two", "--", "/bin/sh", "-c", busy);
    const pids = () =>
      readFileSync(join(home.folder, "busy"), "utf8").trim().split("\n").map(Number);
    await until(
      () => existsSync(join(home.folder, "busy")) && pids().length === BUSY,
      () => "the busy programs",
    );
    const prompts = async () => {
      for (const { at, folder } of shells) {
        await phux("send-keys", at, 'clear; echo is$((1+1)) in "$PWD."', "Enter");
        let screen = "";
        await until(
          async () => {
            screen = await phux("snapshot", at);
            return screen.replaceAll("\n", "").includes(`is2 in ${folder}.`);
          },
          () => `a prompt of ${at} in ${folder}; it shows ${JSON.stringify(screen)}`,
        );
      }
    };
    await prompts();
    // The folder a shell is in is written down now and then.
    await Bun.sleep(1500);
    const tree = async () => {
      const all = await json("ls");
      const keep = ["id", "at", "name", "session", "place", "creator", "flavor"];
      const only = (row: unknown) =>
        Object.fromEntries(Object.entries(table(row)).filter(([key]) => keep.includes(key)));
      const blocks = (all["blocks"] as unknown[]).map(only);
      const sessions = (all["sessions"] as unknown[]).map((row) => {
        const { name, key, windows, members } = table(row) as Record<string, unknown>;
        return { name, key, windows, members };
      });
      const text = JSON.stringify({ blocks, sessions }, undefined, 1);
      const counted = /"count (\d+)"/.exec(text)?.[1] ?? "";
      return {
        all,
        counted: Number(counted),
        same: text.replace(/"count \d+"/, '"count"'),
      };
    };
    const counts = shells[0]?.at ?? "";
    let [count, kept] = [1, 0];
    await phux("rename", counts, "count 0");
    const before = await tree();
    for (let round = 1; round <= rounds; round += 1) {
      const pid = Number((await json("status"))["pid"]);
      if (!(pid > 1)) throw new Failure(`the server does not say its number: ${String(pid)}`);
      const programs = pids();
      // Something is being written when it dies.
      const stop = { now: false };
      const writes = (async () => {
        for (; !stop.now; count += 1) {
          await phux("rename", counts, `count ${String(count)}`);
          kept = count;
        }
      })().catch(() => undefined);
      await Bun.sleep(Math.random() * 300);
      process.kill(pid, "SIGKILL");
      stop.now = true;
      await writes;
      await until(
        () => ![pid, ...programs].some(isThere),
        () => `the end of ${String(pid)} and of its programs`,
      );
      const began = performance.now();
      const attach = new Attach(home, ["attach", "one"], {}, home.phux);
      try {
        await attach.shown();
        say(
          `round ${String(round)}: a picture after ${String(Math.round(performance.now() - began))} ms`,
        );
        await attach.detach();
      } finally {
        await attach.close();
      }
      const after = await tree();
      if (after.same !== before.same) {
        throw new Failure(`round ${String(round)}: it was ${before.same}\nand is ${after.same}`);
      }
      // What phux said was done is there. One more may be, whose answer was lost.
      if (after.counted < kept || after.counted > count) {
        throw new Failure(`the name is ${String(after.counted)}, and ${String(kept)} was kept`);
      }
      const states = (after.all["blocks"] as unknown[]).map((row) => {
        const { at, flavor, state } = table(row) as Record<string, unknown>;
        return `${String(at)} ${String(flavor)} ${String(state)}`;
      });
      const wrong = states.filter((row) => /shell (?!running)/.test(row));
      if (wrong.length > 0) throw new Failure(`round ${String(round)}: ${wrong.join(", ")}`);
      await prompts();
    }
    if (kept === 0) throw new Failure("nothing was being written when it died");
    say(`ok  ${String(rounds)} times: the same tree, and a prompt in each folder`);
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    rmSync(home.folder, { recursive: true, force: true });
  }
}
