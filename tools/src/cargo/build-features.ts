// Production dependency feature boundaries, read from Cargo's own
// feature-unified graph (`cargo tree`) without compiling.
import { Failure } from "../lib/command.ts";
import { Expectations } from "../lib/expect.ts";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";

/** Package name to the features Cargo enables on it. */
type FeatureGraph = ReadonlyMap<string, ReadonlySet<string>>;

export type Graphs = Readonly<
  Record<
    "full" | "mcp" | "protocol" | "server" | "serverAlone" | "shipped" | "terminalApi" | "config",
    FeatureGraph
  >
>;

/** Parse `cargo tree --prefix none --format {p}|{f}` output. */
export function parseTree(output: string): FeatureGraph {
  return new Map(
    output
      .split("\n")
      .filter(Boolean)
      .map((line) => {
        const [pkg = "", features = ""] = line.replace(/ \(\*\)$/, "").split("|");
        return [pkg.split(" ")[0] ?? "", new Set(features.split(",").filter(Boolean))];
      }),
  );
}

const SHOW = "--prefix none --format {p}|{f}";
const TREE = `cargo tree --locked --edges normal,build ${SHOW}`.split(" ");
/** What ends up in the programs, without what only helps to build them. */
const SHIPPED = `cargo tree --locked --edges normal -p phux -p phux-edge -p phux-mcp ${SHOW}`.split(
  " ",
);

export function readGraphs(root = ROOT): Graphs {
  const tree = (...selection: string[]) =>
    parseTree(capture([...TREE, ...selection], { cwd: root }));
  return {
    full: tree("-p", "phux"),
    mcp: tree("-p", "phux-mcp"),
    protocol: tree("-p", "phux-protocol"),
    server: tree("-p", "phux-server"),
    serverAlone: tree("-p", "phux-server", "--prune", "phux-edge"),
    shipped: parseTree(capture(SHIPPED, { cwd: root })),
    terminalApi: tree("-p", "phux-terminal-api"),
    config: tree("-p", "phux-config"),
  };
}

function enables(graph: FeatureGraph, pkg: string, feature: string, label: string): boolean {
  const features = graph.get(pkg);
  if (features === undefined) throw new Failure(`${label}: ${pkg} is not in the production graph`);
  return features.has(feature);
}

/** Every violated boundary, as a message; empty when all hold. */
export function violations(graphs: Graphs): string[] {
  const { full, mcp, protocol, server, serverAlone, shipped, terminalApi, config } = graphs;
  const expect = new Expectations();
  for (const dependency of ["libghostty-vt", "libghostty-vt-sys", "phux-vt"]) {
    expect.that(!mcp.has(dependency), `headless MCP must not compile ${dependency}`);
    expect.that(!protocol.has(dependency), `phux-protocol must not compile ${dependency}`);
  }
  expect.that(
    (protocol.get("phux-protocol")?.size ?? 0) === 0,
    "phux-protocol must keep no optional Cargo features",
  );
  for (const [name, graph] of Object.entries({
    full,
    mcp,
    protocol,
    server,
    terminalApi,
    config,
  })) {
    for (const kit of ["phux-creator-kit", "phux-old-server"]) {
      expect.that(!graph.has(kit), `${name}: production graph reaches dev-only ${kit}`);
    }
  }
  for (const [name, graph] of Object.entries({ full, mcp })) {
    // iroh's relay client (reqwest) compiles TLS 1.2 in and Cargo cannot
    // take it out; every phux config names TLS 1.3 (clippy bans the
    // defaults). Nothing else may bring it.
    expect.that(
      !enables(graph, "rustls", "tls12", name) || graph.has("iroh"),
      `${name}: TLS 1.2 re-enabled without iroh`,
    );
  }
  expect.that(
    !shipped.has("ring"),
    "ring is back, which has no post-quantum algorithms: use AWS-LC",
  );
  // The edge has it: `phux-edge pipe` is how a command gets to another computer.
  expect.that(
    !serverAlone.has("phux-client-core"),
    "server: production graph reaches client state without the edge",
  );
  for (const [name, graph] of Object.entries({ server, terminalApi, config })) {
    for (const dependency of [
      "phux-terminal",
      "libghostty-vt",
      "libghostty-vt-sys",
      "portable-pty",
    ]) {
      expect.that(!graph.has(dependency), `${name}: production graph reaches ${dependency}`);
    }
  }
  return expect.failures;
}
