// A program in a pane that ignores the hangup. Only the same process, which still hears what is typed, says that no
// server told it to go: one that ends and starts again has another number.
import { Failure } from "../lib/command.ts";
import { until } from "./packed.ts";

type Phux = (...args: string[]) => Promise<string>;
const SESSION = "stays";
/** At the end of its terminal it goes on too. */
const SCRIPT = `trap '' HUP; echo "stays $$"; while :; do if read -r word; then echo "$$ heard $word"; else sleep 1; fi; done`;

/** Whether the process is there. */
function lives(pid: number): boolean {
  try {
    return process.kill(pid, 0);
  } catch {
    return false;
  }
}

export class Stays {
  private constructor(
    private readonly phux: Phux,
    readonly pid: number,
  ) {}

  static async start(phux: Phux): Promise<Stays> {
    await phux("new", "--json", "-s", SESSION, "--", "/bin/sh", "-c", SCRIPT);
    let pid = 0;
    await until(
      async () => {
        pid = Number(/^stays (\d+)$/m.exec(await phux("snapshot", SESSION))?.[1] ?? 0);
        return pid > 1;
      },
      () => "the program that ignores the hangup",
    );
    return new Stays(phux, pid);
  }

  /** Fails unless it is the same process, in its pane. */
  async answers(word: string): Promise<void> {
    if (!lives(this.pid)) throw new Failure(`${word}: process ${String(this.pid)} is gone`);
    await this.phux("send-keys", SESSION, word, "Enter");
    await until(
      async () =>
        (await this.phux("snapshot", SESSION)).includes(`${String(this.pid)} heard ${word}`),
      () => `process ${String(this.pid)} to hear ${word}`,
    );
  }

  /** Once its server was stopped, nothing of it may be left. */
  async ends(): Promise<void> {
    await until(
      () => !lives(this.pid),
      () => `the end of process ${String(this.pid)}, whose server was stopped`,
    );
  }

  /** For when a check failed. */
  kill(): void {
    if (lives(this.pid)) process.kill(this.pid, "SIGKILL");
  }
}
