import type { Plugin } from "@opencode/plugin/tui";
import { randomBytes } from "node:crypto";

import type { FreshSession } from "../../runtime/src/adapter.js";

export type Context = Parameters<Parameters<typeof Plugin.define>[0]["setup"]>[0];

/** What a pane is told of the TUI's screen. */
export interface Shows {
  show(sessionID: string | undefined, state: "idle" | "working"): void;
  offer(fresh: FreshSession | undefined): void;
}

/** As long as those that OpenCode makes, and never one that it has made. */
const newID = (): string => `ses_${randomBytes(13).toString("hex")}`;

/**
 * Follows the TUI's screen, and lets a chat begin at the first one.
 *
 * OpenCode has no session before the first message. So the next one gets its id here, and phux is
 * told of it with what the TUI would begin it with. When a chat says the first thing, phux makes that very
 * session, and the TUI goes there. When the person does, OpenCode picks an id of its own, and this
 * one was never made.
 *
 * Returns what to run whenever something of this changes: it reads OpenCode's state and hears no
 * events, so nothing is missed.
 */
export function firstScreen(ctx: Context, pane: Shows): () => void {
  // It outlasts this plugin when OpenCode loads it again, but not the TUI.
  const [next, change] = ctx.storage.memory("next-session", { initial: { id: "" } });
  const pick = (): void => change((draft) => { draft.id = newID(); });
  const { session } = ctx.data;
  if (next.id === "") pick();
  else {
    // It may have been made while no plugin was there to hear of it.
    const { id } = next;
    ctx.client.session.get({ sessionID: id }).then(() => session.sync(id)).catch(() => {});
  }
  return () => {
    const route = ctx.ui.router.current();
    const { id } = next;
    const isMade = session.get(id) !== undefined;
    // Such a page covers what was there, and that is there again after it.
    if (route.type === "plugin") return;
    if (route.type === "session") {
      pane.show(route.sessionID, session.status(route.sessionID) === "running" ? "working" : "idle");
      if (!isMade) return;
      if (route.sessionID !== id) {
        // Both began one at the same moment, and the person stays where they are.
        ctx.ui.tabs.open(id);
        ctx.ui.toast.show({ sessionID: id, message: "The chat began a session of its own." });
      }
      return pick();
    }
    if (isMade) return ctx.ui.router.navigate({ type: "session", sessionID: id });
    pane.offer(begins(ctx, id));
  };
}

/** What the TUI would begin a session with now, or nothing when it could not either. */
function begins(ctx: Context, id: string): FreshSession | undefined {
  const { directory, workspaceID } = ctx.location ?? ctx.data.location.default();
  const model = ctx.ui.model.current();
  // Which one the person has turned to, only OpenCode knows. The chat names the one that will run.
  const agents = ctx.data.location.agent.list(ctx.location);
  const agent = agents?.find((one) => one.mode !== "subagent" && !one.hidden);
  if (model === undefined || agent === undefined || workspaceID !== undefined) return undefined;
  const { providerID: provider, modelID, variant } = model;
  return {
    id, directory, agent: agent.id,
    model: { provider, id: modelID, ...(variant !== undefined && { variant }) },
  };
}
