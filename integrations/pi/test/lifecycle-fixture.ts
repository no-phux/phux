import type { AgentEmitOptions, AgentSessionOpenOptions, ExecutionOptions } from "../src/adapter.js";
import type { LifecycleCommandOptions, LifecycleTimers, PhuxLifecycleAdapter } from "../src/lifecycle.js";
import type {
  AgentEmitResult,
  AgentEventType,
  AgentRecord,
  AgentSessionCloseResult,
  AgentSessionOpenResult,
  AgentSessionIdentity,
  AgentStateList,
} from "../src/schemas.js";
import type { PhuxTargetSelection } from "../src/target-store.js";

export const target: PhuxTargetSelection = {
  version: 1,
  selector: "@3",
  session: "work",
  window: "window-0",
  display: "work:window-0 @3",
};

export const targetB: PhuxTargetSelection = {
  version: 1,
  selector: "@4",
  session: "other",
  window: "window-1",
  display: "other:window-1 @4",
};

export class FakeTimers implements LifecycleTimers {
  private next = 0;
  private readonly callbacks = new Map<number, () => void>();

  setTimeout(callback: () => void): number {
    const id = ++this.next;
    this.callbacks.set(id, callback);
    return id;
  }

  clearTimeout(handle: unknown): void {
    this.callbacks.delete(handle as number);
  }

  runAll(): void {
    const pending = [...this.callbacks.values()];
    this.callbacks.clear();
    for (const callback of pending) callback();
  }
}

export class FakeAdapter implements PhuxLifecycleAdapter {
  readonly sets: Array<{ target: string; record: AgentRecord }> = [];
  readonly shows: string[] = [];
  readonly clears: string[] = [];
  readonly opens: Array<{ target: string; provider: string; nativeId?: string }> = [];
  readonly emits: Array<{ target: string; type: AgentEventType; data?: Readonly<Record<string, unknown>> }> = [];
  readonly sessionCloses: string[] = [];
  readonly commandOptions: Array<{ timeoutMs?: number; signal?: AbortSignal }> = [];
  record: AgentRecord | null = null;
  sessionIdentity: AgentSessionIdentity | null = null;
  failSet = false;
  failOpen: Error | null = null;
  seq = 0;

  async agentSet(
    selector: string,
    record: AgentRecord,
    options: LifecycleCommandOptions,
  ): Promise<AgentRecord> {
    this.commandOptions.push(options);
    this.sets.push({ target: selector, record });
    if (this.failSet) throw new Error("phux absent");
    this.record = record;
    return record;
  }

  async agentShow(
    options: LifecycleCommandOptions & { readonly target: string },
  ): Promise<AgentStateList> {
    this.commandOptions.push(options);
    this.shows.push(options.target);
    const state = projection(this.record);
    return { ...state, agents: state.agents.map((pane) => ({ ...pane, agent_session: this.sessionIdentity })) };
  }

  async agentClear(selector: string, options: LifecycleCommandOptions): Promise<void> {
    this.commandOptions.push(options);
    this.clears.push(selector);
    this.record = null;
  }

  async agentSessionOpen(
    selector: string,
    options: AgentSessionOpenOptions,
  ): Promise<AgentSessionOpenResult> {
    this.commandOptions.push(options);
    this.opens.push({
      target: selector,
      provider: options.provider,
      ...(options.nativeId === undefined ? {} : { nativeId: options.nativeId }),
    });
    if (this.failOpen !== null) throw this.failOpen;
    this.sessionIdentity = { resource: "@99", provider: options.provider, native_id: options.nativeId ?? null };
    return { schema_version: 1, parent: selector, ...this.sessionIdentity };
  }

  async agentEmit(
    selector: string,
    type: AgentEventType,
    options: AgentEmitOptions = {},
  ): Promise<AgentEmitResult> {
    this.commandOptions.push(options);
    this.emits.push({
      target: selector,
      type,
      ...(options.data === undefined ? {} : { data: options.data }),
    });
    this.seq += 1;
    return { schema_version: 1, resource: "@99", seq: this.seq, ts_ms: this.seq, type };
  }

  async agentSessionClose(
    selector: string,
    options: ExecutionOptions = {},
  ): Promise<AgentSessionCloseResult> {
    this.commandOptions.push(options);
    this.sessionCloses.push(selector);
    return { resource: selector, closed: true };
  }
}

export function projection(record: AgentRecord | null): AgentStateList {
  const source = record === null ? [] : [{
    kind: "agent_record",
    signal: "phux.agent/v1 metadata record",
    confidence: 0.98,
    observed: JSON.stringify(record),
  }];
  return {
    schema_version: 1,
    agents: [{
      terminal: target.selector,
      session: target.session,
      window: target.window,
      agent: { id: "pi", label: "pi", kind: "declared" },
      state: record?.state ?? "unknown",
      confidence: 0.98,
      attention: record?.attention ?? "normal",
      title: null,
      cwd: null,
      sources: source,
      explanation: "test",
    }],
  };
}
