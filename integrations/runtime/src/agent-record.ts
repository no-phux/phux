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
  readonly kind: string;
  readonly state?: AgentState;
  readonly attention?: AgentAttention;
  readonly session: string;
}

export function parseAgentRecord(value: unknown, path = "$ (phux.agent/v1 record)"): AgentRecord {
  const root = record(value, path);
  const name = string(root.name, `${path}.name`);
  if (name.trim().length === 0) throw new SchemaValidationError(`${path}.name`, "non-empty");
  const kind = string(root.kind, `${path}.kind`);
  if (kind.trim().length === 0) throw new SchemaValidationError(`${path}.kind`, "non-empty");
  const session = string(root.session, `${path}.session`);
  if (session.trim().length === 0) throw new SchemaValidationError(`${path}.session`, "non-empty");
  // Absent `state` / `attention` are legal (L3.md 3.7: only `name` is
  // required), so tolerate their absence rather than failing the parse. A
  // present-but-unrecognized value is still an error, as before.
  return {
    name,
    kind,
    ...(root.state === undefined
      ? {}
      : { state: oneOf(root.state, `${path}.state`, AGENT_STATES) }),
    ...(root.attention === undefined
      ? {}
      : { attention: oneOf(root.attention, `${path}.attention`, AGENT_ATTENTION) }),
    session,
  };
}

/** Ownership depends on the reported identity alone, since phux derives state separately. */
export function ownsAgentDeclaration(observed: string | undefined, kind: string, owner: string): boolean {
  if (observed === undefined) return false;
  try {
    const row = record(JSON.parse(observed), "$");
    if (row.kind !== kind || row.session !== owner) return false;
    const name = row.name;
    if (typeof name !== "string") return false;
    // phux disambiguates names with a numeric suffix, such as `pi-2`.
    return name === kind || (name.startsWith(`${kind}-`) && /^\d+$/.test(name.slice(kind.length + 1)));
  } catch {
    return false;
  }
}
