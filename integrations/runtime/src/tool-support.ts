import type { AgentPromptOptions, ExecutionOptions, PhuxCli, RunOptions, SnapshotOptions, WaitOptions } from "./adapter.js";
import { MCP_INPUTS } from "./mcp-inputs.generated.js";

/** The host-independent tool contract and the helpers every tool module shares. */
export type JsonSchema = Readonly<Record<string, unknown>>;
export interface ToolContext {
  readonly sessionID: string;
  readonly agent: string;
  readonly messageID: string;
  readonly id: string;
  readonly signal?: AbortSignal;
}
export interface PhuxToolMetadata {
  readonly operation: string;
  readonly target?: string;
  readonly modelOutputTruncated?: boolean;
  readonly [key: string]: unknown;
}
/** A base64 image for hosts that pass images to the model beside the text. */
export interface ToolImage {
  readonly data: string;
  readonly mimeType: "image/png" | "image/jpeg";
}
export interface ToolResult {
  readonly content: string;
  readonly metadata: PhuxToolMetadata;
  readonly images?: readonly ToolImage[];
}
export interface PhuxToolDefinition<Input = never> {
  readonly name: string;
  readonly description: string;
  readonly input: JsonSchema;
  readonly execute: (input: Input, context: ToolContext) => Promise<ToolResult>;
}
export interface PhuxToolRuntime {
  readonly cli: PhuxCli;
  readonly environmentTarget?: string;
  readonly parentTarget?: string;
  getSelectedTarget(context?: ToolContext): string | undefined;
  selectTarget(target: string, context?: ToolContext): void;
  targetSelected?(context: ToolContext): void;
}

export const MAX_MODEL_BYTES = 12 * 1024;
export const MAX_MODEL_LINES = 200;
export const DEFAULT_SHORT_TIMEOUT_MS = 10_000;
export const TARGET = { type: "string", minLength: 2, maxLength: 512, pattern: "^(?:[^/\\s]+/)?@[0-9]+$", description: "Exact @N or host/@N from phux_agent_list; otherwise the session-selected target. Never human focus." };
export const STRING = { type: "string", minLength: 1, maxLength: 65_536 };
/** TS-only: MCP has no local subprocess deadline. */
export const LOCAL_TIMEOUT = { type: "integer", minimum: 1, maximum: 86_405_000, description: "Local deadline in milliseconds. Cancellation stops observation, not the terminal process or already-sent input." };
export const TIMEOUT = { type: "integer", minimum: 1, maximum: 86_400, description: "Finite observation deadline in seconds; default 30. Timeout is not completion." };

export interface Input {
  readonly target?: string;
  readonly local_timeout_ms?: number;
  readonly timeout_secs?: number;
  /** @deprecated Use timeout_secs; see DEPRECATED_ARGUMENTS. */
  readonly timeout_seconds?: number;
}

/**
 * Argument names from before the tools took MCP's, by their MCP name. Still
 * advertised (marked deprecated) and accepted; removed in the release after
 * the one that renamed them (omp 0.10.0, opencode 0.17.0). Pi's phux_tree_wait
 * still passes timeout_seconds: move Pi to MCP's names before removing them.
 */
export const DEPRECATED_ARGUMENTS: Readonly<Record<string, string>> = { timeout_secs: "timeout_seconds", retain_secs: "retain_seconds" };

/** An argument under its MCP name or its deprecated one, refusing both at once. */
export function argument<T>(input: object, name: string): T | undefined {
  const values = input as Record<string, T | undefined>;
  const old = DEPRECATED_ARGUMENTS[name];
  if (old === undefined || values[old] === undefined) return values[name];
  if (values[name] !== undefined) throw new Error(`Pass ${name} only; ${old} is its deprecated name`);
  return values[old];
}

type McpTool = keyof typeof MCP_INPUTS;

/**
 * The input schema of the MCP tool this one mirrors, narrowed to the arguments
 * it exposes. `pick` names MCP arguments: `true` keeps the catalog's schema, an
 * object narrows it for this surface. `extra` holds TS-only arguments.
 */
export function mcpSchema<T extends McpTool>(
  tool: T,
  pick: { readonly [name in keyof (typeof MCP_INPUTS)[T]]?: true | JsonSchema },
  required: string[] = [],
  extra: Record<string, JsonSchema> = { local_timeout_ms: LOCAL_TIMEOUT },
): JsonSchema {
  const catalog: Readonly<Record<string, JsonSchema>> = MCP_INPUTS[tool];
  const properties: Record<string, JsonSchema> = {};
  for (const [name, narrow] of Object.entries(pick) as [string, true | JsonSchema][]) {
    properties[name] = narrow === true ? catalog[name]! : { ...catalog[name], ...narrow };
    const old = DEPRECATED_ARGUMENTS[name];
    if (old !== undefined) properties[old] = { ...properties[name], description: `Deprecated name of ${name}; removed in the next release.` };
  }
  return schema({ ...properties, ...extra }, required);
}

export type ScreenInput = Pick<SnapshotOptions, "tail" | "unwrap" | "cells"> & { readonly scrollback?: number };
export type WaitInput = Pick<WaitOptions, "until" | "regex" | "tail"> & {
  readonly idle_ms?: number;
  readonly output_only?: boolean;
};
export type AgentPromptInput = Pick<AgentPromptOptions, "wait" | "until"> & {
  readonly expect_agent?: string;
  readonly expect_kind?: string;
};

export function snapshotOptions(target: string, { scrollback, tail, unwrap, cells }: ScreenInput, options: ExecutionOptions): SnapshotOptions {
  return {
    ...options, target,
    ...(scrollback === undefined ? {} : { scrollback }),
    ...(tail === undefined ? {} : { tail }),
    ...(unwrap === undefined ? {} : { unwrap }),
    ...(cells === undefined ? {} : { cells }),
  };
}

export function waitOptions(target: string, { until, regex, idle_ms, tail, output_only }: WaitInput, options: RunOptions): WaitOptions {
  return {
    ...options, target,
    ...(until === undefined ? {} : { until }),
    ...(regex === undefined ? {} : { regex }),
    ...(idle_ms === undefined ? {} : { idleMs: idle_ms }),
    ...(tail === undefined ? {} : { tail }),
    ...(output_only === undefined ? {} : { outputOnly: output_only }),
  };
}

export function agentPromptOptions({ wait, until, expect_agent, expect_kind }: AgentPromptInput, options: AgentPromptOptions): AgentPromptOptions {
  return {
    ...options,
    ...(wait === undefined ? {} : { wait }),
    ...(until === undefined ? {} : { until }),
    ...(expect_agent === undefined ? {} : { expectAgent: expect_agent }),
    ...(expect_kind === undefined ? {} : { expectKind: expect_kind }),
  };
}

export function resolveTarget(explicit: string | undefined, runtime: Pick<PhuxToolRuntime, "getSelectedTarget" | "environmentTarget">, context?: ToolContext): string {
  const target = explicit ?? runtime.getSelectedTarget(context) ?? runtime.environmentTarget;
  if (target === undefined) throw new Error("No phux target. Use phux_agent_list and pass an exact target, or spawn a terminal when a pane is needed.");
  return exactTarget(target);
}

export function exactTarget(target: string): string {
  if (!/^(?:[^/\s]+\/)?@\d+$/.test(target)) throw new Error("Use an exact @N or host/@N id; session, tag and focus selectors are not safe control targets.");
  return target;
}

export function writeTarget(explicit: string | undefined, runtime: PhuxToolRuntime, context: ToolContext): string {
  const target = resolveTarget(explicit, runtime, context);
  const normalized = target.replace(/@(0+)(?=\d)/, "@");
  const parent = runtime.parentTarget?.replace(/@(0+)(?=\d)/, "@");
  if (parent !== undefined && normalized === parent) throw new Error("Refusing input into the pane hosting this agent. Use another exact target for phux input; ordinary commands belong in the built-in shell.");
  return target;
}

export function execution(input: Input, context: ToolContext): ExecutionOptions {
  return shortExecution(input, context.signal);
}

export function operation(input: Input, context: ToolContext): RunOptions {
  return timedExecution(input, context.signal);
}

export function shortExecution(
  input: Pick<Input, "local_timeout_ms">,
  signal: AbortSignal | undefined,
  defaultMs = DEFAULT_SHORT_TIMEOUT_MS,
  errorMessage = "local_timeout_ms must be between 1 and 86405000",
): ExecutionOptions {
  const timeoutMs = input.local_timeout_ms ?? defaultMs;
  if (!Number.isSafeInteger(timeoutMs) || timeoutMs < 1 || timeoutMs > 86_405_000) throw new RangeError(errorMessage);
  return { timeoutMs, ...(signal === undefined ? {} : { signal }) };
}

/** The host supplies its short-call policy, including when to check cancellation. */
export function timedExecution(
  input: Input,
  signal: AbortSignal | undefined,
  prepare = shortExecution,
  errorMessage = "timeout_secs must be between 1 and 86400",
): RunOptions {
  const seconds = argument<number>(input, "timeout_secs") ?? 30;
  if (!Number.isSafeInteger(seconds) || seconds < 1 || seconds > 86_400) throw new RangeError(errorMessage);
  return { ...prepare(input, signal, seconds * 1000 + 5000), phuxTimeoutSeconds: seconds };
}

export function schema(properties: Record<string, JsonSchema>, required: string[] = []): JsonSchema {
  return { type: "object", properties, required, additionalProperties: false };
}

export function documentResult(operation: string, document: object, target?: string): ToolResult {
  const output = boundedResult(`${operation}${target === undefined ? "" : ` target=${target}`}`, JSON.stringify(document, null, 2));
  // Large inventory/diagnostic documents must not bypass the model cap through metadata.
  return { content: output.text, metadata: { operation, ...(target === undefined ? {} : { target }), modelOutputTruncated: output.truncated, ...(output.truncated ? {} : { result: document }) } };
}

/** Bound terminal text by UTF-8 bytes and lines; preserve the result header and truncation notices. */
export function boundedResult(header: string, body: string, phuxTruncated = false): { readonly text: string; readonly truncated: boolean } {
  const notice = "[phux adapter truncated output; request a narrower observation]";
  const phuxNotice = "[phux reported that terminal output was already truncated]";
  const suffix = phuxTruncated ? `\n${phuxNotice}` : "";
  const budget = Math.max(0, MAX_MODEL_BYTES - Buffer.byteLength(header + suffix + notice, "utf8") - 3);
  const lines = body.split("\n");
  const lineBudget = Math.max(0, MAX_MODEL_LINES - header.split("\n").length - 3);
  let text = lines.slice(-lineBudget).join("\n");
  let truncated = lines.length > lineBudget;
  const bytes = Buffer.from(text, "utf8");
  if (bytes.length > budget) {
    let start = bytes.length - budget;
    while (start < bytes.length && (bytes[start]! & 0xc0) === 0x80) start++;
    text = bytes.subarray(start).toString("utf8");
    truncated = true;
  }
  return { text: `${header}\n${text}${truncated ? `\n${notice}` : ""}${suffix}`, truncated };
}

/** Bound inventory rows from the start: the header and the first rows carry the structure, unlike terminal text. */
export function headBoundedLines(header: string, rows: readonly string[]): { readonly text: string; readonly truncated: boolean } {
  const notice = (kept: number) => `[phux adapter truncated the list after ${kept} of ${rows.length} rows]`;
  const budget = MAX_MODEL_BYTES - Buffer.byteLength(header + notice(rows.length), "utf8") - 2;
  const lineBudget = MAX_MODEL_LINES - 2;
  let bytes = 0;
  let kept = 0;
  for (const row of rows) {
    const size = Buffer.byteLength(row, "utf8") + 1;
    if (kept >= lineBudget || bytes + size > budget) break;
    bytes += size;
    kept++;
  }
  const truncated = kept < rows.length;
  return { text: [header, ...rows.slice(0, kept), ...(truncated ? [notice(kept)] : [])].join("\n"), truncated };
}
