import type {
  AgentEmitResult,
  AgentSessionCloseResult,
  AgentSessionOpenResult,
  AskedEvent,
  CellColor,
  CellInfo,
  CellStyle,
  CreateResult,
  CursorState,
  DocumentEntry,
  InsertPaneResult,
  KnownResource,
  LaunchResult,
  MovePaneResult,
  ResourceExit,
  ResourceWaitFields,
  RunResult,
  ScreenState,
  SessionList,
  SessionSummary,
  SpawnResult,
  SurfaceFacts,
  SwapPaneResult,
  TreeDocument,
  TreeWaitResult,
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
