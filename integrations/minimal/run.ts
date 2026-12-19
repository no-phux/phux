// Process and file helpers every part of phux-minimal shares.

import { mkdirSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export type Result = { ok: boolean; out: string; err: string };

export const say = (line: string) => console.log(line);
export const warn = (line: string) => console.error(`phux-minimal: ${line}`);
export const fail = (line: string): never => {
  throw new Error(line);
};

export function exec(
  argv: string[],
  opts: { stdin?: string; timeoutMs?: number; path?: string } = {},
): Result {
  try {
    const env = opts.path ? { ...process.env, PATH: opts.path } : process.env;
    const child = Bun.spawnSync(argv, {
      stdin: opts.stdin === undefined ? "ignore" : Buffer.from(opts.stdin),
      stdout: "pipe",
      stderr: "pipe",
      timeout: opts.timeoutMs,
      env,
    });
    const err = child.exitedDueToTimeout
      ? `\`${argv.slice(0, 4).join(" ")}\` took longer than ${(opts.timeoutMs ?? 0) / 1000}s and was stopped`
      : child.stderr.toString().trim();
    return { ok: child.exitCode === 0, out: child.stdout.toString(), err };
  } catch (error) {
    return { ok: false, out: "", err: `could not run ${argv[0]}: ${error}` };
  }
}

/** `phux ARGS --json`, parsed; throws with phux's own error otherwise. */
export function phuxJson(args: string[], allowFailure = false): any {
  const r = exec([phuxBin(), ...args, "--json"]);
  if (!r.ok && !allowFailure) fail(r.err || r.out.trim() || `\`phux ${args.join(" ")}\` failed`);
  try {
    return JSON.parse(r.out);
  } catch {
    return fail(r.err || `\`phux ${args.join(" ")} --json\` printed something else`);
  }
}

export const phuxBin = () => process.env.MINIMAL_PHUX_BIN ?? "phux";

export function saveFile(path: string, body: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(`${path}.tmp`, body);
  renameSync(`${path}.tmp`, path);
}

/** `<phux state dir>/minimal`, so each phux profile has its own. */
export const stateDir = () => join(phuxJson(["logs"]).state_dir, "minimal");
