// Whether a server starts while the system writes the crash report of the one before it, which keeps its locks until then.
//
// The report has to take longer than a server waits for one that runs. CI lets `sleep 8` read it.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Missed } from "./rig.ts";
import { place, Tried } from "./stopped.ts";

/** What a server waits for one that runs. */
const WAITS = 3000;

/** What a command says to people, and whether it went well. */
async function says(
  phux: string,
  at: ReturnType<typeof place>,
  ...args: string[]
): Promise<[boolean, string]> {
  const ran = Bun.spawn([phux, ...args], {
    env: at.env,
    cwd: at.folder,
    stdin: "ignore",
    stdout: "ignore",
    stderr: "pipe",
    timeout: 20_000,
  });
  const text = await ran.stderr.text();
  return [(await ran.exited) === 0, text];
}

function holds(text: string, ...words: readonly string[]): void {
  for (const one of words) if (!text.includes(one)) throw new Missed(`"${one}" in: ${text}`);
}

export async function reported(phux: string): Promise<number> {
  const at = place(mkdtempSync(join(tmpdir(), "pr-")));
  const first = Tried.start(phux, at);
  let next: Tried | undefined;
  try {
    if (!(await first.answers()) || (await first.makes(["before"])).length !== 1)
      throw new Missed("the first server");
    const who = `process ${String(first.pid)}`;
    const [isSecond, refused] = await says(phux, at, "server");
    if (isSecond) throw new Missed("a second server to be refused");
    holds(refused, "already", who);

    const fell = performance.now();
    const gone = first.falls().then(() => performance.now() - fell);
    next = Tried.start(phux, at, undefined, "pipe");
    const [, asked] = await says(phux, at, "ls");
    const took = await gone;
    if (took < WAITS + 1000)
      throw new Missed(
        `a crash report that takes its time, not ${took.toFixed(0)} ms: see kernel.core_pattern`,
      );
    holds(asked, "has just ended", who);
    if (!(await next.answers())) throw new Missed("the next server to start");
    holds((await next.phuxSays("ls", "-q")) ?? "", "before");
    await next.kill();
    holds(await next.said(), "waiting for the phux server before this one", who);
    console.log(
      `a crash report took ${took.toFixed(0)} ms: the next server waited, and had all that was there`,
    );
  } finally {
    await first.kill();
    await next?.kill();
  }
  rmSync(at.folder, { recursive: true });
  return 0;
}
