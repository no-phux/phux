import { type FreshSession, isAgentSessionUnsupported, PhuxCli } from "../../runtime/src/adapter.js";
import { PhuxError } from "../../runtime/src/errors.js";
import type { AgentEventType, AgentPane } from "../../runtime/src/schemas.js";
import type { Ask } from "./events.js";
import { lifecycleRecord, type OpenCodeLifecycleAdapter, type OpenCodeLifecycleState } from "./lifecycle.js";

const PROVIDER = "opencode";
const REPORTS = Symbol.for("phux.opencode.reports");
const LEAVES_WITHIN_MS = 1_000;
/** OpenCode loads a plugin again well within this. */
const LOADED_AGAIN_WITHIN_MS = 10_000;
/** Where the one that reports for this TUI now is found, also by a copy of this module. */
const here = globalThis as { [REPORTS]?: { settled(): Promise<void> } };
const FIRST_WAIT_MS = 500;
const MOST_WAIT_MS = 30_000;
/** The record that says what a session does. */
const EVENT = { working: "prompt", idle: "stop" } as const satisfies Record<OpenCodeLifecycleState, AgentEventType>;
/** phux or its server is older than such a session, or can't take this one. */
const NO_OFFERS: readonly string[] = ["usage_error", "unsupported_server", "record_invalid"];

export interface ActivePaneOptions {
  readonly cli?: OpenCodeLifecycleAdapter;
  /** The pane this TUI runs in. */
  readonly target: string;
  readonly onError?: (error: unknown) => void;
  /** Waits before the next try after a failure. Tests set it. */
  readonly wait?: (ms: number) => Promise<void>;
  /** How long an unloaded one keeps its session. Tests set it. */
  readonly loadedAgainWithinMs?: number;
}

/** A session on the screen, or the next one at the first screen, with what begins it. */
interface Shown {
  readonly id: string;
  readonly fresh?: FreshSession;
}

/** What OpenCode asks on the screen, and how an answer from phux gets there. */
export interface PaneAsk extends Pick<Ask, "id" | "data"> {
  readonly answer?: (text: string) => Promise<void>;
}

interface Asking extends PaneAsk {
  readonly over: AbortController;
  /** phux has asked it, and this ends with the answer. */
  waits?: Promise<void>;
}

/** What a session did. An `ask` has what it asks. */
interface Happened {
  readonly type: AgentEventType;
  readonly asking?: Asking;
}

/** What phux has of this pane, as far as this TUI knows. */
interface Had {
  /** The block of the session, and which session that is. */
  session?: Shown & { readonly block: string };
  /** The session that the pane's agent record names. */
  named?: string;
}

/**
 * Keeps phux told which session this TUI shows.
 *
 * What a pane shows is a state and not an event: a client talks with that very
 * session. So a call that fails is not left at that. phux is asked what it
 * has, which may be from a TUI that was killed here, and is told until it has
 * what is on the screen. Sessions that were shown meanwhile are passed over.
 *
 * At the first screen that is the session that a chat may begin. The pane is
 * nobody's then, and what is told of the session is only what it begins with.
 * Once it is on the screen it stays the same block, so a chat goes on in it.
 */
export class ActivePane {
  private readonly cli: OpenCodeLifecycleAdapter;
  private readonly onError: (error: unknown) => void;
  private readonly wait: (ms: number) => Promise<void>;
  private shown: Shown | undefined;
  private state: OpenCodeLifecycleState | undefined;
  /** What the session on the screen did and phux was not told yet. */
  private events: Happened[] = [];
  private asking: Asking | undefined;
  /** The last question that was over before phux had an answer, until phux has taken it back. */
  private takenBack: Promise<void> | undefined;
  /** Unknown until phux was asked, and after a call that failed. */
  private had: Had | undefined;
  /** The one before it in this TUI, which may still be telling. */
  private before = here[REPORTS];
  private hasSessions = true;
  private hasOffers = true;
  private failures = 0;
  private isTelling = false;
  private isDisposed = false;
  private work: Promise<void> = Promise.resolve();
  private wake = (): void => {};

  constructor(private readonly options: ActivePaneOptions) {
    this.cli = options.cli ?? new PhuxCli();
    this.onError = options.onError ?? (() => {});
    this.wait = options.wait ?? ((ms) => new Promise((resolve) => { setTimeout(resolve, ms).unref(); }));
    here[REPORTS] = this;
  }

  show(sessionID: string | undefined, state: OpenCodeLifecycleState = "idle"): void {
    if (sessionID !== this.shown?.id || this.shown?.fresh !== undefined) {
      this.turnsTo(sessionID === undefined ? undefined : { id: sessionID });
    }
    if (sessionID !== undefined && this.state !== state) {
      this.state = state;
      this.events.push({ type: EVENT[state] });
    }
    this.start();
  }

  /** The first screen is there. The first message begins this session, or nobody can say which. */
  offer(fresh: FreshSession | undefined): void {
    this.turnsTo(fresh === undefined ? undefined : { id: fresh.id, fresh });
    this.start();
  }

  private turnsTo(shown: Shown | undefined): void {
    this.shown = shown;
    this.state = undefined;
    this.events = [];
    this.asksNoMore();
  }

  /** What this session asks now, or that it asks nothing, however that came. */
  asks(sessionID: string, ask: PaneAsk | undefined): void {
    if (sessionID !== this.shown?.id || ask?.id === this.asking?.id) return;
    this.asksNoMore();
    if (ask !== undefined) this.asking = { ...ask, over: new AbortController() };
    this.events.push(this.now());
    this.start();
  }

  private asksNoMore(): void {
    this.asking?.over.abort();
    this.takenBack = this.asking?.waits ?? this.takenBack;
    this.asking = undefined;
  }

  private now(): Happened {
    const { asking } = this;
    return asking === undefined ? { type: EVENT[this.state ?? "idle"] } : { type: "ask", asking };
  }

  /** This TUI ends. A phux that hangs holds that up for a moment only. */
  async dispose(): Promise<void> {
    if (here[REPORTS] === this) delete here[REPORTS];
    this.isDisposed = true;
    this.show(undefined);
    let timer: ReturnType<typeof setTimeout>;
    await Promise.race([this.settled(), new Promise<void>((resolve) => { timer = setTimeout(resolve, LEAVES_WITHIN_MS); })]);
    clearTimeout(timer!);
  }

  /**
   * The plugin is unloaded and the TUI goes on, as when OpenCode's service
   * starts again. The session stays for the next one that is loaded, so
   * nobody who shows it notices. When none comes the pane is nobody's.
   */
  unload(): void {
    this.isDisposed = true;
    this.asksNoMore();
    setTimeout(() => {
      if (here[REPORTS] === this) void this.dispose();
    }, this.options.loadedAgainWithinMs ?? LOADED_AGAIN_WITHIN_MS).unref();
  }

  /** All that phux could be told so far. */
  async settled(): Promise<void> {
    await this.work;
    await this.takenBack;
  }

  private start(): void {
    this.wake();
    if (this.isTelling) return;
    this.isTelling = true;
    this.work = this.tell();
  }

  private async tell(): Promise<void> {
    for (let next = this.next(); next !== undefined; next = this.next()) {
      try {
        await next();
        this.failures = 0;
      } catch (error) {
        await this.failed(error);
        // Another one may have the pane from here on.
        if (this.isDisposed) break;
      }
    }
    this.isTelling = false;
  }

  private async failed(error: unknown): Promise<void> {
    this.had = undefined;
    // Why it fails is said once, not at every try.
    if (this.failures === 0) this.onError(error);
    const ms = Math.min(FIRST_WAIT_MS * 2 ** this.failures, MOST_WAIT_MS);
    this.failures += 1;
    if (!this.isDisposed) await Promise.race([this.wait(ms), new Promise<void>((resolve) => { this.wake = resolve; })]);
    this.wake = () => {};
  }

  /** The one thing to do now, which brings phux nearer to what is on the screen. */
  private next(): (() => Promise<void>) | undefined {
    const { had, shown } = this;
    if (had === undefined) return () => this.look();
    const { session } = had;
    if (session !== undefined && !isSame(session, shown)) return () => this.close(had, session.block);
    if (shown?.fresh !== undefined && session === undefined && this.hasOffers) return () => this.open(had, shown);
    if (shown === undefined || shown.fresh !== undefined) {
      return had.named === undefined ? undefined : () => this.unname(had);
    }
    if (session === undefined && this.hasSessions) return () => this.open(had, shown);
    if (had.named !== shown.id) return () => this.name(had, shown.id);
    const [event] = this.events;
    if (event === undefined) return undefined;
    return () => this.emit(event, session?.block);
  }

  private async look(): Promise<void> {
    await this.before?.settled();
    this.before = undefined;
    const pane = await this.pane();
    const its = pane?.agent_session;
    const named = pane === undefined ? undefined : namedSession(pane);
    this.had = {
      ...(its?.provider === PROVIDER && { session: { block: its.resource, id: its.native_id ?? "" } }),
      ...(named !== undefined && { named }),
    };
  }

  private async pane(): Promise<AgentPane | undefined> {
    return (await this.cli.agentShow({ target: this.options.target })).agents[0];
  }

  private async open(had: Had, shown: Shown): Promise<void> {
    const { id, fresh } = shown;
    const of = fresh === undefined ? { nativeId: id } : { fresh };
    try {
      const opened = await this.cli.agentSessionOpen?.(this.options.target, { provider: PROVIDER, ...of });
      if (opened === undefined) this.hasSessions = this.hasOffers = false;
      else had.session = { block: opened.resource, ...shown };
    } catch (error) {
      if (fresh !== undefined && NO_OFFERS.includes(codeOf(error))) this.hasOffers = false;
      else if (isAgentSessionUnsupported(error)) this.hasSessions = this.hasOffers = false;
      else throw error;
    }
    // One that was opened again knows nothing of what the last one was told.
    if (this.shown?.id === id && this.state !== undefined && this.events.length === 0) this.events.push(this.now());
  }

  private async close(had: Had, block: string): Promise<void> {
    try {
      await this.cli.agentSessionClose?.(block);
    } catch (error) {
      if (!isGone(error)) throw error;
    }
    delete had.session;
  }

  private async name(had: Had, id: string): Promise<void> {
    await this.cli.agentSet(this.options.target, lifecycleRecord(`${PROVIDER}:${id}`));
    had.named = id;
  }

  /** The pane is nobody's, unless somebody else has named it since. */
  private async unname(had: Had): Promise<void> {
    const pane = await this.pane();
    if (pane !== undefined && namedSession(pane) !== undefined) {
      await this.cli.agentClear(pane.terminal, { agentKind: PROVIDER });
    }
    delete had.named;
  }

  private async emit({ type, asking }: Happened, block: string | undefined): Promise<void> {
    const of = this.events;
    if (block !== undefined) await this.cli.agentEmit?.(block, type, asking === undefined ? {} : { data: asking.data });
    // Those of another session are others by now.
    if (of === this.events) this.events.shift();
    if (block !== undefined && asking?.over.signal.aborted === false) asking.waits ??= this.waits(asking);
  }

  /**
   * phux shows what an agent asks in its own dialog, and takes no answer to it.
   * So what can be answered from there is asked once more, by this TUI.
   */
  private async waits(asking: Asking): Promise<void> {
    const { id, data, answer, over: { signal } } = asking;
    if (answer === undefined || this.cli.askAndWait === undefined) return;
    const suggestions = data.suggestions as readonly string[] | undefined;
    try {
      const text = await this.cli.askAndWait(this.options.target, String(data.question), {
        id, signal, ...(suggestions !== undefined && { suggestions }),
      });
      if (!signal.aborted) await answer(text);
    } catch (error) {
      if (signal.aborted) return;
      this.onError(error);
      // OpenCode still asks it. phux says that again, and leads the person there.
      this.events.push({ type: "ask", asking });
      this.start();
    }
  }
}

/** What phux has is what is shown. One that was offered may have begun since, and none is offered again after that. */
function isSame(had: Shown, shown: Shown | undefined): boolean {
  if (had.id !== shown?.id) return false;
  return shown.fresh === undefined || JSON.stringify(had.fresh) === JSON.stringify(shown.fresh);
}

/** The word that phux has for why it does not do something, or nothing when it did not say. */
function codeOf(error: unknown): string {
  if (!(error instanceof PhuxError)) return "";
  const detail = error.cliError?.["error"] as { readonly code?: unknown } | undefined;
  return String(detail?.code ?? "");
}

/** phux said that this is not there, and not that it could not tell. */
const isGone = (error: unknown): boolean => codeOf(error) === "no_such_target";

/** The session that a record of this plugin names, if the pane has one. */
function namedSession(pane: AgentPane): string | undefined {
  const record = pane.sources.find((source) => source.kind === "agent_record")?.observed;
  try {
    const { kind, session } = JSON.parse(record ?? "null") as { readonly kind?: unknown; readonly session?: unknown };
    const prefix = `${PROVIDER}:`;
    return kind === PROVIDER && typeof session === "string" && session.startsWith(prefix)
      ? session.slice(prefix.length) : undefined;
  } catch {
    return undefined;
  }
}
