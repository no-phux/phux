/** @jsxImportSource @opentui/solid */
import { Plugin, usePlugin } from "@opencode/plugin/tui";
import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";

import { PhuxCli } from "../../runtime/src/adapter.js";
import { ActivePane } from "./active-pane.js";
import { firstScreen } from "./first-screen.js";
import { openCodeMail } from "./mail.js";
import { confirmOwnPane } from "../../runtime/src/own-pane.js";
import { reportOnce, setIntegrationUpdate } from "../../runtime/src/version-gate.js";
import { parentPane } from "./parent.js";

/** The pane's identity belongs to the TUI process, never to the shared service. */
export default Plugin.define({
  id: "phux.tui",
  setup(ctx) {
    if (process.env.PHUX_AGENT_REPORTING === "0") return;
    setIntegrationUpdate("opencode plugin add @phux/opencode@blood");
    const env = confirmOwnPane(process.env, {
      onProblem: (problem) => console.error(`phux OpenCode: ${problem}`),
    });
    if (env.PHUX_AGENT_REPORTING === "0") return;
    const report = reportOnce((error) => console.error("phux OpenCode:", error));
    const parent = parentPane(env.PHUX_TERMINAL_ID);
    if (parent === null) return;

    const active = new ActivePane({ cli: new PhuxCli({ env }), target: parent, onError: report });
    let visibleSession: string | undefined;
    // Mail goes to the session this TUI shows, never into its terminal.
    const mail = openCodeMail({
      sessions: ctx.client.session,
      visibleSession: () => visibleSession,
      env,
      onError: report,
    });
    const removeSlot = ctx.ui.slot({
      append: "app",
      render: () => {
        createEffect(firstScreen(ctx, active));
        createEffect(() => {
          const route = ctx.ui.router.current();
          const sessionID = route.type === "session" ? route.sessionID : undefined;
          visibleSession = sessionID;
          // It is started again when a turn begins or ends, as it stops after repeated failures.
          if (sessionID !== undefined) ctx.data.session.status(sessionID);
          if (sessionID === undefined) mail.stop();
          else mail.start();
        });
        return null!;
      },
    });
    // Show this session's phux-spawned terminals in the left sidebar so they
    // stay grouped with the session that owns them instead of becoming an
    // undifferentiated wall in the pane inventory.
    const removeSidebar = ctx.ui.slot({
      append: "sidebar.content",
      render: (input) => <PhuxSidebar sessionID={input.sessionID} />,
    });
    // OpenCode's question tool asks with a form.
    const stopAsks = [
      ctx.data.on("permission.asked", ({ data }) => active.ask(data.sessionID, data.id)),
      ctx.data.on("permission.replied", ({ data }) => active.answered(data.sessionID, data.requestID)),
      ctx.data.on("form.created", ({ data: { form } }) => active.ask(form.sessionID, form.id)),
      ctx.data.on("form.replied", ({ data }) => active.answered(data.sessionID, data.id)),
      ctx.data.on("form.cancelled", ({ data }) => active.answered(data.sessionID, data.id)),
    ];

    return async () => {
      mail.stop();
      for (const stop of stopAsks) stop();
      removeSlot();
      removeSidebar();
      // Only at the end of the TUI itself is its screen gone by now.
      if (ctx.renderer.isDestroyed) await active.dispose();
      else active.unload();
    };
  },
});

function ownedTargets(ctx: any, sessionID: string): string[] {
  const found = new Set<string>();
  let messages: any[] = [];
  try {
    messages = ctx.data.session.message.list(sessionID) ?? [];
  } catch {
    messages = [];
  }
  for (const message of messages) {
    if (message?.type !== "assistant") continue;
    for (const part of message.content ?? []) {
      if (part?.type !== "tool" || part?.name !== "phux_spawn") continue;
      const state = part.state;
      if (state?.status !== "completed" && state?.status !== "running") continue;
      const target = state?.metadata?.target;
      if (typeof target === "string" && target.trim().length > 0) found.add(target);
      else {
        // Fall back to scanning the rendered text for a target selector.
        const text = (state?.content ?? []).map((c: any) => c?.text ?? "").join(" ");
        const match = text.match(/target\s*=\s*([@/\w-]+)/);
        if (match) found.add(match[1]);
      }
    }
  }
  return [...found];
}

function PhuxSidebar(props: { sessionID: string }) {
  const ctx = usePlugin();
  const [targets, setTargets] = createSignal<string[]>([]);
  const refresh = () => setTargets(ownedTargets(ctx, props.sessionID));
  onMount(() => {
    refresh();
    const timer = setInterval(refresh, 2000);
    onCleanup(() => clearInterval(timer));
  });
  return (
    <Show when={targets().length > 0}>
      <box flexDirection="column" marginTop={1}>
        <text>Phux terminals</text>
        <For each={targets()}>
          {(target) => <text>{target}</text>}
        </For>
      </box>
    </Show>
  );
}

// createEffect imported above.
