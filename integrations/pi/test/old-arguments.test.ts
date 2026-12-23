import assert from "node:assert/strict";
import test from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import * as resourceTools from "../src/resource-tools.js";
import { registerPhuxTool, renameOldArguments } from "../src/tool-support.js";
import * as tools from "../src/tools.js";

test("pre-MCP argument names are accepted under their MCP names", () => {
  assert.deepEqual(renameOldArguments("phux_run", { command: "true", timeout_seconds: 7 }), { command: "true", timeout_secs: 7 });
  assert.deepEqual(renameOldArguments("phux_spawn", { retain_seconds: 60 }), { retain_secs: 60 });
  assert.deepEqual(renameOldArguments("phux_watch", { duration_ms: 250 }), { timeout_secs: 1 });
  assert.deepEqual(renameOldArguments("phux_watch", { duration_ms: 2500 }), { timeout_secs: 3 });
  assert.deepEqual(renameOldArguments("phux_run", { duration_ms: 250 }), { duration_ms: 250 });
  // Both names at once stay for the strict schema to refuse.
  assert.deepEqual(renameOldArguments("phux_run", { timeout_secs: 1, timeout_seconds: 2 }), { timeout_secs: 1, timeout_seconds: 2 });

  let prepare: ((args: unknown) => unknown) | undefined;
  const pi = { registerTool: (tool: { prepareArguments?: (args: unknown) => unknown }) => { prepare = tool.prepareArguments; } };
  registerPhuxTool(pi as unknown as ExtensionAPI, { name: "phux_watch", description: "", parameters: tools.PhuxWatchParams, execute: () => { throw new Error("unused"); } });
  assert.deepEqual(prepare?.({ target: "@3", duration_ms: 30_000 }), { target: "@3", timeout_secs: 30 });
});

test("no tool advertises a pre-MCP argument name", () => {
  for (const [name, schema] of Object.entries({ ...tools, ...resourceTools })) {
    if (name.endsWith("Params")) assert.doesNotMatch(JSON.stringify(schema), /timeout_seconds|retain_seconds|duration_ms/, name);
  }
});
