// Upgrades a server from one build of the channel to a later one, and that one nine times to itself, all under
// load. What runs in it goes on, and what is typed meanwhile arrives.
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { oldPhux } from "../dev/old-phux.ts";
import { Failure } from "../lib/command.ts";
import { list, table } from "../lib/value.ts";
import { Home, run, until } from "./packed.ts";
import { runsFrom } from "./runs-from.ts";
import { Stays } from "./stays.ts";

const TIMES = 10;
/** What the socket of each server is called. It decides which one phux starts. */
const SOCKETS: Readonly<Record<string, string>> = { "1.x": "phux.sock", "2.0": "phux2.sock" };
const COUNTS = "i=0; while :; do i=$((i+1)); echo $i; sleep 0.005; done";
const NOISE = "while :; do seq 1 3000; done";

/**
 * Lines that phux said it took, and those where it met the end of the server. Of the second kind one may be there
 * all the same, when only the answer was lost.
 */
interface Typed {
  took: string[];
  failed: string[];
}

/** Types numbers, each as a program of its own, until it is told to stop. */
async function types(home: Home, target: string, stop: { now: boolean }): Promise<Typed> {
  const took: string[] = [];
  const failed: string[] = [];
  for (let line = 1; !stop.now; line += 1) {
    const text = String(line);
    try {
      await run([home.phux, "send-keys", target, text, "Enter"], home.env);
      took.push(text);
    } catch (error) {
      if (!(error instanceof Failure)) throw error;
      failed.push(text);
    }
  }
  return { took, failed };
}

/**
 * Puts a build where `phux update` does. On a Mac the server runs from an app beside it, of which the one of before
 * is kept, so whoever has a 1.x server there still has its program.
 */
export function place(home: Home, build: string, name: string): void {
  mkdirSync(dirname(home.phux), { recursive: true });
  copyFileSync(build, `${home.phux}.next`);
  renameSync(`${home.phux}.next`, home.phux);
  if (process.platform !== "darwin") return;
  const versions = join(home.folder, APPS);
  const app = join(versions, name, APP);
  // A release has the app beside it, with a signature of its own.
  const signed = join(dirname(build), "phux Server.app");
  if (existsSync(signed)) {
    cpSync(signed, join(versions, name, "phux Server.app"), { recursive: true });
  } else {
    mkdirSync(dirname(app), { recursive: true });
    copyFileSync(build, app);
  }
  symlinkSync(name, join(versions, "next"));
  renameSync(join(versions, "next"), join(versions, "Current"));
}

/** Where a Mac has the app of each release, and the program in it. */
const APPS = "Library/Application Support/sh.phux/Server/Versions";
const APP = "phux Server.app/Contents/MacOS/phux";
/** Where `phux update` keeps the program that it replaced, but on a Mac, which has the app of before. */
const BACKUP = "bin/.phux-update-backup/phux";

/** What a server of the newest build there is to run. */
export function installed(home: Home): string {
  return process.platform === "darwin" ? join(home.folder, APPS, "Current", APP) : home.phux;
}

/** What the servers and the programs that they tried have said. Nobody can look there once the folder is gone. */
export async function tells(home: Home): Promise<void> {
  const logs = [...new Bun.Glob("**/*.log").scanSync({ cwd: home.folder, dot: true })].sort();
  if (logs.length === 0) console.error(`no log in ${home.folder}`);
  for (const log of logs) {
    const lines = readFileSync(join(home.folder, log), "utf8").trimEnd().split("\n");
    console.error(`== ${log}, its last lines\n${lines.slice(-60).join("\n")}`);
  }
  const doctor = await run([home.phux, "doctor"], home.env).catch(String);
  console.error(`== phux doctor\n${doctor}`);
}

function sameLines(what: string, got: readonly string[], wanted: readonly string[]): void {
  const at = wanted.findIndex((line, n) => got[n] !== line);
  if (at < 0 && got.length === wanted.length) return;
  const n = at < 0 ? wanted.length : at;
  const near = (lines: readonly string[]) => lines.slice(Math.max(0, n - 2), n + 3).join(" ");
  throw new Failure(`${what}, line ${String(n + 1)}: got ${near(got)}, not ${near(wanted)}`);
}

/**
 * Upgrades the 2.0 server of an installation, as `phux update` does once the new program is in its place. The 1.x
 * server beside it, of the last release that had one, goes on with the program it has, and the new one still leads
 * to it.
 */
export async function allCheck(
  older: string,
  newer: string,
  say: (line: string) => void,
): Promise<void> {
  const last = oldPhux();
  const home = new Home(mkdtempSync(join(tmpdir(), "ba.")));
  const folder = join(home.folder, "run/phux");
  const at = (socket: string) => ({ ...home.env, PHUX_SOCKET: join(folder, socket) });
  const usual = { ...home.env };
  delete usual["PHUX_SOCKET"];
  const servers = Object.entries(SOCKETS);
  // A first start of 2.0 imports the 1.x session names. Give each live cat its own target.
  const session = (line: string) => (line === "1.x" ? "work-one" : "work");
  // Of another installation, and somebody typed `phux server` for it.
  const strange = join(home.folder, "run/phux-other/phux2.sock");
  const there = { ...home.env, PHUX_SOCKET: strange };
  const asks = async (env: Record<string, string>) =>
    table(JSON.parse(await run([home.phux, "status", "--json"], env).catch(() => "{}")));
  // Of the server itself: `status` reads that of a 1.x one from a file that all of them write.
  const version = async (env: Record<string, string>) =>
    table(JSON.parse(await run([home.phux, "whoami", "--json"], env).catch(() => "{}")))[
      "server_version"
    ];
  try {
    mkdirSync(folder, { recursive: true, mode: 0o700 });
    mkdirSync(dirname(strange), { mode: 0o700 });
    mkdirSync(join(home.folder, "other"));
    copyFileSync(older, join(home.folder, "other/phux"));
    const path = `${join(home.folder, "other")}:/usr/bin:/bin`;
    await run(["/bin/sh", "-c", "phux server >/dev/null 2>&1 &"], { ...there, PATH: path });
    home.configure();
    for (const [line, socket] of servers) {
      if (line === "1.x") place(home, last, "last");
      else place(home, older, "older");
      await run([home.phux, "new", "--json", "-s", session(line), "--", "/bin/cat"], at(socket));
    }
    await until(
      async () => (await asks(there))["pid"] !== undefined,
      () => "the server of another installation",
    );
    const before = [(await asks(there))["pid"], await version(there)];
    const oldBefore = [(await asks(at("phux.sock")))["pid"], await version(at("phux.sock"))];
    place(home, newer, "newer");
    const named = (await run([home.phux, "--version"], usual)).trim().split(" ").at(-1) ?? "";
    // Until it is upgraded, the server of before serves the new program.
    const asked = [home.phux, "ask", "--json", "--id", "go", session("2.0"), "Go on?"];
    const answer = table(JSON.parse(await run(asked, at(SOCKETS["2.0"] ?? ""))));
    if (answer["event"] !== "asked") throw new Failure(`phux ask: ${JSON.stringify(answer)}`);
    const said = table(JSON.parse(await run([home.phux, "upgrade", "--all", "--json"], usual)));
    const results = list(said["servers"]).map(table);
    const other = results.find((one) => one["socket"] === strange);
    const after = [(await asks(there))["pid"], await version(there)];
    if (
      other?.["result"] !== "other_installation" ||
      after[1] === undefined ||
      JSON.stringify(before) !== JSON.stringify(after)
    ) {
      throw new Failure(`another installation's server: ${JSON.stringify([other, before, after])}`);
    }
    const old = SOCKETS["1.x"] ?? "";
    const left = results.find((one) => String(one["socket"]).endsWith(`/${old}`));
    const oldAfter = [(await asks(at(old)))["pid"], await version(at(old))];
    if (
      left?.["result"] !== "left_alone" ||
      JSON.stringify(oldBefore) !== JSON.stringify(oldAfter)
    ) {
      throw new Failure(`the 1.x server: ${JSON.stringify([left, oldBefore, oldAfter])}`);
    }
    for (const [line, socket] of servers) {
      let serves = "";
      await until(
        async () => {
          serves = String(await version(at(socket)));
          return line === "1.x" || serves.split(" ").at(-1) === named;
        },
        () => `${named} on ${line}, where ${serves} serves: ${JSON.stringify(said)}`,
      );
      if (line !== "1.x") await runsFrom((await asks(at(socket)))["pid"], installed(home));
      const target = session(line);
      await run([home.phux, "send-keys", target, "goes on", "Enter"], at(socket));
      await until(
        async () =>
          (await run([home.phux, "snapshot", target], at(socket))).includes("goes on\ngoes on"),
        () => `the program of the ${line} server`,
      );
    }
    say("ok  all: the 2.0 server goes on with the new program, the 1.x one with its own");
  } catch (error) {
    await tells(home);
    throw error;
  } finally {
    for (const env of [...servers.map(([, socket]) => at(socket)), there]) {
      await run([home.phux, "server", "stop", "--yes"], env).catch(() => "");
    }
    rmSync(home.folder, { recursive: true, force: true });
  }
}

export async function upgradesCheck(
  older: string,
  newer: string,
  say: (line: string) => void,
): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bu.")), SOCKETS["2.0"]);
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const status = async () => table(JSON.parse(await phux("status", "--json")));
  let stays: Stays | undefined;
  try {
    mkdirSync(join(home.folder, "run"), { mode: 0o700 });
    place(home, older, "older");
    home.configure("history-bytes = 67108864\n");
    const heard = join(home.folder, "heard");
    const starts = (name: string, script: string) =>
      phux("new", "--json", "-s", name, "--", "/bin/sh", "-c", script);
    await starts("counts", COUNTS);
    await starts("listens", `stty -echo; echo ready; exec cat > ${heard}`);
    stays = await Stays.start(phux);
    for (const n of [1, 2, 3]) await starts(`noise${String(n)}`, NOISE);
    await until(
      async () => (await phux("snapshot", "listens")).includes("ready"),
      () => "who listens",
    );
    const stop = { now: false };
    const typing = types(home, "listens", stop);
    // It is waited for below; until then its failure is not lost, only late.
    typing.catch(() => undefined);
    const count = async () =>
      (await phux("snapshot", "--scrollback", "counts"))
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => /^\d+$/.test(line));
    const before = (await count()).length;
    const pid = (await status())["pid"];
    try {
      for (let n = 1; n <= TIMES; n += 1) {
        place(home, newer, `newer-${String(n)}`);
        const named = (await phux("--version")).trim().split(" ").at(-1) ?? "";
        await phux("upgrade", "--json");
        const now = await status();
        if (now["pid"] !== pid) throw new Failure(`another server: ${String(now["pid"])}`);
        if (!String(now["server_version"]).includes(named)) {
          throw new Failure(
            `${String(now["server_version"])} serves after upgrade ${String(n)}, not ${named}`,
          );
        }
        await runsFrom(pid, installed(home));
        await stays.answers(`upgrade-${String(n)}`);
        await Bun.sleep(300);
      }
    } finally {
      stop.now = true;
    }
    const { took, failed } = await typing;
    if (took.length < TIMES) throw new Failure(`only ${String(took.length)} lines typed`);
    const got = () => readFileSync(heard, "utf8").trimEnd().split("\n");
    const doubtful = new Set(failed);
    const sure = () => got().filter((text) => !doubtful.has(text));
    await until(
      () => sure().length >= took.length,
      () => `${String(took.length)} lines that were typed; ${String(got().length)} came`,
    );
    sameLines("typed", sure(), took);
    say(
      `ok  2.0: ${String(took.length)} lines typed over ${String(TIMES)} upgrades, each there once, and ${String(failed.length)} unanswered`,
    );
    const counted = await count();
    if (counted.length <= before || before === 0) {
      throw new Failure(`the count went from ${String(before)} to ${String(counted.length)}`);
    }
    sameLines(
      "counted",
      counted,
      counted.map((_, n) => String(n + 1)),
    );
    say(`ok  2.0: a program that counts reached ${String(counted.length)} without a gap`);
    say(
      `ok  2.0: process ${String(stays.pid)}, which ignores the hangup, heard every upgrade's word`,
    );
    await phux("server", "stop", "--yes");
    await stays.ends();
    say("ok  2.0: it is gone once the server was stopped");
  } catch (error) {
    await tells(home);
    throw error;
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    stays?.kill();
    rmSync(home.folder, { recursive: true, force: true });
  }
}

/**
 * A newer phux that says yes when it is tried, and then can't take over: a file is where it keeps its edge. Everything
 * goes on in the one before, which says why. Then the newer one as it is, and that one again at the next start.
 */
export async function backCheck(
  older: string,
  newer: string,
  say: (line: string) => void,
): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bb.")), SOCKETS["2.0"]);
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const status = async () => table(JSON.parse(await phux("status", "--json")));
  const label = async (program: string) => {
    const said = await run([program, "--version"], home.env);
    return said.trim().split(" ").at(-1) ?? "";
  };
  const serves = async (pid: unknown, build: string) => {
    const now = await status();
    if (now["pid"] !== pid || !String(now["server_version"]).includes(build))
      throw new Failure(`not ${build} in process ${String(pid)}: ${JSON.stringify(now)}`);
  };
  const started = (pid: unknown) => run(["ps", "-ww", "-o", "args=", "-p", String(pid)], home.env);
  const panes = ["one", "two", "three"];
  const answer = async (word: string) => {
    for (const pane of panes) await phux("send-keys", pane, word, "Enter");
    for (const pane of panes) {
      await until(
        async () => (await phux("snapshot", pane)).includes(`${pane} heard ${word}`),
        () => `${pane} to hear ${word}`,
      );
    }
    await stays?.answers(word);
  };
  let stays: Stays | undefined;
  try {
    mkdirSync(join(home.folder, "run"), { mode: 0o700 });
    mkdirSync(dirname(join(home.folder, BACKUP)), { recursive: true });
    place(home, older, "older");
    home.configure();
    for (const pane of panes) {
      const hears = `while read -r word; do echo "${pane} heard $word"; done`;
      await phux("new", "--json", "-s", pane, "--", "/bin/sh", "-c", hears);
    }
    stays = await Stays.start(phux);
    await answer("first");
    const pid = (await status())["pid"];

    if (process.platform !== "darwin") copyFileSync(older, join(home.folder, BACKUP));
    // On a Mac an update that never ran lies there as well.
    else place(home, older, "never");
    place(home, newer, "newer");
    const program =
      process.platform === "darwin" ? join(home.folder, APPS, "newer", APP) : home.phux;
    // As a browser marks what it loads down. phux itself does not, and the other check has it without.
    if (process.platform === "darwin") {
      const mark = ["com.apple.quarantine", "0081;00000000;Safari;"];
      for (const file of [program, home.phux])
        await run(["/usr/bin/xattr", "-w", ...mark, file], home.env);
    }
    const { ino, size, mtimeNs } = statSync(program, { bigint: true });
    const state = join(home.folder, ".local/state");
    const [store] = [...new Bun.Glob("**/v2.sqlite3").scanSync({ cwd: state, dot: true })];
    if (store === undefined) throw new Failure(`no store in ${state}`);
    const taken = join(state, dirname(store), `builds/${[ino, size, mtimeNs].join("-")}`);
    mkdirSync(dirname(taken), { recursive: true });
    writeFileSync(taken, "");
    const said = await phux("upgrade", "--json").catch(String);
    say(`the upgrade that was made to fail said: ${said.trim()}`);
    if (!said.includes('"went_back"') || said.includes("its log says why"))
      throw new Failure("it does not say that it went back, and why");
    await serves(pid, await label(older));
    await answer("second");
    // The one that ran, and not the other that lies there.
    const before = process.platform === "darwin" ? join(APPS, "older", APP) : BACKUP;
    await runsFrom(pid, join(home.folder, before));
    say("ok  back: the one before goes on with every pane, and the person reads why");

    rmSync(taken);
    const named = await label(newer);
    await phux("upgrade", "--json");
    await serves(pid, named);
    await runsFrom(pid, installed(home));
    await answer("third");
    say("ok  back: the next upgrade takes over");

    await phux("server", "stop", "--yes");
    await stays.ends();
    await phux("new", "--json", "-s", "anew", "--", "/bin/cat");
    const anew = (await status())["pid"];
    await serves(anew, named);
    await runsFrom(anew, installed(home));
    const begun = await started(anew);
    if (process.platform === "darwin" && !begun.includes("/Versions/Current/"))
      throw new Failure(`the server of the next start is not that of the app: ${begun}`);
    say("ok  back: the next start has the new one too");
  } catch (error) {
    await tells(home);
    throw error;
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    stays?.kill();
    rmSync(home.folder, { recursive: true, force: true });
  }
}
