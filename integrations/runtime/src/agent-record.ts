import { oneOf, record, SchemaValidationError, string } from "./validate.js";

export const AGENT_STATES = ["unknown", "idle", "working", "blocked", "done"] as const;
export const AGENT_ATTENTION = ["none", "low", "normal", "high"] as const;
export type AgentState = typeof AGENT_STATES[number];
export type AgentAttention = typeof AGENT_ATTENTION[number];

/**
 * The declared `phux.agent/v1` record written by `phux agent set`.
 *
 * `state` and `attention` are OPTIONAL, per `docs/spec/L3.md` §3.7 where only
 * `name` is required. Declaring a `state` outranks the server's derivation for
 * the record's whole lifetime (ADR-0046 point 8), so an integration that can
 * let the server derive should omit it and write identity alone.
 */
export interface AgentRecord {
  readonly name: string;
  /** Absent, like `session`, in a pane that a person named and no agent is in. */
  readonly kind?: string;
  readonly state?: AgentState;
  readonly attention?: AgentAttention;
  readonly session?: string;
}

export function parseAgentRecord(value: unknown, path = "$ (phux.agent/v1 record)"): AgentRecord {
  const root = record(value, path);
  const name = string(root.name, `${path}.name`);
  if (name.trim().length === 0) throw new SchemaValidationError(`${path}.name`, "non-empty");
  // Absent others are legal (L3.md 3.7: only `name` is
  // required), so tolerate their absence rather than failing the parse. A
  // present-but-unrecognized value is still an error, as before.
  return {
    name,
    ...optionalText(root, "kind", path),
    ...(root.state === undefined
      ? {}
      : { state: oneOf(root.state, `${path}.state`, AGENT_STATES) }),
    ...(root.attention === undefined
      ? {}
      : { attention: oneOf(root.attention, `${path}.attention`, AGENT_ATTENTION) }),
    ...optionalText(root, "session", path),
  };
}

function optionalText<K extends string>(root: Record<string, unknown>, key: K, path: string): { [_ in K]?: string } {
  if (root[key] === undefined) return {};
  const text = string(root[key], `${path}.${key}`);
  if (text.trim().length === 0) throw new SchemaValidationError(`${path}.${key}`, "non-empty");
  return { [key]: text } as { [_ in K]: string };
}

/** What integrations call an agent by themselves; phux may add a number, as in `pi-2`. */
const PLAIN = /^(amp|claude|codex|cursor-agent|gemini|goose|grok|omp|opencode|pi|shell-agent)(-\d+)?$/;

/**
 * The part of a pane's record that a person gave: a name that no integration
 * gives, and its attention. It stays when an agent comes, goes or runs another
 * one, until the person takes it away.
 */
export function personsPart(sources: readonly { readonly kind: string; readonly observed: string }[]): AgentRecord | null {
  const source = sources.find((candidate) => candidate.kind === "agent_record");
  if (source === undefined) return null;
  try {
    const { name, attention } = parseAgentRecord(JSON.parse(source.observed));
    return PLAIN.test(name) ? null : { name, ...(attention === undefined ? {} : { attention }) };
  } catch {
    return null;
  }
}

/** Ownership depends on the reported identity alone, since phux derives state separately. */
export function ownsAgentDeclaration(observed: string | undefined, kind: string, owner: string): boolean {
  if (observed === undefined) return false;
  try {
    const row = record(JSON.parse(observed), "$");
    const name = string(row.name, "$.name");
    const isOurs = name.replace(/-\d+$/, "") === kind || !PLAIN.test(name);
    return isOurs && row.kind === kind && row.session === owner;
  } catch {
    return false;
  }
}
