/**
 * Mail into an agent's conversation, through the harness's own API.
 *
 * `phux mail wait` long-polls this host's work store and takes each unread
 * message for this agent once. A harness integration runs a {@link MailInbox}
 * and hands each delivery to its own message API. Nothing here, or anywhere
 * in mail delivery, types into a terminal.
 */
import { existsSync } from "node:fs";
import { PhuxError } from "./errors.js";
import type { ProcessResult, ProcessRunner, RunRequest } from "./runner.js";
import { phuxGate } from "./version-gate.js";

/** Taken mail, framed for the agent by `phux mail wait`. */
export interface MailDelivery {
  /** What the agent reads: sender, thread, body, and how to reply. */
  readonly text: string;
  /** The taken message ids, oldest first. */
  readonly ids: readonly string[];
  /** Whose mail it is. Settle it as that address: this process may no longer be told apart as it. */
  readonly reader?: string;
  /** A leased take must be settled once the receiving host accepts it. */
  readonly receipt?: string;
}

export interface MailCliOptions {
  /** The `phux` to run; defaults to `$PHUX_BIN` in `env`, else `phux`. */
  readonly executable?: string;
  readonly env?: NodeJS.ProcessEnv;
  readonly runner?: ProcessRunner;
}

export interface MailWaitOptions extends MailCliOptions {
  /** How long one wait holds when there is no mail. */
  readonly timeoutSeconds?: number;
  readonly lease?: boolean;
  readonly limit?: number;
}

/** One wait's length: long enough that idle agents cost one process per five minutes. */
export const MAIL_WAIT_SECONDS = 300;
/** Slack past the keeper's own deadline before the subprocess counts as hung. */
const WAIT_SLACK_MS = 15_000;
/** How long a release may take; it is one keeper round trip. */
const RELEASE_TIMEOUT_MS = 15_000;
/** Pause before retrying a failed wait, long enough for a replaced keeper to start. */
export const MAIL_RETRY_DELAY_MS = 250;
/** Upper bound on the delay during a sustained keeper or hub outage. */
const MAIL_RETRY_MAX_MS = 30_000;

/**
 * Run one `phux mail wait --json` and return what it took, or null when
 * its deadline passed with no mail. Aborting `signal` ends the wait; the
 * keeper sees the hang-up and takes nothing. The wait is bound to this
 * process ({@link RunRequest.lifeline}): if the harness dies however
 * abruptly, the wait ends with it instead of taking the next message.
 */
export async function waitForMail(options: MailWaitOptions, signal: AbortSignal): Promise<MailDelivery | null> {
  const seconds = options.timeoutSeconds ?? MAIL_WAIT_SECONDS;
  const args = ["mail", "wait", "--json", "--until-stdin-closes", "--timeout", String(seconds)];
  if (options.lease) args.push("--lease");
  if (options.limit !== undefined) args.push("--limit", String(options.limit));
  const result = await runMail(options, args, { signal, lifeline: true, timeoutMs: seconds * 1000 + WAIT_SLACK_MS });
  const argv = [executableOf(options), ...args];
  if (result.termination !== "completed" || result.exitCode !== 0) throw mailFailed("wait", result, argv);
  const delivery = parseMailWait(result.stdout, argv);
  if (options.lease && delivery !== null && delivery.receipt === undefined) {
    throw new PhuxError("invalid_response", "phux mail wait --lease did not return a receipt", { argv });
  }
  return delivery;
}

/**
 * Return taken mail that never reached the conversation, so the next wait
 * takes it again (`phux mail release`).
 */
export async function releaseMail(options: MailCliOptions, ids: readonly string[], reader?: string): Promise<void> {
  const args = ["mail", "release", "--json", ...speakAs(reader), "--", ...ids];
  const result = await runMail(options, args, { timeoutMs: RELEASE_TIMEOUT_MS });
  if (result.termination !== "completed" || result.exitCode !== 0) {
    throw mailFailed("release", result, [executableOf(options), ...args]);
  }
}

/** Settle a leased delivery, or release by message ID for an older caller. */
export async function settleMail(options: MailCliOptions, delivery: MailDelivery, admitted: boolean): Promise<void> {
  if (delivery.receipt === undefined) {
    if (!admitted) await releaseMail(options, delivery.ids, delivery.reader);
    return;
  }
  const args = ["mail", "settle", "--json", ...speakAs(delivery.reader), ...(admitted ? [] : ["--release"]), delivery.receipt];
  const result = await runMail(options, args, { timeoutMs: RELEASE_TIMEOUT_MS });
  if (result.termination !== "completed" || result.exitCode !== 0) {
    throw mailFailed("settle", result, [executableOf(options), ...args]);
  }
}

function speakAs(reader: string | undefined): string[] {
  return reader === undefined ? [] : ["--as", reader];
}

function executableOf(options: MailCliOptions): string {
  return options.executable ?? (options.env?.PHUX_BIN || "phux");
}

function runMail(
  options: MailCliOptions,
  args: readonly string[],
  extra: Pick<RunRequest, "signal" | "lifeline" | "timeoutMs">,
): Promise<ProcessResult> {
  return (options.runner ?? phuxGate.runner)({
    executable: executableOf(options),
    args,
    ...(options.env === undefined ? {} : { env: options.env }),
    ...extra,
  });
}

/** The delivery in a `phux mail wait --json` document, or null when it took nothing. */
export function parseMailWait(stdout: string, argv: readonly string[] = ["phux", "mail", "wait"]): MailDelivery | null {
  let document: unknown;
  try {
    document = JSON.parse(stdout);
  } catch (cause) {
    throw new PhuxError("malformed_json", "phux mail wait returned malformed JSON", { argv, cause });
  }
  const invalid = (detail: string) =>
    new PhuxError("invalid_response", `phux mail wait returned an invalid document: ${detail}`, { argv });
  if (document === null || typeof document !== "object") throw invalid("not an object");
  const { schema, mail, text, receipt, reader } = document as Record<string, unknown>;
  if (schema !== "phux.coord/v1") throw invalid("schema is not phux.coord/v1");
  if (!Array.isArray(mail)) throw invalid("mail is not an array");
  const ids = mail.map((message: unknown) => {
    const id = (message as { readonly id?: unknown } | null)?.id;
    if (typeof id !== "string") throw invalid("a message has no id");
    return id;
  });
  if (ids.length === 0) return null;
  if (typeof text !== "string") throw invalid("text is missing beside taken mail");
  const taken = { text, ids, ...(typeof reader === "string" ? { reader } : {}) };
  if (receipt === undefined) return taken;
  if (typeof receipt !== "string" || !/^[0-9a-f]{32}$/.test(receipt)) throw invalid("invalid delivery receipt");
  return { ...taken, receipt };
}

function mailFailed(verb: string, result: ProcessResult, argv: readonly string[]): PhuxError {
  const stderr = result.stderr.trim().slice(0, 2048);
  const name = `phux mail ${verb}`;
  if (result.termination === "aborted") return new PhuxError("aborted", `${name} was aborted`, { argv, stderr });
  if (result.termination === "timed_out") {
    return new PhuxError("timeout", `${name} outlived its deadline`, { argv, stderr });
  }
  if (result.termination === "output_limit") {
    return new PhuxError("output_limit", `${name} exceeded its output limit`, { argv, stderr });
  }
  return new PhuxError("command_failed", `${name} failed${stderr === "" ? "" : `: ${stderr}`}`, {
    argv, exitCode: result.exitCode, stderr,
  });
}

export interface MailInboxOptions {
  /** Stop polling when there is no receiving session. */
  readonly canWait?: () => boolean;
  /** Take the next mail, or null at the wait's deadline. */
  readonly wait: (signal: AbortSignal) => Promise<MailDelivery | null>;
  /** Put taken mail in the agent's conversation. */
  readonly deliver: (delivery: MailDelivery, signal: AbortSignal) => Promise<void> | void;
  /** Return mail `deliver` could not inject, so the next wait takes it again. */
  readonly release: (delivery: MailDelivery) => Promise<void>;
  /** Confirm admission without calling the receiving host again on retry. */
  readonly confirm?: (delivery: MailDelivery) => Promise<void>;
  readonly onError?: (error: unknown) => void;
  /** Initial pause before retrying a failed wait or delivery. */
  readonly retryDelayMs?: number;
}

/** Custom message type for mail in a Pi or OMP conversation. */
export const PHUX_MAIL_CUSTOM_TYPE = "phux.mail";

export interface ConversationMailOptions extends Partial<Pick<MailInboxOptions, "wait" | "release" | "confirm" | "onError">> {
  readonly env: NodeJS.ProcessEnv;
}

interface ConversationMailContext {
  readonly sessionManager: {
    getSessionId(): string;
    getSessionFile(): string | undefined;
    getEntries(): readonly { type: string; customType?: string; details?: unknown }[];
  };
}

interface ConversationMailHost<SettledEvent extends string> {
  on(event: "session_start", handler: (event: unknown, ctx: ConversationMailContext) => void): void;
  on(event: SettledEvent, handler: (event: unknown, ctx: ConversationMailContext) => void): void;
  on(event: "session_shutdown", handler: () => void): void;
  sendMessage(
    message: { customType: string; content: string; display: boolean; details: { ids: readonly string[] } },
    options: { triggerTurn: true; deliverAs: "followUp" },
  ): void;
}

/**
 * Admit addressed mail as a follow-up that can start an idle turn. An explicit
 * chat record selects the inbox through the CLI without changing its claim identity.
 */
export function registerConversationMail<SettledEvent extends string>(
  host: ConversationMailHost<SettledEvent>,
  settledEvent: SettledEvent,
  options: ConversationMailOptions,
  executable?: string,
): MailInbox | null {
  const { env } = options;
  const addressed = [env.PHUX_TERMINAL_ID, env.PHUX_AGENT_ADDRESS, env.PHUX_CHAT_RECORD]
    .some((value) => value !== undefined && value.trim() !== "");
  const cli = { env, ...(executable === undefined ? {} : { executable }) };
  let session: ConversationMailContext["sessionManager"] | undefined;
  const inbox = addressed ? new MailInbox({
    // Keep each receipt to one ID so a recovered message can be deduplicated
    // independently of mail that arrived while this session was down.
    wait: options.wait ?? ((signal) => waitForMail({ ...cli, lease: true, limit: 1 }, signal)),
    release: options.release ?? ((delivery) => settleMail(cli, delivery, false)),
    confirm: options.confirm ?? ((delivery) => settleMail(cli, delivery, true)),
    deliver: async (delivery, signal) => {
      const send = () => host.sendMessage(
        { customType: PHUX_MAIL_CUSTOM_TYPE, content: delivery.text, display: true, details: { ids: delivery.ids } },
        { triggerTurn: true, deliverAs: "followUp" },
      );
      if (delivery.receipt === undefined) return send();
      if (session === undefined) throw new Error("missing the receiving mail session");
      await recordConversationMail(session, delivery, send, signal);
    },
    ...(options.onError === undefined ? {} : { onError: options.onError }),
  }) : null;
  const start = (_event: unknown, ctx: ConversationMailContext) => {
    session = ctx?.sessionManager;
    inbox?.start();
  };
  host.on("session_start", start);
  // Re-arm an inbox after the host previously refused delivery.
  host.on(settledEvent, start);
  host.on("session_shutdown", () => inbox?.stop());
  return inbox;
}

async function recordConversationMail(
  session: ConversationMailContext["sessionManager"],
  delivery: MailDelivery,
  send: () => void,
  signal: AbortSignal,
): Promise<void> {
  const sessionId = session.getSessionId();
  const recorded = () => session.getEntries().some((entry) => {
    const ids = (entry.details as { ids?: unknown } | undefined)?.ids;
    return entry.type === "custom_message" && entry.customType === PHUX_MAIL_CUSTOM_TYPE
      && Array.isArray(ids) && delivery.ids.every((id) => ids.includes(id));
  });
  if (!recorded()) send();
  while (!signal.aborted && session.getSessionId() === sessionId) {
    const file = session.getSessionFile();
    if (recorded() && (file === undefined || existsSync(file))) return;
    await pause(MAIL_RETRY_DELAY_MS, signal);
  }
  throw new Error("the receiving session ended before recording phux mail");
}

/**
 * One agent's mail loop: wait, deliver, repeat. Mail that cannot be
 * delivered is released. A failed wait reconnects with capped backoff, even
 * if the agent is idle throughout the outage. Two consecutive delivery
 * refusals stop the loop until the harness starts it again.
 */
export class MailInbox {
  private controller: AbortController | null = null;
  private activeRun: Promise<void> | null = null;

  constructor(private readonly options: MailInboxOptions) {}

  get running(): boolean {
    return this.controller !== null;
  }

  /** Start waiting, unless already waiting. */
  start(): void {
    if (this.controller !== null) return;
    const controller = new AbortController();
    const prior = this.activeRun;
    this.controller = controller;
    const current = this.run(controller, prior).finally(() => {
      if (this.controller === controller) this.controller = null;
      if (this.activeRun === current) this.activeRun = null;
    });
    this.activeRun = current;
  }

  /** Stop waiting. Mail not yet taken stays in the store. */
  stop(): void {
    this.controller?.abort();
    this.controller = null;
  }

  private async run(controller: AbortController, prior: Promise<void> | null): Promise<void> {
    const { signal } = controller;
    if (prior !== null) await prior;
    if (signal.aborted) return;
    const retryDelay = this.options.retryDelayMs ?? MAIL_RETRY_DELAY_MS;
    let reconnectDelay = retryDelay;
    let refused = false;
    while (!signal.aborted && (this.options.canWait?.() ?? true)) {
      let delivery: MailDelivery | null;
      try {
        delivery = await this.options.wait(signal);
        reconnectDelay = retryDelay;
      } catch (error) {
        if (signal.aborted) return;
        this.options.onError?.(error);
        await pause(reconnectDelay, signal);
        reconnectDelay = Math.min(reconnectDelay * 2, MAIL_RETRY_MAX_MS);
        continue;
      }
      try {
        if (delivery !== null) await this.deliver(delivery, signal);
        refused = false;
      } catch (error) {
        if (signal.aborted) return;
        this.options.onError?.(error);
        if (refused) return;
        refused = true;
        await pause(retryDelay, signal);
        continue;
      }
      if (delivery?.receipt !== undefined) await this.confirm(delivery, retryDelay, signal);
    }
  }

  /**
   * Inject, or hand the mail back and report the refusal, so a harness
   * that keeps refusing mail stops the loop instead of spinning on it. A
   * failed release leaves the mail unread in the store.
   */
  private async deliver(delivery: MailDelivery, signal: AbortSignal): Promise<void> {
    try {
      if (signal.aborted) throw new Error("the receiving mail session stopped");
      await this.options.deliver(delivery, signal);
    } catch (error) {
      try {
        await this.options.release(delivery);
      } catch (releaseError) {
        this.options.onError?.(error);
        throw releaseError;
      }
      throw error;
    }
  }

  private async confirm(delivery: MailDelivery, delay: number, signal: AbortSignal): Promise<void> {
    while (true) {
      try {
        await this.options.confirm?.(delivery);
        return;
      } catch (error) {
        if (signal.aborted) return;
        this.options.onError?.(error);
      }
      await pause(delay, signal);
      if (signal.aborted) return;
      delay = Math.min(delay * 2, MAIL_RETRY_MAX_MS);
    }
  }
}

function pause(ms: number, signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(done, ms);
    signal.addEventListener("abort", done, { once: true });
    function done(): void {
      clearTimeout(timer);
      signal.removeEventListener("abort", done);
      resolve();
    }
  });
}
