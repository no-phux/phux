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
// check holds one projection to the generated type of its tool: every field it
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
type Resource = Wire.Ls["resources"][number];
type Cell = NonNullable<Wire.Snapshot["cells"]>[number];
type Launched = Extract<Wire.Launch, { terminal_id: unknown }>;

export type Conformance = [
  Holds<Projects<ScreenState, Wire.Snapshot, "cells">>,
  Holds<Projects<CellInfo, Cell>>,
  Holds<Projects<CellStyle, Cell["style"]>>,
  Holds<Projects<CursorState, NonNullable<Wire.Snapshot["cursor"]>>>,
  Holds<Covers<NonNullable<CellInfo["semantic"]>, NonNullable<Cell["semantic"]>>>,
  Holds<Covers<CellColor["kind"], Cell["style"]["fg"]["kind"]>>,
  Holds<Projects<SessionList, Wire.Ls, "sessions" | "resources">>,
  Holds<Projects<SessionSummary, Wire.Ls["sessions"][number]>>,
  Holds<Projects<KnownResource, Resource>>,
  Holds<Projects<ResourceExit, NonNullable<Resource["exit"]>>>,
  Holds<Projects<AgentEmitResult, Wire.AgentEmit>>,
  Holds<Covers<AgentEmitResult["seq"], Wire.AgentEmit["seq"]>>,
  Holds<Covers<AgentEmitResult["ts_ms"], Wire.AgentEmit["ts_ms"]>>,
  Holds<Projects<AgentSessionCloseResult, Wire.AgentSessionClose>>,
  Holds<Projects<AgentSessionOpenResult, Wire.AgentSessionOpen>>,
  Holds<Projects<RunResult, Wire.Run>>,
  Holds<Projects<CreateResult, Wire.New>>,
  Holds<Projects<SpawnResult, Wire.Spawn>>,
  Holds<Projects<LaunchResult, Launched>>,
  Holds<Projects<InsertPaneResult, Wire.InsertPane>>,
  Holds<Projects<MovePaneResult, Wire.MovePane>>,
  Holds<Projects<SwapPaneResult, Wire.SwapPane>>,
  Holds<Projects<AskedEvent, Wire.Ask>>,
  Holds<Projects<ResourceWaitFields, Wire.ResourceWait>>,
  Holds<Covers<ResourceWaitFields["outcome"], Wire.ResourceWait["outcome"]>>,
  Holds<Projects<TreeDocument, Wire.TreeSnapshot>>,
  Holds<Projects<SurfaceFacts, Wire.SurfaceSnapshot>>,
  Holds<Covers<SurfaceFacts["format"], Wire.SurfaceSnapshot["format"]>>,
  // The runtime builds these two in MCP's shape, so they must also carry
  // every field and value MCP does. A document entry's producer and control
  // pass `phux ls` strings through, so only their coverage is checked.
  Holds<Projects<Extract<TreeWaitResult, { outcome: "matched" }>, Wire.TreeWait>>,
  Holds<Projects<Exclude<TreeWaitResult, { outcome: "matched" }>, Wire.TreeWait>>,
  Holds<Covers<TreeWaitResult["outcome"], Wire.TreeWait["outcome"]>>,
];
