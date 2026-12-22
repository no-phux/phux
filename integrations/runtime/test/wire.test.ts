import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import {
  parseInsertPaneResult,
  parseMovePaneResult,
  parseScreenState,
  parseSessionList,
  parseSpawnResult,
  parseSwapPaneResult,
  type AgentEmitResult,
  type AgentSessionCloseResult,
  type AgentSessionOpenResult,
  type AskedEvent,
  type CellColor,
  type CellInfo,
  type CellStyle,
  type CreateResult,
  type CursorState,
  type DocumentEntry,
  type InsertPaneResult,
  type KnownResource,
  type LaunchResult,
  type MovePaneResult,
  type ResourceExit,
  type ResourceWaitFields,
  type RunResult,
  type ScreenState,
  type SessionList,
  type SessionSummary,
  type SpawnResult,
  type SurfaceFacts,
  type SwapPaneResult,
  type TreeDocument,
  type TreeWaitResult,
} from "../src/schemas.js";
import type * as Wire from "./wire.generated.js";

// The parsers are hand-written projections of the Rust CLI documents. Each
// check holds one projection to its document's generated type: every field it
// reads exists there with a type the Rust side can produce. `Nested` fields
// are projected objects, checked by their own pair. A failing check names the
// drifted fields; regenerate with `bun tools/main.ts runtime-wire-gen`.
type Drifted<Hand, Doc, Nested extends keyof Hand = never> = {
  [K in keyof Hand]-?: K extends keyof Doc
    ? K extends Nested ? never : [Exclude<Hand[K], undefined>] extends [Doc[K]] ? never : K
    : K;
}[keyof Hand];
type Projects<Hand, Doc, Nested extends keyof Hand = never> =
  [Drifted<Hand, Doc, Nested>] extends [never] ? true : Drifted<Hand, Doc, Nested>;
/** A closed set the parser enforces must also cover every value Rust emits. */
type Covers<Hand, Doc> = [Doc] extends [Hand] ? true : Exclude<Doc, Hand>;
type Holds<T extends true> = T;

export type Conformance = [
  Holds<Projects<ScreenState, Wire.ScreenState, "cells">>,
  Holds<Projects<CellInfo, Wire.CellInfo>>,
  Holds<Projects<CellStyle, Wire.CellStyle>>,
  Holds<Projects<CursorState, Wire.CursorState>>,
  Holds<Covers<NonNullable<CellInfo["semantic"]>, Wire.SemanticContent>>,
  Holds<Covers<CellColor["kind"], Wire.CellColor["kind"]>>,
  Holds<Projects<SessionList, Wire.SessionListJson, "sessions" | "resources">>,
  Holds<Projects<SessionSummary, Wire.SessionJson>>,
  Holds<Projects<KnownResource, Wire.ResourceJson>>,
  Holds<Projects<ResourceExit, Wire.ResourceExitJson>>,
  Holds<Projects<AgentEmitResult, Wire.AgentEmitDocument>>,
  Holds<Covers<AgentEmitResult["seq"], Wire.AgentEmitDocument["seq"]>>,
  Holds<Covers<AgentEmitResult["ts_ms"], Wire.AgentEmitDocument["ts_ms"]>>,
  Holds<Projects<AgentSessionCloseResult, Wire.AgentSessionCloseDocument>>,
  Holds<Projects<AgentSessionOpenResult, Wire.AgentSessionOpenDocument>>,
  Holds<Projects<RunResult, Wire.RunDocument>>,
  Holds<Projects<CreateResult, Wire.NewSessionDocument>>,
  Holds<Projects<SpawnResult, Wire.SpawnedDocument>>,
  Holds<Projects<LaunchResult, Wire.LaunchedDocument>>,
  Holds<Projects<InsertPaneResult, Wire.InsertPaneDocument>>,
  Holds<Projects<MovePaneResult, Wire.MovePaneDocument>>,
  Holds<Projects<SwapPaneResult, Wire.SwapPaneDocument>>,
  Holds<Projects<AskedEvent, Wire.AskedDocument>>,
  Holds<Projects<ResourceWaitFields, Wire.ResourceWaitDocument>>,
  Holds<Covers<ResourceWaitFields["outcome"], Wire.ResourceWaitDocument["outcome"]>>,
  Holds<Projects<TreeDocument, Wire.TreeSnapshotDocument>>,
  Holds<Projects<SurfaceFacts, Wire.SurfaceSnapshotDocument>>,
  Holds<Covers<SurfaceFacts["format"], Wire.SurfaceSnapshotDocument["format"]>>,
  // The runtime builds these two in MCP's shape, so they must also carry
  // every field and value MCP does. A document entry's producer and control
  // pass `phux ls` strings through, so only their coverage is checked.
  Holds<Projects<Extract<TreeWaitResult, { outcome: "matched" }>, Wire.TreeWaitDocument>>,
  Holds<Projects<Exclude<TreeWaitResult, { outcome: "matched" }>, Wire.TreeWaitDocument>>,
  Holds<Covers<TreeWaitResult["outcome"], Wire.TreeWaitDocument["outcome"]>>,
  Holds<Projects<DocumentEntry, Wire.ListedDocument, "producer" | "control">>,
  Holds<Covers<keyof DocumentEntry, keyof Wire.ListedDocument>>,
  Holds<Covers<DocumentEntry["producer"], Wire.ListedDocument["producer"]>>,
  Holds<Covers<DocumentEntry["control"], Wire.ListedDocument["control"]>>,
];

/** A document the Rust MCP contract tests capture from the current CLI. */
function golden(name: string): unknown {
  // Tests compile into dist/test, four levels below the checkout root.
  return JSON.parse(readFileSync(new URL(`../../../../crates/phux-mcp/tests/golden/${name}`, import.meta.url), "utf8"));
}

test("the parsers accept the documents the current Rust CLI prints", () => {
  const list = parseSessionList(golden("ls.json"));
  assert.equal(list.sessions[0]?.name, "work");
  assert.equal(list.resources.length, 4);
  assert.equal(parseSessionList(golden("ls_process.json")).resources.length > 0, true);
  assert.deepEqual(parseScreenState(golden("snapshot_tail_unwrap.json")).scrollback, ["h2", "h3"]);
  assert.equal(parseSpawnResult(golden("spawn.json")).terminal_id, 7);
  assert.equal(parseInsertPaneResult(golden("insert_pane.json")).new_terminal_id, 6);
  assert.equal(parseMovePaneResult(golden("move_pane.json")).source_terminal_id, 6);
  assert.equal(parseSwapPaneResult(golden("swap_pane.json")).second_terminal_id, 6);
});
