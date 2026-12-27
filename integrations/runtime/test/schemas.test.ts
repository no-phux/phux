import assert from "node:assert/strict";
import test from "node:test";
import { readdirSync, readFileSync } from "node:fs";

import {
  parseAgentEmitResult,
  parseAgentPromptResult,
  parseAgentWaitResult,
  parseAgentStateList,
  parseAgentSessionOpenResult,
  parseInsertPaneResult,
  parseLaunchResult,
  parseMovePaneResult,
  parseRenderedFrame,
  parseResourceWaitResult,
  parseScreenState,
  parseSessionList,
  parseStatusResult,
  parseSwapPaneResult,
  parseWatchEvent,
  SchemaValidationError,
} from "../src/schemas.js";

const agentPane = {
  terminal: "@8", session: "work", window: "window-0",
  agent: { id: "pi", label: "Pi", kind: "pi" },
  state: "working", confidence: 1, attention: "normal",
  title: null, cwd: null, sources: [], explanation: "fixture",
};

const TERMINAL_ROW = { id: "@1", kind: "terminal", name: null, parent: null, lifecycle: "running", exit: null, key: null };

function inventory(row: unknown) {
  return parseAgentStateList({ schema_version: 1, agents: [row] }).agents[0];
}

test("inventory accepts every canonical Rust producer kind and rejects malformed families", () => {
  // The producer's vocabulary: each detection manifest's `[identity] family`,
  // then AgentKind's fixed values.
  const crates = new URL("../../../../crates/", import.meta.url);
  const rules = new URL("phux-agent-rules/rules/", crates);
  const families = readdirSync(rules).filter((name) => name.endsWith(".toml")).flatMap((name) => {
    const manifest = readFileSync(new URL(name, rules), "utf8");
    const family = /^\[identity\]\n(?:[^[]*?\n)?family = "([a-z_]+)"$/m.exec(manifest)?.[1];
    return family ? [family] : [];
  });
  const model = readFileSync(new URL("phux-client/src/agent/detect/model.rs", crates), "utf8");
  const fixed = [...model.matchAll(/pub const [A-Z]+: Self = Self\(std::borrow::Cow::Borrowed\("([a-z_]+)"\)\);/g)]
    .map((match) => match[1]!);
  assert.deepEqual(fixed, ["declared", "unknown"], "AgentKind's fixed values must remain discoverable");
  // "plugin" is what a phux of 1.x says of an agent that a plugin declared.
  const kinds = [...families.sort(), "plugin", ...fixed];
  assert.deepEqual(kinds, ["aider", "amp", "claude", "codex", "cursor_agent", "gemini", "goose", "grok", "omp", "open_code", "pi", "plugin", "declared", "unknown"]);
  const parsed = parseAgentStateList({ schema_version: 1, agents: kinds.map((kind) => ({
    ...agentPane, agent: { ...agentPane.agent, kind },
  })) });
  assert.deepEqual(parsed.agents.map((pane) => pane.agent.kind), kinds);
  // An override manifest can declare any family the Rust loader accepts.
  assert.equal(inventory({ ...agentPane, agent: { ...agentPane.agent, kind: "future_kind2" } })?.agent.kind, "future_kind2");
  for (const kind of ["cursor-agent", "Future", "x".repeat(65), "", null, 3]) {
    assert.throws(() => inventory({ ...agentPane, agent: { ...agentPane.agent, kind } }), SchemaValidationError);
  }
});

test("inventory retains nullable additive AgentSession identity and rejects malformed drill-in", () => {
  const session = { resource: "@9", provider: "pi", native_id: "pi-session" };
  assert.equal(inventory(agentPane)?.agent_session, undefined);
  assert.equal(inventory({ ...agentPane, agent_session: null })?.agent_session, null);
  assert.deepEqual(inventory({ ...agentPane, agent_session: session })?.agent_session, session);
  assert.equal(inventory({ ...agentPane, agent_session: { ...session, native_id: null } })?.agent_session?.native_id, null);
  for (const invalid of [[], "@9", { ...session, resource: "all" }, { ...session, provider: 3 }, { ...session, native_id: 3 }]) {
    assert.throws(() => inventory({ ...agentPane, agent_session: invalid }), SchemaValidationError);
  }
});

test("session-list parser accepts v2 terminal inventory and normalizes v1", () => {
  assert.deepEqual(parseSessionList({ schema_version: 1, sessions: [] }), {
    schema_version: 1,
    sessions: [],
    terminals: [],
    resources: [],
    unreachable: [],
  });
  assert.deepEqual(parseSessionList({
    schema_version: 2,
    sessions: [{ name: "work", windows: 1, attached: false }],
    terminals: ["@3", "devbox/@7"],
  }), {
    schema_version: 2,
    sessions: [{ name: "work", windows: 1, attached: false }],
    terminals: ["@3", "devbox/@7"],
    resources: [],
    unreachable: [],
  });
  assert.throws(
    () => parseSessionList({ schema_version: 2, sessions: [] }),
    SchemaValidationError,
  );
});

test("session-list parser projects the installed 0.51.0+next.c420325 v3 CLI fixture", () => {
  // Captured from the installed binary against a private, explicit socket.
  // Tests compile into dist/test; the captured JSON stays in test/fixtures.
  const fixture = JSON.parse(readFileSync(new URL("../../test/fixtures/session-list-v3.json", import.meta.url), "utf8"));
  assert.deepEqual(parseSessionList(fixture), {
    schema_version: 3,
    sessions: [{ name: "fixture", windows: 1, attached: false }],
    terminals: ["@1"],
    resources: [TERMINAL_ROW],
    unreachable: [],
  });
});

test("session-list v3 retains strict summary validation and rejects future schemas", () => {
  const valid = { schema_version: 3, sessions: [{ name: "work", windows: 1, attached: false }], terminals: ["@3", "devbox/@7"] };
  for (const schema_version of [0, 6, 99, "3", null]) {
    assert.throws(() => parseSessionList({ ...valid, schema_version }), /\$\.schema_version/);
  }
  for (const sessions of [null, {}, [{ name: "", windows: 1, attached: false }], [{ name: "work", windows: -1, attached: false }], [{ name: "work", windows: 1, attached: "false" }]]) {
    assert.throws(() => parseSessionList({ ...valid, sessions }), SchemaValidationError);
  }
  for (const terminals of [undefined, null, {}, [3]]) {
    assert.throws(() => parseSessionList({ ...valid, terminals }), /\$\.terminals/);
  }
});

test("session inventory preserves the server's durable destination key", () => {
  const key = "0123456789ABCDEFGHJKMNPQRS";
  const session = { name: "work", windows: 1, attached: false };
  const inventory = { schema_version: 4, sessions: [{ ...session, key }, { ...session, key: null }], terminals: [] };
  assert.deepEqual(parseSessionList(inventory).sessions, [{ ...session, key }, { ...session, key: null }]);
  assert.throws(
    () => parseSessionList({ ...inventory, sessions: [{ ...session, key: 7 }] }),
    /\$\.sessions\[0\]\.key/,
  );
});

test("screen parser validates dimensions and normalizes additive fields", () => {
  const screen = parseScreenState({
    schema_version: 1,
    pane: 2,
    cols: 80,
    rows: 1,
    cursor: { x: 0, y: 0, visible: true },
    lines: ["$"],
  });
  assert.deepEqual(screen.scrollback, []);
  assert.throws(() => parseScreenState({ ...screen, rows: 0 }), SchemaValidationError);
});

test("unwrapped snapshots retain physical geometry and upstream truncation evidence", () => {
  const screen = parseScreenState({
    schema_version: 3, pane: 7, cols: 4, rows: 2,
    cursor: { x: 0, y: 1, visible: true },
    lines: ["abcdefgh"], scrollback: [],
    truncated: true, truncated_reason: "row_window",
  });
  assert.deepEqual(screen.lines, ["abcdefgh"]);
  assert.equal(screen.rows, 2);
  assert.equal(screen.truncated, true);
  assert.equal(screen.truncated_reason, "row_window");
});

test("agent session open and emit parsers accept the documented documents", () => {
  assert.deepEqual(parseAgentSessionOpenResult({
    schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: "s-1",
  }), {
    schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: "s-1",
  });
  assert.equal(parseAgentSessionOpenResult({
    schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: null,
  }).native_id, null);
  assert.equal(parseAgentEmitResult({
    schema_version: 1, resource: "@9", seq: 2, ts_ms: 10, type: "ask",
  }).type, "ask");
  assert.throws(() => parseAgentEmitResult({
    schema_version: 1, resource: "@9", seq: 1, ts_ms: 0, type: "not-a-type",
  }), SchemaValidationError);
  // The CLI prints null when the server's reply carries no stamped header.
  const unstamped = parseAgentEmitResult({ schema_version: 1, resource: "@9", seq: null, ts_ms: null, type: "stop" });
  assert.deepEqual([unstamped.seq, unstamped.ts_ms], [null, null]);
  assert.throws(() => parseAgentEmitResult({ schema_version: 1, resource: "@9", ts_ms: 0, type: "stop" }), SchemaValidationError);
});

test("new machine parsers reject incompatible versions and malformed event payloads", () => {
  assert.throws(() => parseLaunchResult({
    schema_version: 2, terminal_id: 1, integration: "codex", plugin: "agents", argv: ["codex"],
  }), SchemaValidationError);
  assert.throws(() => parseWatchEvent({ event: "asked", terminal: "@1", id: "q" }), SchemaValidationError);
  assert.throws(() => parseRenderedFrame({
    schema_version: 1, cols: 2, rows: 1, cursor: null, cells: [],
  }), /exactly 2 entries/);
});

test("a pane that was placed reads the same from a 1.x and a 2.0 server", () => {
  const insert = { schema_version: 1, operation: "insert-pane", target_terminal_id: 3, new_terminal_id: 4 };
  const move = { schema_version: 1, operation: "move-pane", source_terminal_id: 4, target_terminal_id: 3 };
  const swap = { schema_version: 1, operation: "swap-pane", first_terminal_id: 3, second_terminal_id: 4 };
  const old = { session_id: 1, direction: "vertical", ratio: 0.4 };
  const blocks = { target_block: "aaaa", new_block: "bbbb" };
  for (const more of [old, blocks]) {
    assert.deepEqual(parseInsertPaneResult({ ...insert, ...more }), insert);
    assert.deepEqual(parseMovePaneResult({ ...move, ...more }), move);
    assert.deepEqual(parseSwapPaneResult({ ...swap, ...more }), swap);
  }
  assert.throws(() => parseInsertPaneResult(move), SchemaValidationError);
  assert.throws(() => parseMovePaneResult({ ...move, source_terminal_id: "4" }), SchemaValidationError);
});

test("a wait on a 2.0 server has no cursor, and a watch there may tell of more", () => {
  const waited = parseResourceWaitResult({ schema_version: 1, resource: "@7", outcome: "exited", exit: { status: 0, signal: null } });
  assert.deepEqual([waited.outcome, "cursor" in waited, "evidence_lost" in waited], ["exited", false, false]);
  const asked = { event: "asked", terminal: "@1", id: "q", question: "Go on?", suggestions: [] };
  assert.deepEqual(parseWatchEvent(asked), { ...asked, elapsed_seconds: null });
  assert.deepEqual(parseWatchEvent({ event: "exited", terminal: "@1", exit_code: 3 }), { event: "unknown", terminal: "@1", name: "exited" });
});

test("agent prompt, agent wait, resource wait and status refuse a version past 1", () => {
  const documents = [
    [parseAgentPromptResult, { terminal: "@7", delivery: "acked", operation_id: "op", transition_observed: false }],
    [parseAgentWaitResult, { terminal: "@7", satisfied: true, state: "idle" }],
    [parseResourceWaitResult, { resource: "@7", outcome: "gone", cursor: null, evidence_lost: false }],
    [parseStatusResult, { running: false }],
  ] as const;
  for (const [parse, fields] of documents) {
    assert.equal(parse({ schema_version: 1, ...fields }).schema_version, 1);
    assert.throws(() => parse({ schema_version: 2, ...fields }), /\$\.schema_version/);
  }
});
