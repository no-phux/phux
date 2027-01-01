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
  LaunchResult,
  MovePaneResult,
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

// The parsers are hand-written projections of the CLI documents. Each
// check holds one projection to the generated type of its tool: every field it
// reads exists there with a type that phux can produce. `Nested` fields
// are projected objects, checked by their own pair. A failing check names the
// drifted fields; regenerate with `bun tools/main.ts runtime-wire-gen`.
type Drifted<Hand, Doc, Nested extends keyof Hand = never> = {
  [K in keyof Hand]-?: K extends keyof Doc
    ? K extends Nested ? never : [Exclude<Hand[K], undefined>] extends [Doc[K]] ? never : K
    : K;
}[keyof Hand];
type Projects<Hand, Doc, Nested extends keyof Hand = never> =
  [Drifted<Hand, Doc, Nested>] extends [never] ? true : Drifted<Hand, Doc, Nested>;
/** A closed set the parser enforces must also cover every value phux emits. What it has nothing to say of is null. */
type Covers<Hand, Doc> = [Exclude<Doc, undefined>] extends [Hand] ? true : Exclude<Doc, Hand | undefined>;
type Holds<T extends true> = T;
type Session = Wire.Ls["sessions"][number];
type Block = Wire.Ls["blocks"][number];
/** What `parseBlock` reads to make a resource row of a block. */
interface BlockRead {
  readonly id: string;
  readonly at: string | null;
  readonly name: string | null;
  readonly creator: string | null;
  readonly flavor: string | null;
  readonly state: string;
}
type Cell = NonNullable<Wire.Snapshot["cells"]>[number];
type Color = NonNullable<Cell["style"]["fg"]>;
type Shown = Extract<NonNullable<Block["place"]>, { with?: unknown }>;
type Launched = Extract<Wire.Launch, { terminal_id: unknown }>;

export type Conformance = [
  Holds<Projects<ScreenState, Wire.Snapshot, "cells">>,
  Holds<Projects<CellInfo, Cell>>,
  Holds<Projects<CellStyle, Cell["style"]>>,
  Holds<Projects<CursorState, NonNullable<Wire.Snapshot["cursor"]>>>,
  Holds<Covers<NonNullable<CellInfo["semantic"]>, NonNullable<Cell["semantic"]>>>,
  Holds<Covers<CellColor["kind"], Color["kind"]>>,
  // The other fields of the list and a session without a key are those of 1.x.
  Holds<Projects<Pick<SessionList, "schema_version" | "sessions">, Wire.Ls, "sessions">>,
  Holds<Projects<Omit<SessionSummary, "key">, Session>>,
  Holds<Covers<SessionSummary["key"], Session["key"]>>,
  Holds<Projects<BlockRead, Block>>,
  Holds<Projects<{ readonly with: string | null }, Shown>>,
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
  Holds<Projects<Omit<ResourceWaitFields, "cursor" | "evidence_lost">, Wire.ResourceWait>>,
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
