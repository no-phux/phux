// Upgrades a 2.0 server from one build of the channel to another and back, ten times under load. What runs
// in it goes on, and what is typed meanwhile arrives.
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { Home, run, until } from "./packed.ts";

const TIMES = 10;
const COUNTS = "i=0; while :; do i=$((i+1)); echo $i; sleep 0.005; done";
const NOISE = "while :; do seq 1 3000; done";

/** `phux` as the archive has it. */
async function unpacked(archive: string, to: string): Promise<string> {
  mkdirSync(to);
  await run(["tar", "-xzf", resolve(archive), "-C", to, "--strip-components=1"], {
    PATH: "/usr/bin:/bin",
  });
  return join(to, "phux");
}

/** Lines that phux said it took, and how many it said it did not: a command may meet the end of the server. */
interface Typed {
  took: string[];
  failed: number;
}

/** Types numbers, each as a program of its own, until it is told to stop. */
async function types(home: Home, target: string, stop: { now: boolean }): Promise<Typed> {
  const took: string[] = [];
  let failed = 0;
  for (let line = 1; !stop.now; line += 1) {
    const text = String(line);
    try {
      await run([home.phux, "send-keys", target, text, "Enter"], home.env);
      took.push(text);
    } catch (error) {
      if (!(error instanceof Failure)) throw error;
      failed += 1;
    }
  }
  return { took, failed };
}

function sameLines(what: string, got: readonly string[], wanted: readonly string[]): void {
  const at = wanted.findIndex((line, n) => got[n] !== line);
  if (at < 0 && got.length === wanted.length) return;
  const n = at < 0 ? wanted.length : at;
  const near = (lines: readonly string[]) => lines.slice(Math.max(0, n - 2), n + 3).join(" ");
  throw new Failure(`${what}, line ${String(n + 1)}: got ${near(got)}, not ${near(wanted)}`);
}

export async function upgradesCheck(
  archives: readonly [string, string],
  say: (line: string) => void,
): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bu.")), "phux2.sock");
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const status = async () => table(JSON.parse(await phux("status", "--json")));
  try {
    mkdirSync(join(home.folder, "run"), { mode: 0o700 });
    mkdirSync(join(home.folder, "bin"));
    const [older, newer] = await Promise.all(
      archives.map((archive, n) => unpacked(archive, join(home.folder, `build${String(n)}`))),
    );
    if (older === undefined || newer === undefined) throw new Failure("two archives are needed");
    const place = (build: string) => {
      copyFileSync(build, `${home.phux}.next`);
      renameSync(`${home.phux}.next`, home.phux);
    };
    place(older);
    home.configure("history-bytes = 67108864\n");
    const heard = join(home.folder, "heard");
    const starts = (name: string, script: string) =>
      phux("new", "--json", "-s", name, "--", "/bin/sh", "-c", script);
    await starts("counts", COUNTS);
    await starts("listens", `stty -echo; echo ready; exec cat > ${heard}`);
    for (const n of [1, 2, 3]) await starts(`noise${String(n)}`, NOISE);
    await until(
      async () => (await phux("snapshot", "listens")).includes("ready"),
      () => "who listens",
    );
    const stop = { now: false };
    const typing = types(home, "listens", stop);
    // It is waited for below; until then its failure is not lost, only late.
    typing.catch(() => undefined);
    const pid = (await status())["pid"];
    try {
      for (let n = 1; n <= TIMES; n += 1) {
        const build = n % 2 === 1 ? newer : older;
        place(build);
        const named = (await phux("--version")).trim().split(" ").at(-1) ?? "";
        await phux("upgrade", "--json");
        const now = await status();
        if (now["pid"] !== pid) throw new Failure(`another server: ${String(now["pid"])}`);
        if (!String(now["server_version"]).includes(named)) {
          throw new Failure(
            `${String(now["server_version"])} serves after upgrade ${String(n)}, not ${named}`,
          );
        }
        await Bun.sleep(300);
      }
    } finally {
      stop.now = true;
    }
    const { took, failed } = await typing;
    const got = () => readFileSync(heard, "utf8").trimEnd().split("\n");
    await until(
      () => got().length >= took.length,
      () => `${String(took.length)} lines that were typed; ${String(got().length)} came`,
    );
    sameLines("typed", got(), took);
    say(
      `ok  ${String(took.length)} lines typed over ${String(TIMES)} upgrades, each there once, and none of ${String(failed)} refused`,
    );
    const counted = (await phux("snapshot", "--scrollback", "counts"))
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => /^\d+$/.test(line));
    sameLines(
      "counted",
      counted,
      counted.map((_, n) => String(n + 1)),
    );
    say(`ok  a program that counts reached ${String(counted.length)} without a gap`);
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    rmSync(home.folder, { recursive: true, force: true });
  }
}
