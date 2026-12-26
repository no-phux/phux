// What the record of OMP's pane says of who is in it.
import { ownsAgentDeclaration, personsPart } from "../../runtime/src/schemas.js";
import type { AgentPane, AgentRecord, AgentStateList } from "../../runtime/src/schemas.js";

/** Says that this OMP is in the pane, under the name that a person gave it. */
export const declaration = (id: string, pane: AgentPane): AgentRecord =>
  ({ name: "omp", kind: "omp", session: `omp:${id}`, ...personsPart(pane.sources) });

export function owns(pane: AgentPane, id: string): boolean {
  const sources = pane.sources.filter(source => source.kind === "agent_record");
  return sources.length === 1 && ownsAgentDeclaration(sources[0]!.observed, "omp", `omp:${id}`);
}

export function hostPane(projection: AgentStateList, host: string): AgentPane {
  const matches = projection.agents.filter(pane => pane.terminal === host);
  const pane = matches[0];
  if (matches.length !== 1 || !pane?.session || !pane.window || pane.agent_session === undefined) {
    throw new Error("Unproven OMP hosting projection");
  }
  return pane;
}

export function samePlace(left: AgentPane, right: AgentPane): boolean {
  return left.terminal === right.terminal && left.session === right.session && left.window === right.window;
}

const UNBOUND_FIELDS = new Set(["name", "kind", "session", "state", "attention"]);
const OBSERVED_STATES = new Set(["unknown", "idle", "working", "blocked", "done"]);

/** Explicit cold-bootstrap policy, not an inference about the record's author. */
function unboundDeclaration(observed: string): boolean {
  try {
    const record: unknown = JSON.parse(observed);
    if (record === null || typeof record !== "object" || Array.isArray(record)) return false;
    // Flat allowed values make every JSON property token a top-level field;
    // reject duplicate keys rather than letting JSON.parse erase contradictions.
    const properties = observed.match(/"(?:\\.|[^"\\])*"\s*:/g) ?? [];
    if (properties.length !== Object.keys(record).length) return false;
    return unboundIdentity(record as Record<string, unknown>);
  } catch { return false; }
}

function unboundIdentity(record: Record<string, unknown>): boolean {
  if (Object.keys(record).some(key => !UNBOUND_FIELDS.has(key))) return false;
  if (typeof record.name !== "string" || !/^omp(-\d+)?$/.test(record.name) || record.kind !== "omp") return false;
  if (record.session != null || record.attention != null) return false;
  return record.state == null || OBSERVED_STATES.has(record.state as string);
}

/** Return whether an identity-only write is needed, even for an existing bare
 * record. Owned-child adoption remains a separate, strict proof. */
export function needsDeclaration(pane: AgentPane, id: string, cold: boolean): boolean {
  if (owns(pane, id)) return false;
  if (pane.agent_session !== null) throw new Error("Unowned OMP child");
  const sources = pane.sources.filter(source => source.kind === "agent_record");
  if (sources.length === 0) return true;
  if (sources.length === 1 && personsPart(sources) !== null) return true;
  if (cold && sources.length === 1 && unboundDeclaration(sources[0]!.observed)) return true;
  throw new Error("Foreign or malformed OMP declaration");
}
