// Human diagnostics only; machine documents and child output bypass this module.
// Nothing here may touch `process.stderr`: in Bun that leaves a pipe non-blocking for
// whoever shares it, and a later nextest dies with "error writing to output".
import fs from "node:fs";
import { isatty } from "node:tty";

const STYLES = { error: 31, warn: 33, ok: 32, info: 36 } as const;
export type Level = keyof typeof STYLES;

function colorEnabled(): boolean {
  const env = process.env;
  if (env["NO_COLOR"] || env["TERM"] === "dumb") return false;
  if (!["", "0"].includes(env["CLICOLOR_FORCE"] ?? "")) return true;
  return env["CLICOLOR"] !== "0" && isatty(2);
}

/** One line for a person, on stderr. */
export function say(line: string): void {
  fs.writeSync(2, `${line}\n`);
}

export function status(level: Level, message: string): void {
  const label = colorEnabled()
    ? `\x1b[1mphux\x1b[0m: \x1b[${STYLES[level]}m${level}\x1b[0m:`
    : `phux: ${level}:`;
  say(`${label} ${message}`);
}

export function hint(message: string): void {
  for (const line of message.split(/\r?\n/)) {
    say(`  hint: ${line.trimStart()}`);
  }
}
