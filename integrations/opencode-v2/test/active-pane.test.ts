import { expect, test } from "bun:test";

import { PhuxError } from "../../runtime/src/errors.js";
import type { FreshSession } from "../../runtime/src/adapter.js";
import type { AgentPane } from "../../runtime/src/schemas.js";
import { ActivePane } from "../src/active-pane.js";
import type { OpenCodeLifecycleAdapter } from "../src/lifecycle.js";

interface Session { block: string; provider: string; native_id: string | null; fresh?: FreshSession }

const fresh = (id: string, directory = "/work"): FreshSession =>
  ({ id, directory, agent: "build", model: { provider: "here", id: "m" } });
const refuses = (code: string) => new PhuxError("command_failed", code, { cliError: { error: { code } } });

const permission = { id: "per_1", data: { kind: "permission", id: "per_1", question: "bash: ls" } };

const unanswered = () => new PhuxError("timeout", "phux did not answer");
const gone = () => new PhuxError("command_failed", "gone", { cliError: { error: { code: "no_such_target" } } });

/** A phux with one pane, whose next calls can be made to fail before or after they were done. */
class Phux {
  readonly calls: string[] = [];
  readonly errors: unknown[] = [];
  sessions: Session[] = [];
  record: string | undefined;
  /** Why it takes no session that is to begin. */
  tooOld: string | undefined;
  /** For each of the next calls: it fails, and whether it was done all the same. */
  readonly fails: ("before" | "after")[] = [];
  /** What `phux ask --wait` asks now, and how it ends. */
  asked: { question: string; suggestions: readonly string[] | undefined; ends: (answer: string | Error) => void } | undefined;
  private blocks = 2;

  add(native_id: string, provider = "opencode"): Session {
    const session = { block: `@${++this.blocks}`, provider, native_id };
    this.sessions.push(session);
    return session;
  }

  private async do<T>(call: string, act: () => T): Promise<T> {
    this.calls.push(call);
    const fails = this.fails.shift();
    if (fails === "before") throw unanswered();
    const done = act();
    if (fails === "after") throw unanswered();
    return done;
  }

  private find(block: string): Session {
    const session = this.sessions.find((one) => one.block === block);
    if (session === undefined) throw gone();
    return session;
  }

  private named(block: string): string | undefined {
    const session = this.sessions.find((one) => one.block === block);
    return session?.native_id ?? session?.fresh?.id;
  }

  /** As `phux agent show` does, it names a session only when it is the only one. */
  private pane(): AgentPane {
    const [only] = this.sessions.length === 1 ? this.sessions : [];
    const session = only === undefined ? null : { resource: only.block, provider: only.provider, native_id: only.native_id };
    const sources = this.record === undefined ? [] : [{ kind: "agent_record", signal: "", confidence: 1, observed: this.record }];
    return { terminal: "@2", sources, agent_session: session } as unknown as AgentPane;
  }

  readonly cli: OpenCodeLifecycleAdapter = {
    agentShow: () => this.do("look", () => ({ schema_version: 1, agents: [this.pane()] })),
    agentSet: (_, record) => this.do(`name ${record.session}`, () => { this.record = JSON.stringify(record); return record; }),
    agentClear: () => this.do("unname", () => { this.record = undefined; }),
    agentSessionOpen: (parent, { provider, nativeId = null, fresh }) =>
      this.do(fresh === undefined ? `open ${nativeId}` : `offer ${fresh.id} in ${fresh.directory}`, () => {
        if (fresh !== undefined && this.tooOld !== undefined) throw refuses(this.tooOld);
        const session = Object.assign(this.add("", provider), { native_id: nativeId }, fresh && { fresh });
        return { schema_version: 1, resource: session.block, parent, provider, native_id: nativeId };
      }),
    agentEmit: (block, type) => this.do(`${type} ${this.named(block)}`, () => {
      const session = this.find(block);
      session.native_id ??= session.fresh?.id ?? null;
      return { schema_version: 1, resource: block, seq: 1, ts_ms: 1, type };
    }),
    agentSessionClose: (block) => this.do(`close ${this.named(block)}`, () => {
      this.sessions.splice(this.sessions.indexOf(this.find(block)), 1);
      return { resource: block, closed: true };
    }),
    askAndWait: (_, question, { id, suggestions, signal } = {}) => new Promise((resolve, reject) => {
      this.calls.push(`asks ${id}`);
      const ends = (answer: string | Error): void => {
        this.asked = undefined;
        if (typeof answer === "string") resolve(answer);
        else reject(answer);
      };
      signal?.addEventListener("abort", () => {
        if (this.asked?.ends !== ends) return;
        this.calls.push(`takes back ${id}`);
        ends(new Error("aborted"));
      });
      this.asked = { question, suggestions, ends };
    }),
  };

  tui(): ActivePane {
    return new ActivePane({
      cli: this.cli, target: "@2", onError: (error) => this.errors.push(error), wait: async () => {}, loadedAgainWithinMs: 20,
    });
  }

  get shown(): (string | null)[] {
    return this.sessions.map((session) => session.native_id);
  }
}

test("a pane belongs only to the session on the screen, also an idle one", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.show("first");
  await pane.settled();
  pane.asks("second", permission);
  pane.show("first", "working");
  pane.asks("first", permission);
  await pane.settled();
  pane.show("second");
  await pane.settled();
  pane.show(undefined);
  await pane.dispose();
  expect(phux.calls).toEqual([
    "look", "open first", "name opencode:first", "stop first", "prompt first", "ask first",
    "close first", "open second", "name opencode:second", "stop second",
    "close second", "look", "unname",
  ]);
  expect([phux.shown, phux.record, phux.errors]).toEqual([[], undefined, []]);
});

test("sessions that were only passed by are not told", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.show("first");
  pane.show("second", "working");
  pane.asks("second", permission);
  pane.show("third");
  await pane.settled();
  expect(phux.calls).toEqual(["look", "open third", "name opencode:third", "stop third"]);
});

test("what is on the screen is told however often phux does not answer", async () => {
  // Each call of a switch fails once, before or after it was done.
  for (const how of ["before", "after"] as const) {
    for (let at = 0; at < 8; at += 1) {
      const phux = new Phux();
      const pane = phux.tui();
      pane.show("first");
      await pane.settled();
      phux.fails.push(...Array.from({ length: at }, () => undefined as never), how, how);
      pane.show("second", "working");
      await pane.settled();
      expect([how, at, phux.shown]).toEqual([how, at, ["second"]]);
      expect(phux.record).toContain("opencode:second");
      expect(phux.calls.at(-1)).toBe("prompt second");
      pane.show(undefined);
      await pane.settled();
      expect([phux.shown, phux.record]).toEqual([[], undefined]);
      expect(phux.errors.length).toBeLessThan(3);
    }
  }
});

test("a session closed by somebody else is opened again with what it does", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.show("first", "working");
  await pane.settled();
  phux.sessions = [];
  pane.asks("first", permission);
  await pane.settled();
  expect(phux.calls.slice(-4)).toEqual(["ask undefined", "look", "open first", "ask first"]);
  expect(phux.shown).toEqual(["first"]);
});

test("a TUI that was killed here leaves nothing to the next one", async () => {
  const phux = new Phux();
  phux.add("old");
  phux.record = JSON.stringify({ name: "opencode", kind: "opencode", session: "opencode:old" });
  const pane = phux.tui();
  pane.show(undefined);
  await pane.settled();
  expect([phux.shown, phux.record]).toEqual([[], undefined]);

  // That of another agent is none of its business.
  const other = new Phux();
  other.add("its", "claude");
  other.record = JSON.stringify({ name: "claude", kind: "claude" });
  const its = other.tui();
  its.show(undefined);
  await its.settled();
  expect(other.calls).toEqual(["look"]);
});

test("a plugin that is loaded again goes on with the same session", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.show("first");
  // The last one may still be telling.
  pane.unload();
  const next = phux.tui();
  next.show("first", "working");
  await next.settled();
  await Bun.sleep(40);
  expect(phux.calls).toEqual([
    "look", "open first", "name opencode:first", "stop first", "look", "prompt first",
  ]);

  // One that is not loaded again reports nothing any more.
  next.unload();
  await Bun.sleep(40);
  expect([phux.shown, phux.record]).toEqual([[], undefined]);
});

test("a phux that hangs holds a TUI that leaves up for a moment only", async () => {
  const phux = new Phux();
  const cli = { ...phux.cli, agentShow: () => new Promise<never>(() => {}) };
  const pane = new ActivePane({ cli, target: "@2" });
  pane.show("first");
  const begun = Date.now();
  await pane.dispose();
  expect(Date.now() - begun).toBeLessThan(1_500);
});

test("a TUI that has left does not try again: the pane may be another one's", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.show("first");
  await pane.settled();
  phux.fails.push("before");
  await pane.dispose();
  expect(phux.calls.at(-1)).toBe("close first");
});

test("the next session is offered at the first screen, and is the same block once it begins", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.offer(fresh("next"));
  await pane.settled();
  // The pane is nobody's, and nothing was said.
  expect(phux.calls).toEqual(["look", "offer next in /work"]);
  expect([phux.shown, phux.record]).toEqual([[null], undefined]);
  const [{ block } = { block: "none" }] = phux.sessions;
  pane.offer(fresh("next"));
  pane.show("next", "working");
  await pane.settled();
  expect(phux.calls.slice(2)).toEqual(["name opencode:next", "prompt next"]);
  expect([phux.shown, phux.sessions[0]?.block]).toEqual([["next"], block]);

  // `/new`, and then the person is first there.
  pane.offer(fresh("third"));
  await pane.settled();
  pane.show("its own", "working");
  await pane.settled();
  expect(phux.calls.slice(4)).toEqual([
    "close next", "offer third in /work", "look", "unname",
    "close third", "open its own", "name opencode:its own", "prompt its own",
  ]);
});

test("what begins it is told again when that changes", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.offer(fresh("next"));
  await pane.settled();
  pane.offer(fresh("next", "/other"));
  await pane.settled();
  pane.offer(undefined);
  await pane.settled();
  expect(phux.calls).toEqual(["look", "offer next in /work", "close next", "offer next in /other", "close next"]);
  expect(phux.errors).toEqual([]);
});

test("a phux that is too old for that is asked once, and hears of sessions as before", async () => {
  for (const why of ["usage_error", "unsupported_server"]) {
    const phux = new Phux();
    phux.tooOld = why;
    const pane = phux.tui();
    pane.offer(fresh("next"));
    await pane.settled();
    pane.offer(fresh("next", "/other"));
    await pane.settled();
    pane.show("first");
    await pane.settled();
    expect(phux.calls).toEqual(["look", "offer next in /work", "open first", "name opencode:first", "stop first"]);
    expect(phux.errors).toEqual([]);
  }
});

test("a plugin that is loaded again at the first screen offers anew", async () => {
  const phux = new Phux();
  const pane = phux.tui();
  pane.offer(fresh("next"));
  await pane.settled();
  pane.unload();
  const next = phux.tui();
  next.offer(fresh("next"));
  await next.settled();
  await Bun.sleep(40);
  expect(phux.calls).toEqual(["look", "offer next in /work", "look", "close next", "offer next in /work"]);
  expect(phux.shown).toEqual([null]);
});

/** A pane that works and then asks something that phux can answer. */
async function asking(phux: Phux) {
  const answers: string[] = [];
  const pane = phux.tui();
  pane.show("first", "working");
  const question = {
    id: "frm_1", data: { kind: "question", id: "frm_1", question: "Which?", suggestions: ["Teal", "Amber"] },
    answer: async (text: string) => { answers.push(text); },
  };
  pane.asks("first", question);
  await pane.settled();
  return { pane, question, answers };
}

test("a question is answered in phux, and OpenCode gets the answer", async () => {
  const phux = new Phux();
  const { pane, question, answers } = await asking(phux);
  expect(phux.asked).toMatchObject({ question: "Which?", suggestions: ["Teal", "Amber"] });
  // It is the same one, however often the screen changes.
  pane.asks("first", { ...question });
  phux.asked?.ends("Amber");
  await Bun.sleep(0);
  expect(answers).toEqual(["Amber"]);
  pane.asks("first", undefined);
  await pane.settled();
  expect(phux.calls.slice(3)).toEqual(["prompt first", "ask first", "asks frm_1", "prompt first"]);
  expect(phux.errors).toEqual([]);
});

test("a question that is over in OpenCode, or no more on the screen, is taken back", async () => {
  const ends: ((pane: ActivePane) => unknown)[] = [
    (pane) => pane.asks("first", undefined), (pane) => pane.show("second"), (pane) => pane.unload(), (pane) => pane.dispose(),
  ];
  for (const end of ends) {
    const phux = new Phux();
    const { pane, answers } = await asking(phux);
    await end(pane);
    await pane.settled();
    expect(phux.calls).toContain("takes back frm_1");
    expect([phux.asked, answers, phux.errors]).toEqual([undefined, [], []]);
  }
});

test("a question that phux cannot ask stays told, to be answered in the pane", async () => {
  const phux = new Phux();
  const { pane } = await asking(phux);
  phux.asked?.ends(refuses("usage_error"));
  await Bun.sleep(0);
  await pane.settled();
  expect(phux.calls.slice(-2)).toEqual(["asks frm_1", "ask first"]);
  expect(phux.errors).toHaveLength(1);
});
