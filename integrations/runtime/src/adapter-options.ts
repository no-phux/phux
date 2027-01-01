/** What the methods of `PhuxCli` take, and what the ones without a document of their own give back. */
import type { ScreenState, WatchEvent } from "./schemas.js";

export interface ExecutionOptions {
  /** Abort this local subprocess invocation. */
  readonly signal?: AbortSignal;
  /** Kill this local subprocess if it has not exited within this many ms. */
  readonly timeoutMs?: number;
  /** The agent whose own integration asks, and no person: a 2.0 server then keeps a name that a person gave. */
  readonly agentKind?: string;
}

export interface SnapshotOptions extends ExecutionOptions {
  readonly target?: string;
  /** true or zero means all retained history; a positive number bounds it. */
  readonly scrollback?: boolean | number;
  readonly cells?: boolean;
  readonly tail?: number;
  readonly unwrap?: boolean;
}

export interface WaitOptions extends ExecutionOptions {
  readonly target?: string;
  readonly until?: string;
  readonly idleMs?: number;
  readonly regex?: string;
  readonly tail?: number;
  readonly outputOnly?: boolean;
  /** phux's own wait deadline, in seconds (distinct from local timeoutMs). */
  readonly phuxTimeoutSeconds?: number;
}

export interface WaitOutcome {
  readonly outcome: "satisfied" | "timed_out";
  readonly screen: ScreenState;
  readonly warning?: string;
}

export interface CreateOptions extends ExecutionOptions {
  readonly cwd?: string;
  readonly command?: readonly string[];
}

export interface RunOptions extends ExecutionOptions {
  /** phux's own sentinel deadline, in seconds (distinct from local timeoutMs). */
  readonly phuxTimeoutSeconds?: number;
}

export type AgentLifecycleState = "idle" | "working" | "blocked" | "done";
export interface AgentWaitOptions extends RunOptions {
  readonly until?: readonly AgentLifecycleState[];
}
export interface AgentPromptOptions extends AgentWaitOptions {
  readonly wait?: boolean;
  readonly expectAgent?: string;
  readonly expectKind?: string;
}
export interface ResourceWaitOptions extends RunOptions {
  readonly after?: string;
}

export interface AgentTargetOptions extends ExecutionOptions {
  readonly target: string;
}

/** A conversation that the first message begins, and what it begins with. */
export interface FreshSession {
  /** The id that it will have at the provider. */
  readonly id: string;
  readonly directory: string;
  readonly agent: string;
  readonly model: { readonly provider: string; readonly id: string; readonly variant?: string };
}

export interface AgentSessionOpenOptions extends ExecutionOptions {
  readonly provider: string;
  readonly nativeId?: string;
  /** In place of `nativeId`, while the agent has no conversation. */
  readonly fresh?: FreshSession;
}

export interface AgentEmitOptions extends ExecutionOptions {
  readonly data?: Readonly<Record<string, unknown>>;
}

export type SplitDirection = "horizontal" | "vertical";

export interface PlacementOptions {
  readonly target?: string;
  readonly split?: SplitDirection;
  readonly ratio?: number;
}

export interface SpawnOptions extends ExecutionOptions, PlacementOptions {
  readonly satellite?: string;
  readonly cwd?: string;
  readonly command?: readonly string[];
  readonly retainSeconds?: number;
}

export interface LaunchOptions extends ExecutionOptions, PlacementOptions {
  readonly cwd?: string;
  readonly extra?: readonly string[];
}

export interface SpatialOptions extends ExecutionOptions {
  readonly direction?: SplitDirection;
  readonly ratio?: number;
}

export interface RenderedSnapshotOptions extends ExecutionOptions {
  readonly session?: string;
  readonly cols: number;
  readonly rows: number;
}

export interface AskOptions extends ExecutionOptions {
  readonly id?: string;
  readonly suggestions?: readonly string[];
  readonly elapsedSeconds?: number;
}

export type TerminalSignal = "interrupt" | "freeze" | "resume" | "terminate" | "kill";
export type TagAction = "ls" | "add" | "rm";

export interface WatchOptions extends ExecutionOptions {
  readonly target: string;
  /** Required collection window. The streaming CLI is always stopped after this bound. */
  readonly durationMs: number;
  readonly maxEvents: number;
}

export interface WatchCollection {
  readonly events: readonly WatchEvent[];
  readonly truncated: boolean;
  readonly ended: boolean;
}

export interface PhuxProbe {
  readonly available: boolean;
  readonly version?: string;
  readonly rawVersion?: string;
  readonly reason?: string;
}
