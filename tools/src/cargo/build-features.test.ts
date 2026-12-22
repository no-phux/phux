import { expect, test } from "bun:test";
import { parseTree, violations } from "./build-features.ts";

const CLEAN = `phux v0.102.0 (/repo/crates/phux)|default
ratatui-core v0.1.0|default,std
rustls v0.23.0|ring,std
rustls v0.23.0|ring,std (*)
`;

const HOST = {
  protocol: parseTree("phux-protocol v0.120.1|\n"),
  server: parseTree("phux-server v0.120.1|\nphux-config v0.120.1|\n"),
  terminalApi: parseTree("phux-terminal-api v0.120.1|\nphux-config v0.120.1|\n"),
  config: parseTree("phux-config v0.120.1|\n"),
};

test("clean graphs hold every boundary", () => {
  const clean = parseTree(CLEAN);
  expect(violations({ full: parseTree(CLEAN), mcp: clean, ...HOST })).toEqual([]);
});

test("ratcn may bring the layout cache, and only ratcn", () => {
  const clean = parseTree(CLEAN);
  const full = parseTree(`${CLEAN.replace("default,std", "layout-cache")}ratcn v0.1.0|\n`);
  expect(violations({ full, mcp: clean, ...HOST })).toEqual([]);
});

test("iroh may bring TLS 1.2, and only iroh", () => {
  const clean = parseTree(CLEAN);
  const full = parseTree(`${CLEAN.replaceAll("ring,std", "ring,std,tls12")}iroh v1.6.0|\n`);
  expect(violations({ full, mcp: clean, ...HOST })).toEqual([]);
});

test("each broken boundary is reported", () => {
  const full = parseTree(`${CLEAN.replace("default,std", "layout-cache")}ratatui-macros v0.1.0|\n`);
  const mcp = parseTree(`${CLEAN.replaceAll("ring,std", "tls12")}ratatui v0.30.0|\n`);
  expect(violations({ full, mcp, ...HOST })).toEqual([
    "layout cache re-enabled without ratcn",
    "headless MCP must not compile TUI chrome",
    "full: unused TUI macros",
    "mcp: TLS 1.2 re-enabled without iroh",
  ]);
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

test("the server production graph rejects client state", () => {
  const clean = parseTree(CLEAN);
  expect(
    violations({
      full: parseTree(CLEAN),
      mcp: clean,
      ...HOST,
      server: parseTree("phux-client-core v1.0.0|\n"),
    }),
  ).toEqual(["server: production graph reaches client state"]);
});

test("phux-protocol rejects VT crates and optional features, and every production graph rejects the dev-only kits", () => {
  const clean = parseTree(CLEAN);
  expect(
    violations({
      full: new Map(parseTree(CLEAN)).set("phux-server-testkit", new Set()),
      mcp: new Map(clean).set("phux-creator-kit", new Set<string>()),
      ...HOST,
      protocol: parseTree("phux-protocol v0.120.1|extra\nphux-vt v0.120.1|\n"),
    }),
  ).toEqual([
    "phux-protocol must not compile phux-vt",
    "phux-protocol must keep no optional Cargo features",
    "full: production graph reaches dev-only phux-server-testkit",
    "mcp: production graph reaches dev-only phux-creator-kit",
  ]);
});
