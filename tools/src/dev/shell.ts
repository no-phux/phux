// Child processes the way a shell script runs them: resolved on the current
// PATH, a missing program is exit 127 rather than a throw, and the caller
// decides what a non-zero exit means. The contributor-setup commands run on
// scoped fixture PATHs in their tests, so every lookup goes through PATH.
import { openSync, closeSync } from "node:fs";

export interface Ran {
  readonly code: number;
  readonly stdout: string;
  readonly stderr: string;
  /** Whether it was ended at its `timeout`. */
  readonly late?: boolean;
}

export interface ShellOptions {
  /** In ms; none without it. */
  timeout?: number | undefined;
  cwd?: string | undefined;
  env?: Record<string, string | undefined> | undefined;
}

// Bun's children otherwise see the environment as it was at startup;
// commands here export variables (RUSTUP_AUTO_INSTALL) for their children.
function spawnOptions(options: ShellOptions): {
  cwd?: string;
  env: Record<string, string | undefined>;
} {
  return {
    ...(options.cwd === undefined ? {} : { cwd: options.cwd }),
    env: options.env ?? { ...process.env },
  };
}

function pathOf(options: ShellOptions): string {
  return (options.env ?? process.env)["PATH"] ?? "";
}

/** `command -v NAME`: the program's path on PATH, or undefined. */
export function which(name: string, options: ShellOptions = {}): string | undefined {
  return Bun.which(name, { PATH: pathOf(options) }) ?? undefined;
}

/** Run `argv`, capturing both streams; 127 when the program is not on PATH. */
export function sh(argv: readonly string[], options: ShellOptions = {}): Ran {
  const program = argv[0] ?? "";
  if (!program.includes("/") && which(program, options) === undefined) {
    return { code: 127, stdout: "", stderr: `${program}: command not found\n` };
  }
  try {
    const result = Bun.spawnSync([...argv], {
      ...spawnOptions(options),
      ...(options.timeout === undefined ? {} : { timeout: options.timeout }),
      stdout: "pipe",
      stderr: "pipe",
    });
    return {
      late: result.exitedDueToTimeout === true,
      code: result.exitCode ?? 1,
      stdout: result.stdout.toString(),
      stderr: result.stderr.toString(),
    };
  } catch (error) {
    return { code: 127, stdout: "", stderr: `${String(error)}\n` };
  }
}

/** `$(argv 2>/dev/null)` with trailing newlines trimmed, or "" when it fails. */
export function output(argv: readonly string[], options: ShellOptions = {}): string {
  const ran = sh(argv, options);
  return ran.code === 0 ? ran.stdout.replace(/\n+$/, "") : "";
}

/** Run `argv` with the caller's stdio; 127 when the program is not on PATH. */
export function attached(argv: readonly string[], options: ShellOptions = {}): number {
  const program = argv[0] ?? "";
  if (!program.includes("/") && which(program, options) === undefined) {
    process.stderr.write(`${program}: command not found\n`);
    return 127;
  }
  const result = Bun.spawnSync([...argv], {
    ...spawnOptions(options),
    stdio: ["inherit", "inherit", "inherit"],
  });
  return result.exitCode ?? 1;
}

/** Run `argv` with its stdout and stderr both written to `log` (`>log 2>&1`). */
export function logged(argv: readonly string[], log: string, options: ShellOptions = {}): number {
  const fd = openSync(log, "w");
  try {
    const result = Bun.spawnSync([...argv], {
      ...spawnOptions(options),
      stdin: "ignore",
      stdout: fd,
      stderr: fd,
    });
    return result.exitCode ?? 1;
  } catch {
    return 127;
  } finally {
    closeSync(fd);
  }
}

/** The process environment with `changes` applied; an undefined value unsets. */
export function withEnv(
  changes: Record<string, string | undefined>,
): Record<string, string | undefined> {
  const env: Record<string, string | undefined> = { ...process.env };
  for (const [name, value] of Object.entries(changes)) {
    if (value === undefined) delete env[name];
    else env[name] = value;
  }
  return env;
}
