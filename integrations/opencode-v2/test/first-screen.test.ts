import { expect, test } from "bun:test";

import type { FreshSession } from "../../runtime/src/adapter.js";
import { type Context, firstScreen } from "../src/first-screen.js";

type Route = { type: string; sessionID?: string };

/** An OpenCode TUI, and what the pane, the person and the service hear. */
class Tui {
  readonly heard: string[] = [];
  readonly offers: (FreshSession | undefined)[] = [];
  readonly sessions = new Set<string>();
  /** What the service has, and no event told of. */
  readonly there = new Set<string>();
  readonly memory = { id: "" };
  route: Route = { type: "home" };
  model: object | undefined = { providerID: "here", modelID: "m" };
  agents: object[] | undefined = [
    { id: "explore", mode: "subagent" }, { id: "title", mode: "primary", hidden: true },
    { id: "build", mode: "primary" }, { id: "plan", mode: "primary" },
  ];
  location: object | undefined = { directory: "/work" };

  private readonly ctx = {
    storage: { memory: () => [this.memory, (change: (draft: object) => void) => change(this.memory)] },
    client: { session: { get: async ({ sessionID }: { sessionID: string }) => {
      if (!this.there.has(sessionID)) throw new Error("404");
    } } },
    data: {
      session: {
        get: (id: string) => this.sessions.has(id) ? {} : undefined,
        status: () => "running",
        sync: async (id: string) => { this.sessions.add(id); },
      },
      location: { default: () => ({ directory: "/home" }), agent: { list: () => this.agents } },
    },
    ui: {
      router: { current: () => this.route, navigate: (route: Route) => { this.goes(route); } },
      model: { current: () => this.model },
      tabs: { open: (id: string) => this.heard.push(`tab ${id}`) },
      toast: { show: ({ sessionID }: Route) => this.heard.push(`toast ${sessionID}`) },
    },
  };

  loads(): () => void {
    // The effect reads its location when it runs, as OpenCode's own getter does.
    Object.defineProperty(this.ctx, "location", { configurable: true, get: () => this.location });
    return firstScreen(this.ctx as unknown as Context, {
      show: (id, state) => { this.heard.push(`show ${id} ${state}`); },
      offer: (fresh) => { this.offers.push(fresh); },
    });
  }

  private goes(route: Route): void {
    this.route = route;
    this.heard.push(`goes ${route.sessionID}`);
  }
}

test("the first screen offers what the TUI would begin", () => {
  const tui = new Tui();
  const runs = tui.loads();
  runs();
  const { id } = tui.memory;
  expect(id).toMatch(/^ses_[0-9a-f]{26}$/);
  const fresh = { id, directory: "/work", agent: "build", model: { provider: "here", id: "m" } };
  expect(tui.offers).toEqual([fresh]);

  tui.location = undefined;
  tui.model = { providerID: "here", modelID: "m", variant: "high" };
  runs();
  expect(tui.offers.at(-1)).toEqual({ ...fresh, directory: "/home", model: { ...fresh.model, variant: "high" } });

  // It has no model yet, or a workspace that phux can't name.
  tui.model = undefined;
  runs();
  expect(tui.offers.at(-1)).toBeUndefined();
  tui.model = { providerID: "here", modelID: "m" };
  tui.location = { directory: "/work", workspaceID: "wrk_1" };
  runs();
  expect(tui.offers.at(-1)).toBeUndefined();
  tui.location = { directory: "/work" };
  tui.agents = undefined;
  runs();
  expect(tui.offers.at(-1)).toBeUndefined();
});

test("the TUI goes to the session that a chat began, and has another one for the next time", () => {
  const tui = new Tui();
  const runs = tui.loads();
  runs();
  const { id } = tui.memory;
  tui.sessions.add(id);
  runs();
  expect(tui.heard).toEqual([`goes ${id}`]);
  runs();
  expect(tui.heard).toEqual([`goes ${id}`, `show ${id} working`]);
  expect(tui.memory.id).not.toBe(id);
  tui.route = { type: "home" };
  runs();
  expect(tui.offers.at(-1)?.id).toBe(tui.memory.id);
  expect(tui.offers).toHaveLength(2);
});

test("a person who began one at the same moment stays there, and is told of the other", () => {
  const tui = new Tui();
  const runs = tui.loads();
  runs();
  const { id } = tui.memory;
  tui.route = { type: "session", sessionID: "own" };
  runs();
  // One that nobody began is kept for the next time.
  expect([tui.heard, tui.memory.id]).toEqual([["show own working"], id]);
  tui.sessions.add(id);
  runs();
  expect(tui.heard.slice(1)).toEqual(["show own working", `tab ${id}`, `toast ${id}`]);
  expect(tui.route.sessionID).toBe("own");
  expect(tui.memory.id).not.toBe(id);
});

test("a page of a plugin changes nothing, and the TUI does not leave it", () => {
  const tui = new Tui();
  const runs = tui.loads();
  tui.route = { type: "plugin" };
  tui.sessions.add(tui.memory.id);
  runs();
  expect([tui.heard, tui.offers]).toEqual([[], []]);
});

test("a plugin that is loaded again goes to what was begun meanwhile", async () => {
  const tui = new Tui();
  tui.loads()();
  const { id } = tui.memory;
  tui.there.add(id);
  const runs = tui.loads();
  await Bun.sleep(0);
  runs();
  expect([tui.memory.id, tui.heard]).toEqual([id, [`goes ${id}`]]);
});
