import type {
  AgentEmitOptions,
  AgentSessionOpenOptions,
  ExecutionOptions,
} from "../../runtime/src/adapter.js";
import {
  AgentSessionEmitter,
  hasAgentSessionCli,
  PhuxCli,
} from "../../runtime/src/adapter.js";
import {
  ownsAgentDeclaration,
  type AgentEmitResult,
  type AgentEventType,
  type AgentRecord,
  type AgentSessionCloseResult,
  type AgentSessionOpenResult,
  type AgentStateList,
} from "../../runtime/src/schemas.js";

import type { TranscriptData } from "../../runtime/src/transcript.js";

export type OpenCodeLifecycleState = "idle" | "working";

export interface OpenCodeLifecycleAdapter {
  agentShow(options: ExecutionOptions & { readonly target: string }): Promise<AgentStateList>;
  agentSet(target: string, record: AgentRecord, options?: ExecutionOptions): Promise<AgentRecord>;
  agentClear(target: string, options?: ExecutionOptions): Promise<void>;
  agentSessionOpen?(target: string, options: AgentSessionOpenOptions): Promise<AgentSessionOpenResult>;
  agentEmit?(target: string, type: AgentEventType, options?: AgentEmitOptions): Promise<AgentEmitResult>;
  agentSessionClose?(target: string, options?: ExecutionOptions): Promise<AgentSessionCloseResult>;
}

export interface OpenCodeLifecycleOptions {
  readonly cli?: OpenCodeLifecycleAdapter;
  readonly timeoutMs?: number;
  readonly onError?: (error: unknown) => void;
  readonly target: () => string | undefined;
}

interface OwnedBinding {
  readonly target: string;
  readonly owner: string;
}

const MAX_WAITING = 32;

/**
 * Best-effort metadata reporter driven only by documented session status,
 * deletion, and plugin disposal signals.
 */
export class OpenCodeLifecycle {
  private readonly cli: OpenCodeLifecycleAdapter;
  private readonly timeoutMs: number;
  private readonly onError: (error: unknown) => void;
  private readonly target: () => string | undefined;
  private readonly owned = new Map<string, OwnedBinding>();
  private readonly sessions = new Map<string, AgentSessionEmitter>();
  private readonly openedPanes = new Map<string, string>();
  private readonly stateRevisions = new Map<string, number>();
  private readonly deleteGenerations = new Map<string, number>();
  private tail: Promise<void> = Promise.resolve();
  private waiting = 0;
  private disposed = false;

  constructor(options: OpenCodeLifecycleOptions) {
    this.cli = options.cli ?? new PhuxCli();
    this.timeoutMs = options.timeoutMs ?? 1_000;
    if (!Number.isSafeInteger(this.timeoutMs) || this.timeoutMs <= 0 || this.timeoutMs > 60_000) {
      throw new RangeError("lifecycle timeoutMs must be an integer from 1 through 60000");
    }
    this.onError = options.onError ?? (() => {});
    this.target = options.target;
  }

  /**
   * A session is alive and should carry this plugin's identity. `state` is a
   * liveness trigger only; the record never declares it (see lifecycleRecord).
   */
  observeState(sessionId: string, state: OpenCodeLifecycleState): Promise<void> {
    if (this.disposed) return this.tail;
    const rev = (this.stateRevisions.get(sessionId) ?? 0) + 1;
    this.stateRevisions.set(sessionId, rev);
    const deleteGen = this.deleteGenerations.get(sessionId) ?? 0;
    return this.enqueue(async () => {
      // Skip superseded state transitions or sessions already deleted while queued.
      if (this.stateRevisions.get(sessionId) !== rev) return;
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.publish(sessionId);
      if (this.stateRevisions.get(sessionId) !== rev) return;
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.emit(sessionId, state === "working" ? "prompt" : "stop");
    });
  }

  /**
   * The person writes in this session, so the pane is for it now. Every other
   * event looks the same for the session of a subagent, which never gets it.
   * `isOwn` is asked in its turn, so nobody has to wait for the answer.
   */
  show(sessionId: string, isOwn: () => Promise<boolean>): Promise<void> {
    if (this.disposed) return this.tail;
    return this.enqueue(async () => {
      if (!await isOwn()) return;
      for (const other of new Set(this.openedPanes.values())) {
        if (other === sessionId) continue;
        await this.finishSession(other);
        await this.clearSession(other);
      }
      await this.publish(sessionId);
    });
  }

  ask(sessionId: string, data: Readonly<Record<string, unknown>> = { kind: "permission" }): Promise<void> {
    if (this.disposed) return this.tail;
    const deleteGen = this.deleteGenerations.get(sessionId) ?? 0;
    return this.enqueue(async () => {
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.publish(sessionId);
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.emit(sessionId, "ask", data);
    });
  }

  toolStart(sessionId: string, toolName: string, toolUseId?: string): Promise<void> {
    return this.toolEvent("tool_start", sessionId, toolName, toolUseId);
  }

  toolEnd(sessionId: string, toolName: string, toolUseId?: string): Promise<void> {
    return this.toolEvent("tool_end", sessionId, toolName, toolUseId);
  }

  private toolEvent(
    type: "tool_start" | "tool_end",
    sessionId: string,
    toolName: string,
    toolUseId: string | undefined,
  ): Promise<void> {
    if (this.disposed) return this.tail;
    const deleteGen = this.deleteGenerations.get(sessionId) ?? 0;
    const data = {
      tool_name: toolName,
      ...(toolUseId === undefined ? {} : { tool_use_id: toolUseId }),
    };
    return this.enqueue(async () => {
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.publish(sessionId);
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.emit(sessionId, type, data);
    }, true);
  }

  /** What was said in it, as `phux.transcript/v1`. Of text that still grows a later one has all, so it may go. */
  say(sessionId: string, data: TranscriptData): Promise<void> {
    if (this.disposed) return this.tail;
    const deleteGen = this.deleteGenerations.get(sessionId) ?? 0;
    return this.enqueue(async () => {
      if ((this.deleteGenerations.get(sessionId) ?? 0) !== deleteGen) return;
      await this.publish(sessionId);
      await this.emit(sessionId, "provider_raw", { ...data });
    }, !data.entry.final);
  }

  deleteSession(sessionId: string): Promise<void> {
    // Supersede any queued observeState/ask/toolEvent for this departing
    // session so rapid A -> B -> ask(B) -> C switches skip stale CLI work.
    const nextRev = (this.stateRevisions.get(sessionId) ?? 0) + 1;
    const nextDeleteGen = (this.deleteGenerations.get(sessionId) ?? 0) + 1;
    this.stateRevisions.set(sessionId, nextRev);
    this.deleteGenerations.set(sessionId, nextDeleteGen);
    return this.enqueue(async () => {
      await this.finishSession(sessionId);
      await this.clearSession(sessionId);
      if (this.stateRevisions.get(sessionId) === nextRev) {
        this.stateRevisions.delete(sessionId);
      }
      if (this.deleteGenerations.get(sessionId) === nextDeleteGen) {
        this.deleteGenerations.delete(sessionId);
      }
    });
  }

  async dispose(): Promise<void> {
    if (this.disposed) return this.tail;
    this.disposed = true;
    const sessions = [...new Set([...this.owned.keys(), ...this.sessions.keys()])];
    this.enqueue(async () => {
      for (const sessionId of sessions) {
        try {
          await this.finishSession(sessionId);
          await this.clearSession(sessionId);
        } catch (error) {
          // Teardown is best effort per owned session: one unavailable pane
          // must not prevent ownership-safe cleanup of the remaining panes.
          this.onError(error);
        }
      }
    });
    // A server that hangs does not keep OpenCode from leaving.
    let timer: ReturnType<typeof setTimeout>;
    await Promise.race([this.tail, new Promise<void>((resolve) => { timer = setTimeout(resolve, this.timeoutMs); })]);
    clearTimeout(timer!);
  }

  settled(): Promise<void> {
    return this.tail;
  }

  /** Nobody waits for the queue. Of what `mayGo`, only the last ones are told late. */
  private enqueue(operation: () => Promise<void>, mayGo = false): Promise<void> {
    this.waiting += 1;
    this.tail = this.tail.then(async () => {
      this.waiting -= 1;
      if (!mayGo || this.waiting < MAX_WAITING) await operation();
    }).catch((error: unknown) => {
      this.onError(error);
    });
    return this.tail;
  }

  private async publish(sessionId: string): Promise<void> {
    if (this.disposed) return;
    const target = this.target();
    const previous = this.owned.get(sessionId);
    if (previous !== undefined && previous.target !== target) {
      await this.clearOwned(previous);
      this.owned.delete(sessionId);
    }
    if (target === undefined) {
      await this.emitter(sessionId).bind(null, sessionId, this.execution());
      return;
    }

    if (!await this.bindSession(sessionId, target)) return;

    // Already declared on this pane. SET_METADATA replaces the record
    // wholesale, so a per-turn rewrite would clobber the server's derived
    // state and read as the agent departing.
    if (previous !== undefined && previous.target === target) return;

    const binding = { target, owner: `opencode:${sessionId}` };
    // Record before writing: a lost confirmation must still be cleaned up.
    this.owned.set(sessionId, binding);
    await this.cli.agentSet(target, lifecycleRecord(binding.owner), this.execution());
  }

  private async clearSession(sessionId: string): Promise<void> {
    const binding = this.owned.get(sessionId);
    if (binding === undefined) return;
    try {
      await this.clearOwned(binding);
    } finally {
      this.owned.delete(sessionId);
    }
  }

  private async clearOwned(binding: OwnedBinding): Promise<void> {
    const projection = await this.cli.agentShow({ target: binding.target, ...this.execution() });
    const pane = projection.agents.find((candidate) => candidate.sources.some((source) =>
      source.kind === "agent_record" && ownsAgentDeclaration(source.observed, "opencode", binding.owner)));
    if (pane === undefined) return;
    // Clear the canonical pane selector `agent show` resolved.
    await this.cli.agentClear(pane.terminal, { ...this.execution(), agentKind: "opencode" });
  }

  private execution(): Required<Pick<ExecutionOptions, "signal" | "timeoutMs">> {
    return { signal: new AbortController().signal, timeoutMs: this.timeoutMs };
  }

  private emitter(sessionId: string): AgentSessionEmitter {
    const existing = this.sessions.get(sessionId);
    if (existing !== undefined) return existing;
    const created = new AgentSessionEmitter(
      hasAgentSessionCli(this.cli) ? this.cli : null,
      { provider: "opencode", onError: this.onError },
    );
    this.sessions.set(sessionId, created);
    return created;
  }

  private async bindSession(sessionId: string, target: string): Promise<boolean> {
    const owner = this.openedPanes.get(target);
    if (owner !== undefined && owner !== sessionId) return false;
    const previous = [...this.openedPanes.entries()].find((entry) => entry[1] === sessionId);
    if (previous !== undefined && previous[0] !== target) this.openedPanes.delete(previous[0]);
    const emitter = this.emitter(sessionId);
    await emitter.bind(target, sessionId, this.execution());
    if (emitter.isOpen) this.openedPanes.set(target, sessionId);
    return true;
  }

  private async emit(
    sessionId: string,
    type: AgentEventType,
    data?: Readonly<Record<string, unknown>>,
  ): Promise<void> {
    if (this.disposed) return;
    const target = this.target();
    if (target !== undefined) {
      const owner = this.openedPanes.get(target);
      if (owner !== undefined && owner !== sessionId) return;
    }
    await this.emitter(sessionId).emit(type, data, this.execution());
  }

  private async finishSession(sessionId: string): Promise<void> {
    const emitter = this.sessions.get(sessionId);
    if (emitter === undefined) return;
    await emitter.finish(this.execution());
    this.sessions.delete(sessionId);
    for (const [pane, owner] of this.openedPanes) {
      if (owner === sessionId) this.openedPanes.delete(pane);
    }
  }
}

/**
 * Identity only. A declared `state` would outrank the server's
 * `rules/opencode.toml` derivation for the record's lifetime (L3 §3.7).
 */
function lifecycleRecord(owner: string): AgentRecord {
  return { name: "opencode", kind: "opencode", session: owner };
}
