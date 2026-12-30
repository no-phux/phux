import { mock } from "bun:test";
import { readFileSync } from "node:fs";
import * as solid from "solid-js";

// Isolate module mocks from the rest of the package tests. Render each route
// effect synchronously; the real host runs it in a mounted Solid slot.
mock.module("solid-js", () => ({ ...solid, createEffect: (run: () => void) => run() }));
const lifecycle: string[] = [];
mock.module("../../src/active-pane.js", () => ({
  ActivePane: class {
    constructor({ target }: { target: string }) { lifecycle.push(`pane ${target}`); }
    show(id: string | undefined, state: string) { lifecycle.push(`show ${id} ${state}`); }
    offer() { lifecycle.push("offer"); }
    asks(id: string, ask?: { id: string; data: object; answer?: (text: string) => void }) {
      lifecycle.push(`asks ${id} ${JSON.stringify(ask?.data ?? null)}`);
      ask?.answer?.("Teal");
    }
    unload() { lifecycle.push("unload"); }
    async dispose() { lifecycle.push("dispose"); }
  },
}));

const { default: plugin } = await import(process.env.TEST_TUI_ENTRY ?? "../../src/tui.js");
const slots: { append: string; render: () => unknown }[] = [];
const handlers = new Map<string, (event: unknown) => void>();
const admitted: unknown[] = [];
const errors: unknown[] = [];
console.error = (...args) => { errors.push(args.map(String)); };
let status = "idle";
let permissions: unknown[] | undefined;
let forms: unknown[] | undefined;
const replies: unknown[] = [];
let route: { type: string; sessionID?: string } = { type: "session", sessionID: "visible" };
const cleanup = await plugin.setup({
  client: { session: { synthetic: async (input: unknown) => {
    admitted.push(input);
    if (process.env.TEST_REFUSE === "1") throw new Error("service refused synthetic input");
  } } },
  renderer: { isDestroyed: process.env.TEST_RELOAD !== "1" },
  ui: {
    slot: (slot: typeof slots[number]) => { slots.push(slot); return () => {}; },
    router: { current: () => route },
    model: { current: () => undefined },
  },
  storage: { memory: (_: string, { initial }: { initial: object }) => [initial, (change: (draft: object) => void) => change(initial)] },
  data: {
    session: {
      status: () => status, get: () => undefined,
      permission: { list: () => permissions },
      form: { list: () => forms, reply: async (input: unknown) => { replies.push(input); } },
    },
    location: { default: () => ({ directory: "/" }), agent: { list: () => undefined } },
    on: (name: string, handler: (event: unknown) => void) => {
      handlers.set(name, handler);
      return () => { handlers.delete(name); };
    },
  },
} as any);
const app = slots.find((slot) => slot.append === "app");
app?.render();
if (app !== undefined) {
  const deadline = Date.now() + 5000;
  const settled = () => process.env.TEST_REFUSE === "1"
    ? errors.length > 0
    : readFileSync(process.env.TEST_LOG!, "utf8").includes('"settle"');
  // A phux of another protocol delivers nothing: its refusal is the end.
  const refused = () => process.env.TEST_RUNTIME !== undefined && errors.length > 0;
  while ((admitted.length === 0 || !settled()) && !refused() && Date.now() < deadline) {
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}
status = "running";
app?.render();
permissions = [{ id: "per_1", sessionID: "visible", action: "bash", resources: ["ls -la"] }];
app?.render();
permissions = [];
// As the question tool of OpenCode 2.2 asks.
forms = [{ id: "frm_1", sessionID: "visible", title: "Questions", fields: [{
  key: "q0", type: "string", title: "Accent", description: "Which accent colour?", custom: true,
  options: [{ value: "teal", label: "Teal" }, { value: "amber", label: "Amber" }],
}] }];
app?.render();
forms = [];
route = { type: "home" };
app?.render();
const subscriptions = [...handlers.keys()];
await cleanup?.();
console.log(JSON.stringify({
  slots: slots.map((slot) => slot.append), lifecycle, subscriptions,
  remainingSubscriptions: handlers.size, admitted, errors, replies,
}));
