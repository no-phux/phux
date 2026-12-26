/** A phux and an OMP that only write down what is asked of them. */
import type { ExtensionAPI, ExtensionContext } from "@oh-my-pi/pi-coding-agent";
import { registerOmpLifecycle, type OmpLifecycleCli } from "../src/lifecycle.js";
import type { AgentPane, AgentRecord } from "../../runtime/src/schemas.js";
import type { TranscriptMode } from "../../runtime/src/transcript.js";

export function fixture() {
  let next = 90;
  const calls: Array<{ verb: string; target?: string; data?: unknown }> = [];
  const pane: AgentPane = {
    terminal: "@17", session: "smoke", window: "window-0", agent_session: null,
    agent: { id: "omp", kind: "omp", label: "OMP" }, state: "idle", confidence: 1,
    attention: "none", title: null, cwd: null, sources: [], explanation: "fixture",
  };
  const mutable = pane as any;
  const cli = {
    async agentShow() { calls.push({ verb: "show" }); return { schema_version: 1 as const, agents: [pane] }; },
    async agentSet(target: string, record: AgentRecord) {
      calls.push({ verb: "set", target, data: record });
      mutable.sources = [{ kind: "agent_record", signal: "declared", confidence: 1, observed: JSON.stringify(record) }];
      return record;
    },
    async agentClear(target: string) { calls.push({ verb: "clear", target }); mutable.sources = []; },
    async agentSessionOpen(target: string, options: any) {
      calls.push({ verb: "open", target });
      const child = { resource: `@${++next}`, provider: options.provider, native_id: options.nativeId };
      mutable.agent_session = child;
      return { schema_version: 1 as const, parent: target, ...child };
    },
    async agentEmit(target: string, type: any, options?: any) {
      calls.push({ verb: type, target, data: options?.data });
      return { schema_version: 1 as const, resource: target, seq: 1 } as any;
    },
    async agentSessionClose(target: string) {
      calls.push({ verb: "close", target });
      if (mutable.agent_session?.resource === target) mutable.agent_session = null;
      return { resource: target } as any;
    },
  };
  return { cli, pane: mutable, calls, mutations: () => calls.filter(call => call.verb !== "show") };
}

export function sdk(cli: OmpLifecycleCli, mode: TranscriptMode = "off") {
  const handlers = new Map<string, Array<(event: any, ctx: ExtensionContext) => unknown>>();
  let id = "one";
  let continuing = false;
  let idle = true;
  const api = { on(name: string, handler: any) { handlers.set(name, [...handlers.get(name) ?? [], handler]); } };
  registerOmpLifecycle(api as ExtensionAPI, cli, "@17", mode);
  const ctx = { sessionManager: { getSessionId: () => id }, isIdle: () => idle } as ExtensionContext;
  return {
    setId(value: string) { id = value; },
    /** Whether OMP reports the session streaming (ctx.isIdle() false). */
    setStreaming(value: boolean) { idle = !value; },
    async event(type: string, fields: Record<string, unknown> = {}) {
      if (type === "agent_start" && !continuing) {
        for (const handler of handlers.get("before_agent_start") ?? []) await handler({ type: "before_agent_start" }, ctx);
      }
      if (type === "agent_start") continuing = false;
      if (type === "agent_end") continuing = fields.willContinue === true;
      for (const handler of handlers.get(type) ?? []) await handler({ type, ...fields }, ctx);
    },
  };
}
