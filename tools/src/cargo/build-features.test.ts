import { expect, test } from "bun:test";
import { parseTree, violations } from "./build-features.ts";

const CLEAN = `phux v0.102.0 (/repo/crates/phux)|default
rustls v0.23.0|aws_lc_rs,std
rustls v0.23.0|aws_lc_rs,std (*)
`;

const HOST = {
  protocol: parseTree("phux-protocol v0.120.1|\n"),
  server: parseTree("phux-server v0.120.1|\nphux-config v0.120.1|\n"),
  serverAlone: parseTree("phux-server v0.120.1|\n"),
  shipped: parseTree(CLEAN),
  terminalApi: parseTree("phux-terminal-api v0.120.1|\nphux-config v0.120.1|\n"),
  config: parseTree("phux-config v0.120.1|\n"),
};

test("clean graphs hold every boundary", () => {
  const clean = parseTree(CLEAN);
  expect(violations({ full: parseTree(CLEAN), mcp: clean, ...HOST })).toEqual([]);
});

test("iroh may bring TLS 1.2, and only iroh", () => {
  const clean = parseTree(CLEAN);
  const full = parseTree(
    `${CLEAN.replaceAll("aws_lc_rs,std", "aws_lc_rs,std,tls12")}iroh v1.6.0|\n`,
  );
  expect(violations({ full, mcp: clean, ...HOST })).toEqual([]);
});

test("ring stays out of the programs", () => {
  const clean = parseTree(CLEAN);
  const shipped = parseTree(`${CLEAN}ring v0.17.14|default\n`);
  expect(violations({ full: clean, mcp: clean, ...HOST, shipped })).toEqual([
    "ring is back, which has no post-quantum algorithms: use AWS-LC",
  ]);
});

test("each broken boundary is reported", () => {
  const full = parseTree(CLEAN);
  const mcp = parseTree(CLEAN.replaceAll("aws_lc_rs,std", "tls12"));
  expect(violations({ full, mcp, ...HOST })).toEqual(["mcp: TLS 1.2 re-enabled without iroh"]);
});

test("each host graph rejects a native terminal dependency", () => {
  const clean = parseTree(CLEAN);
  for (const name of ["server", "terminalApi", "config"] as const) {
    expect(
      violations({
        full: parseTree(CLEAN),
        mcp: clean,
        ...HOST,
        [name]: parseTree("phux-terminal v1.0.0|\n"),
      }),
    ).toEqual([`${name}: production graph reaches phux-terminal`]);
  }
});

test("MCP rejects the native replica engine", () => {
  const clean = parseTree(CLEAN);
  for (const name of ["libghostty-vt", "libghostty-vt-sys", "phux-vt"]) {
    const mcp = new Map(clean).set(name, new Set<string>());
    expect(violations({ full: parseTree(CLEAN), mcp, ...HOST })).toEqual([
      `headless MCP must not compile ${name}`,
    ]);
  }
});

test("the server rejects client state, but for what its edge has", () => {
  const clean = parseTree(CLEAN);
  expect(
    violations({
      full: parseTree(CLEAN),
      mcp: clean,
      ...HOST,
      serverAlone: parseTree("phux-client-core v1.0.0|\n"),
    }),
  ).toEqual(["server: production graph reaches client state without the edge"]);
  const server = parseTree("phux-edge v1.0.0|\nphux-client-core v1.0.0|\n");
  expect(violations({ full: parseTree(CLEAN), mcp: clean, ...HOST, server })).toEqual([]);
});

test("phux-protocol rejects VT crates and optional features, and every production graph rejects the dev-only kits", () => {
  const clean = parseTree(CLEAN);
  expect(
    violations({
      full: new Map(parseTree(CLEAN)).set("phux-old-server", new Set()),
      mcp: new Map(clean).set("phux-creator-kit", new Set<string>()),
      ...HOST,
      protocol: parseTree("phux-protocol v0.120.1|extra\nphux-vt v0.120.1|\n"),
    }),
  ).toEqual([
    "phux-protocol must not compile phux-vt",
    "phux-protocol must keep no optional Cargo features",
    "full: production graph reaches dev-only phux-old-server",
    "mcp: production graph reaches dev-only phux-creator-kit",
  ]);
});
