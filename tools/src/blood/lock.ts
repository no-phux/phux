// One at a time, across processes: a file with the number of the process that holds it. Two that wait
// for one that crashed may both go on, if they look in the same moment.
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";
import { status } from "../lib/output.ts";

/** The process that holds the lock, unless it has ended. */
function holder(file: string): number | undefined {
  let pid: number;
  try {
    pid = Number(readFileSync(file, "utf8"));
  } catch {
    return undefined;
  }
  // It is made before it is written.
  if (pid === 0) return pid;
  try {
    process.kill(pid, 0);
    return pid;
  } catch {
    return undefined;
  }
}

function taken(file: string): boolean {
  try {
    writeFileSync(file, String(process.pid), { flag: "wx" });
    return true;
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "EEXIST") return false;
    throw error;
  }
}

/** Does `act` with the lock. Waits for it, `patience` ms at most, then fails. */
export function withLock<T>(file: string, act: () => T, patience = Infinity): T {
  const end = Date.now() + patience;
  let told = patience !== Infinity;
  while (!taken(file)) {
    const pid = holder(file);
    if (pid === undefined) {
      rmSync(file, { force: true });
      continue;
    }
    if (Date.now() >= end) throw new Failure(`process ${pid} still builds here`);
    if (!told) status("info", `waiting for process ${pid}, which builds in this worktree`);
    told = true;
    Bun.sleepSync(200);
  }
  try {
    return act();
  } finally {
    rmSync(file, { force: true });
  }
}
