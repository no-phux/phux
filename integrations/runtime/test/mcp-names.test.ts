import assert from "node:assert/strict";
import test from "node:test";

import { PhuxCli } from "../src/adapter.js";
import { MCP_INPUTS } from "../src/mcp-inputs.generated.js";
import type { ProcessResult, RunRequest } from "../src/runner.js";
import { createPhuxTools, DEPRECATED_ARGUMENTS, DEPRECATED_TOOLS } from "../src/tools.js";

const CONTEXT = { sessionID: "test", messageID: "message", id: "call", agent: "test" };
/** Arguments MCP's twin does not have, by tool; every tool also takes local_timeout_ms. */
const TS_ONLY: Readonly<Record<string, readonly string[]>> = {
  phux_wait: ["regex", "tail", "output_only"],
  phux_agent_prompt: ["wait"],
};

function harness(stdout: unknown, exitCode = 0) {
  const requests: RunRequest[] = [];
  const cli = new PhuxCli({
    runner: async (request): Promise<ProcessResult> => {
      requests.push(request);
      return { termination: "completed", exitCode, stdout: JSON.stringify(stdout), stderr: "" };
    },
  });
  const selected: string[] = [];
  const tools = createPhuxTools({ cli, getSelectedTarget: () => "@7", selectTarget: (target) => selected.push(target) });
  return { requests, selected, tools };
}

test("every tool and argument carries its MCP name", () => {
  const { tools } = harness({});
  const deprecated = new Set(Object.values(DEPRECATED_ARGUMENTS));
  for (const [name, tool] of Object.entries(tools)) {
    if (name in DEPRECATED_TOOLS || name === "phux_runtime_info") continue;
    const mcp: Readonly<Record<string, unknown>> | undefined = MCP_INPUTS[name as keyof typeof MCP_INPUTS];
    assert.ok(mcp, `${name} has no MCP twin`);
    const properties = Object.keys((tool.input as { properties: object }).properties);
    const foreign = properties.filter((arg) => !(arg in mcp) && arg !== "local_timeout_ms" && !deprecated.has(arg) && !TS_ONLY[name]?.includes(arg));
    assert.deepEqual(foreign, [], name);
  }
});

test("a deprecated tool name still runs the tool it was renamed to", async () => {
  const { requests, selected, tools } = harness({ session: "work", terminal_id: 9 });
  assert.equal(DEPRECATED_TOOLS.phux_create, "phux_new");
  assert.match(tools.phux_create!.description, /^Deprecated name of phux_new/);
  assert.deepEqual(tools.phux_create!.input, tools.phux_new!.input);
  const result = await tools.phux_create!.execute({ name: "work" }, CONTEXT);
  assert.equal(result.metadata.target, "@9");
  assert.deepEqual(selected, ["@9"]);
  assert.deepEqual(requests[0]?.args.slice(0, 4), ["new", "--json", "-s", "work"]);
});

test("a deprecated argument name is advertised and still works, but not beside its MCP name", async () => {
  const { requests, tools } = harness({ schema_version: 1, resource: "@7", outcome: "timed_out", cursor: "c:1", evidence_lost: false }, 124);
  const properties = (tools.phux_resource_wait!.input as { properties: Record<string, { description?: string }> }).properties;
  assert.match(properties.timeout_seconds?.description ?? "", /^Deprecated name of timeout_secs/);
  await tools.phux_resource_wait!.execute({ target: "@7", timeout_seconds: 7 }, CONTEXT);
  await tools.phux_resource_wait!.execute({ target: "@7", timeout_secs: 8 }, CONTEXT);
  assert.deepEqual(requests.map((request) => request.args.slice(0, 5)), [
    ["resource", "wait", "--json", "--timeout", "7"],
    ["resource", "wait", "--json", "--timeout", "8"],
  ]);
  await assert.rejects(tools.phux_resource_wait!.execute({ target: "@7", timeout_secs: 7, timeout_seconds: 7 }, CONTEXT), /Pass timeout_secs only/);

  const spawned = harness({ terminal_id: 3, satellite: null });
  await spawned.tools.phux_spawn!.execute({ retain_seconds: 60 }, CONTEXT);
  assert.ok(spawned.requests[0]?.args.includes("--retain=60"));
});
