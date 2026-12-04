// The Hex iOS Shortcut bridge: forward a dictated transcript to one dedicated
// OpenCode pane. `bun integrations/hex-ios/serve.ts` is the entrypoint users
// run; the logic lives here so tools-check types, lints and tests it.
import { timingSafeEqual } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { Socket } from "node:net";
import { isAbsolute } from "node:path";
import { parseArgs } from "node:util";
import { isTable } from "../lib/value.ts";

export const MAX_BODY = 32 * 1024;
export const MAX_PROMPT = 4096; // phux agent prompt's text limit
export const PROMPT_PREFIX = "Voice request: ";
export const QUEUED = "Queued for the phux chief.";
export const UNAVAILABLE = "The phux chief is unavailable. Nothing was sent.";
export const BUSY = "The phux chief is busy or waiting for input. Nothing was sent.";
export const REFUSED = "The phux chief refused the prompt. Nothing was queued.";
export const UNKNOWN = "Delivery unknown. Check the chief before sending again.";
const SOCKET_TIMEOUT_MS = 5000;

/** What one phux invocation did. */
export interface Completed {
  code: number;
  stdout: string;
  stderr: string;
}

/** The program could not start (Python's OSError). */
export class SpawnFailed extends Error {}
/** The program outlived its timeout (Python's TimeoutExpired). */
export class TimedOut extends Error {}

/** Run argv with a timeout; throws SpawnFailed or TimedOut. The seam tests replace. */
export type Runner = (argv: readonly string[], timeoutMs: number) => Completed;

export const runPhux: Runner = (argv, timeoutMs) => {
  let result;
  try {
    result = Bun.spawnSync([...argv], { stdout: "pipe", stderr: "pipe", timeout: timeoutMs });
  } catch (error) {
    throw new SpawnFailed(String(error));
  }
  if (result.exitedDueToTimeout) throw new TimedOut(argv[0]);
  return {
    code: result.exitCode ?? 1,
    stdout: result.stdout.toString(),
    stderr: result.stderr.toString(),
  };
};

function field(value: unknown, key: string): unknown {
  if (!isTable(value) || !(key in value)) throw new TypeError(`missing ${key}`);
  return value[key];
}

/** BUSY or UNAVAILABLE, or undefined when the chief can take a prompt. */
export function readiness(
  run: Runner,
  phux: readonly string[],
  target: string,
): string | undefined {
  try {
    const reply = run([...phux, "agent", "show", "--json", target], 5000);
    if (reply.code !== 0) return UNAVAILABLE;
    const agents = field(JSON.parse(reply.stdout), "agents");
    if (!Array.isArray(agents) || agents.length !== 1) return UNAVAILABLE;
    const state = field(agents[0], "state");
    return state === "idle" || state === "done" ? undefined : BUSY;
  } catch {
    return UNAVAILABLE;
  }
}

function failureMessage(stderr: string): string {
  const error = field(JSON.parse(stderr), "error");
  const code = field(error, "code");
  if (code === "no_agent_record" || code === "no_such_target") return UNAVAILABLE;
  const recovery = isTable(error) ? error["recovery"] : undefined;
  if (isTable(recovery) && recovery["effect_certainty"] === "not_applied") return REFUSED;
  return UNKNOWN;
}

/** Send one guarded prompt; never retried, since a repeat could double the work. */
export function submit(
  run: Runner,
  phux: readonly string[],
  paneKey: string,
  text: string,
): string {
  const target = `^${paneKey}`;
  const reason = readiness(run, phux, target);
  if (reason !== undefined) return reason;
  let reply: Completed;
  try {
    reply = run(
      [
        ...phux,
        "agent",
        "prompt",
        "--json",
        "--expect-kind",
        "opencode",
        "--",
        target,
        PROMPT_PREFIX + text,
      ],
      10_000,
    );
  } catch (error) {
    return error instanceof SpawnFailed ? UNAVAILABLE : UNKNOWN;
  }
  try {
    if (reply.code === 0) {
      return field(JSON.parse(reply.stdout), "delivery") === "acked" ? QUEUED : UNKNOWN;
    }
    return failureMessage(reply.stderr);
  } catch {
    return UNKNOWN;
  }
}

class BadRequest extends Error {}

// Python's str.split() whitespace: what a dictation's line breaks and tabs become.
const WHITESPACE =
  // oxlint-disable-next-line no-control-regex -- \x1c-\x1f are separators to Python
  /[\t\n\v\f\r\x1c-\x1f \x85\xa0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+/gu;
// oxlint-disable-next-line no-control-regex -- matching controls is the point
const CONTROL = /[\x00-\x1f\x7f-\x9f]/u;

/** Every value of one header, in arrival order. */
function headerValues(request: IncomingMessage, name: string): string[] {
  const values: string[] = [];
  for (let index = 0; index + 1 < request.rawHeaders.length; index += 2) {
    if (request.rawHeaders[index]?.toLowerCase() === name) {
      values.push(request.rawHeaders[index + 1] ?? "");
    }
  }
  return values;
}

/** The fixed Content-Length of a JSON request, or BadRequest. */
function declaredLength(request: IncomingMessage): number {
  const lengths = headerValues(request, "content-length");
  if (headerValues(request, "transfer-encoding").length > 0 || lengths.length !== 1) {
    throw new BadRequest("Expected a fixed-length JSON request.");
  }
  const raw = (lengths[0] ?? "").trim();
  if (!/^[+-]?\d+$/u.test(raw)) throw new BadRequest("bad Content-Length");
  const length = Number(raw);
  if (!(length > 0 && length <= MAX_BODY)) {
    throw new BadRequest("The request is empty or too large.");
  }
  const type = (headerValues(request, "content-type")[0] ?? "text/plain")
    .split(";")[0]
    ?.trim()
    .toLowerCase();
  if (type !== "application/json") throw new BadRequest("Expected JSON from Shortcuts.");
  return length;
}

/** The body, or BadRequest when the peer stalls for the socket timeout or stops short. */
function readBody(request: IncomingMessage, length: number): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = [];
    let received = 0;
    const timer = setTimeout(() => reject(new BadRequest("timed out")), SOCKET_TIMEOUT_MS);
    const restart = (): void => {
      timer.refresh();
    };
    request.on("data", (chunk: Buffer) => {
      restart();
      chunks.push(chunk);
      received += chunk.length;
    });
    request.on("end", () => {
      clearTimeout(timer);
      if (received !== length) reject(new BadRequest("Incomplete request."));
      else resolve(Buffer.concat(chunks));
    });
    request.on("error", () => {
      clearTimeout(timer);
      reject(new BadRequest("Incomplete request."));
    });
  });
}

/** The transcript as one line of prompt text, or BadRequest. */
export function transcript(body: Uint8Array): string {
  let payload: unknown;
  try {
    payload = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(body));
  } catch {
    throw new BadRequest("not JSON");
  }
  const raw = isTable(payload) ? payload["text"] : undefined;
  if (typeof raw !== "string") throw new BadRequest("Expected a text transcript.");
  // Prompt is one paste plus Enter. Keep dictation line breaks and tabs
  // from turning into terminal keystrokes, and reject other controls.
  const text = raw.split(WHITESPACE).filter(Boolean).join(" ");
  if (CONTROL.test(text)) throw new BadRequest("The transcript contains control characters.");
  if (!text.isWellFormed()) throw new BadRequest("The transcript is not Unicode text.");
  if (Buffer.byteLength(PROMPT_PREFIX + text) > MAX_PROMPT) {
    throw new BadRequest("The transcript exceeds the prompt limit.");
  }
  return text;
}

function respond(response: ServerResponse, status: number, message: string): void {
  const body = Buffer.from(message);
  response.writeHead(status, {
    "Content-Type": "text/plain; charset=utf-8",
    "Cache-Control": "no-store",
    "Content-Length": String(body.length),
    // One request per connection, as an HTTP/1.0 server answers.
    Connection: "close",
  });
  response.end(body);
}

function authorized(header: string, expected: Buffer): boolean {
  const given = Buffer.from(header, "latin1");
  return given.length === expected.length && timingSafeEqual(given, expected);
}

/**
 * The bridge's HTTP server, not yet listening. `authorization` is the whole
 * expected header ("Bearer <token>"); `send` delivers one transcript. Nothing
 * is logged: the transcript, token and request data stay out of service logs.
 */
export function bridge(authorization: string, send: (text: string) => string): Server {
  const expected = Buffer.from(authorization, "latin1");
  const handle = async (request: IncomingMessage, response: ServerResponse): Promise<void> => {
    if (request.method !== "POST") {
      respond(response, 501, `Unsupported method (${JSON.stringify(request.method)})`);
      return;
    }
    if (request.url !== "/") {
      respond(response, 404, "No such route.");
      return;
    }
    if (!authorized(headerValues(request, "authorization")[0] ?? "", expected)) {
      respond(response, 401, "The phone is not authorized.");
      return;
    }
    let text: string;
    try {
      text = transcript(await readBody(request, declaredLength(request)));
    } catch {
      respond(response, 400, "Invalid or oversized transcript. Nothing was sent.");
      return;
    }
    if (!text) {
      respond(response, 200, "No transcript. Nothing was sent.");
      return;
    }
    // Shortcuts can display delivery outcomes as plain text, without treating a
    // refused or ambiguous phux receipt as a failed HTTP connection.
    respond(response, 200, send(text));
  };
  const server = createServer((request, response) => {
    // The request line and headers arrived; readBody times the body itself.
    request.socket.setTimeout(0);
    handle(request, response).catch(() => response.destroy());
  });
  // A peer that stalls before its headers loses the connection.
  server.on("connection", (socket: Socket) => {
    socket.setTimeout(SOCKET_TIMEOUT_MS, () => socket.destroy());
  });
  return server;
}

const USAGE =
  "usage: bun integrations/hex-ios/serve.ts [-h] --phux PHUX [--socket SOCKET] [--port PORT]\n" +
  "                                         --pane-key PANE_KEY --token-file TOKEN_FILE";
const HELP = `${USAGE}

Forward a Hex Shortcut's transcript to one dedicated OpenCode pane.

options:
  -h, --help             show this help message and exit
  --phux PHUX            Absolute path to phux
  --socket SOCKET        Optional explicit local phux socket
  --port PORT            (default 18468)
  --pane-key PANE_KEY    Full stable key of the OpenCode pane
  --token-file TOKEN_FILE
                         Private bearer token file`;

class ArgumentError extends Error {}

export interface Settings {
  phux: string[];
  port: number;
  paneKey: string;
  token: string;
}

/** Parse and validate the command line; throws ArgumentError. */
export function settings(argv: string[]): Settings | "help" {
  let values;
  try {
    ({ values } = parseArgs({
      args: argv,
      options: {
        help: { type: "boolean", short: "h" },
        phux: { type: "string" },
        socket: { type: "string" },
        port: { type: "string", default: "18468" },
        "pane-key": { type: "string" },
        "token-file": { type: "string" },
      },
    }));
  } catch (error) {
    throw new ArgumentError(error instanceof Error ? error.message : String(error));
  }
  if (values.help) return "help";
  const missing = ["--phux", "--pane-key", "--token-file"].filter(
    (flag) => values[flag.slice(2) as "phux" | "pane-key" | "token-file"] === undefined,
  );
  if (missing.length > 0) {
    throw new ArgumentError(`the following arguments are required: ${missing.join(", ")}`);
  }
  const { phux, socket, port, "pane-key": paneKey, "token-file": tokenFile } = values;
  if (!/^[+-]?\d+$/u.test(port.trim())) {
    throw new ArgumentError(`argument --port: invalid int value: '${port}'`);
  }
  if (phux === undefined || !isAbsolute(phux)) throw new ArgumentError("--phux must be absolute");
  if (paneKey === undefined || !/^[a-z2-7]{26}$/u.test(paneKey)) {
    throw new ArgumentError("--pane-key must be a full phux resource key");
  }
  const token = readFileSync(tokenFile ?? "", "latin1").replace(
    /^[ \t\n\r\v\f]+|[ \t\n\r\v\f]+$/gu,
    "",
  );
  if (!/^[A-Za-z0-9_-]{32,}$/u.test(token)) {
    throw new ArgumentError("expected a URL-safe token of at least 32 characters");
  }
  return {
    phux: socket === undefined ? [phux] : [phux, "--socket", socket],
    port: Number(port),
    paneKey,
    token,
  };
}

/** The entrypoint: listen on loopback until killed. Returns an exit code only on failure. */
export function main(argv: string[]): number | undefined {
  let parsed;
  try {
    parsed = settings(argv);
  } catch (error) {
    if (error instanceof ArgumentError) {
      console.error(`${USAGE}\nserve.ts: error: ${error.message}`);
      return 2;
    }
    console.error(`serve.ts: ${error instanceof Error ? error.message : String(error)}`);
    return 1;
  }
  if (parsed === "help") {
    console.log(HELP);
    return 0;
  }
  const { phux, paneKey, port, token } = parsed;
  bridge(`Bearer ${token}`, (text) => submit(runPhux, phux, paneKey, text)).listen(
    port,
    "127.0.0.1",
  );
  return undefined;
}
