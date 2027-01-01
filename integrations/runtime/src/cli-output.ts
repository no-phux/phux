/** Reading what a phux command printed, and saying what is wrong with it. */
import { PhuxError } from "./errors.js";
import {
  parseAgentRecord,
  parseWatchEvent,
  SchemaValidationError,
  type AgentRecord,
  type TagRow,
  type WatchEvent,
} from "./schemas.js";

export function parseJson<T>(
  verb: string,
  executable: string,
  stdout: string,
  args: string[],
  parser: (value: unknown) => T,
): T {
  let value: unknown;
  try {
    value = JSON.parse(stdout);
  } catch (cause) {
    throw new PhuxError("malformed_json", `phux ${verb} returned malformed JSON: ${errorText(cause)}`, {
      argv: [executable, ...args],
      cause,
    });
  }
  try {
    return parser(value);
  } catch (cause) {
    if (cause instanceof SchemaValidationError) {
      throw invalidResponse(verb, executable, args, cause.message, cause);
    }
    throw cause;
  }
}

export function parseAgentConfirmation(
  verb: string,
  executable: string,
  stdout: string,
  args: string[],
): AgentRecord {
  const line = stdout.trim();
  const tab = line.indexOf("\t");
  if (tab < 2 || !/^@\d+$/.test(line.slice(0, tab))) {
    throw invalidResponse(verb, executable, args, "expected @N\\t<record-json> confirmation");
  }
  return parseJson(verb, executable, line.slice(tab + 1), args, parseAgentRecord);
}

export function parseWatchLines(stdout: string, executable: string, args: string[]): WatchEvent[] {
  const lines = stdout.split("\n").filter((line) => line.trim().length > 0);
  return lines.map((line, index) => {
    let value: unknown;
    try {
      value = JSON.parse(line);
    } catch (cause) {
      throw new PhuxError("malformed_json", `phux watch returned malformed JSON on line ${String(index + 1)}: ${errorText(cause)}`, {
        argv: [executable, ...args], cause,
      });
    }
    try {
      return parseWatchEvent(value, `$[${index}] (phux watch --json line)`);
    } catch (cause) {
      if (cause instanceof SchemaValidationError) {
        throw invalidResponse("watch", executable, args, cause.message, cause);
      }
      throw cause;
    }
  });
}

export function parseTagRows(stdout: string, verb: string, executable: string, args: string[]): TagRow[] {
  // A table with a heading; `@N\t<tags>` from an older phux.
  const lines = stdout.trim().split("\n").filter((line) => line !== "" && !/^PANE\b/.test(line));
  if (lines.length === 0) throw invalidResponse(verb, executable, args, "expected at least one pane and its tags");
  return lines.map((line) => {
    const row = /^(@\d+)(?:\s+(.*))?$/.exec(line);
    if (row?.[1] === undefined) throw invalidResponse(verb, executable, args, "expected a pane and its tags");
    return { terminal: row[1], tagsText: row[2] ?? "" };
  });
}

export function invalidResponse(
  verb: string,
  executable: string,
  args: string[],
  detail: string,
  cause?: unknown,
): PhuxError {
  return new PhuxError(
    "invalid_response",
    `phux ${verb} JSON does not match its documented CLI shape: ${detail}`,
    { argv: [executable, ...args], cause },
  );
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
