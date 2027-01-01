// Which file a server really runs. Its version does not tell: two builds may have the same.
import { readlinkSync, realpathSync, statSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { run } from "./packed.ts";

/** Fails unless process `pid` runs the file that is at `program` now, and not one that was there before. */
export async function runsFrom(pid: unknown, program: string): Promise<void> {
  const id = String(pid);
  if (process.platform === "darwin") {
    const argv = ["/usr/sbin/lsof", "-a", "-w", "-n", "-P", "-p", id, "-d", "txt", "-Fn"];
    const files = (await run(argv, { PATH: "/usr/bin:/bin" })).split("\n");
    if (files.includes(`n${realpathSync(program)}`)) return;
    const apps = files.filter((line) => line.endsWith("/phux"));
    throw new Failure(`process ${id} runs ${apps.join(" ")}, not ${realpathSync(program)}`);
  }
  const [runs, lies] = [`/proc/${id}/exe`, program].map((path) => statSync(path));
  if (runs?.ino === lies?.ino && runs?.dev === lies?.dev) return;
  throw new Failure(`process ${id} runs ${readlinkSync(`/proc/${id}/exe`)}, not ${program}`);
}
