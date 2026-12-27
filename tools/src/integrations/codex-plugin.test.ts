import { expect, test } from "bun:test";

import mcp from "../../../integrations/codex/.mcp.json";
import hooks from "../../../integrations/codex/hooks/hooks.json";

// Codex starts an MCP server with a bare environment plus this list, so a
// variable missing here is one phux never sees there. These decide who the
// agent speaks as (crates/phux-client/src/own_pane): without the tmux pair, an
// agent in tmux in a pane is taken for one that left the pane.
test("codex hands phux every variable that says which pane it is in", () => {
  for (const name of [
    "PHUX_AGENT_ADDRESS",
    "PHUX_TERMINAL_ID",
    "PHUX_TERMINAL_SERVER",
    "PHUX_SOCKET",
    "TMUX",
    "TMUX_PANE",
  ]) {
    expect(mcp.mcpServers.phux.env_vars).toContain(name);
  }
});

// Codex asks the person once to trust these.
test("codex tells phux what it does and which conversation it has", () => {
  const arms = Object.entries(hooks.hooks).map(([event, groups]) => {
    const [only, ...others] = groups.flatMap((group) => group.hooks);
    expect(others).toEqual([]);
    // More is cut to 3 s for these two, and the person is warned of it.
    expect(only?.timeout).toBe(["Interrupt", "SessionEnd"].includes(event) ? 3 : 5);
    return [event, only?.command];
  });
  const runs = (arm: string) => `exec sh "\${PLUGIN_ROOT}/scripts/phux-hook.sh" ${arm}`;
  expect(Object.fromEntries(arms)).toEqual({
    SessionStart: runs("start"),
    UserPromptSubmit: runs("working"),
    PreToolUse: runs("tool-start"),
    PostToolUse: runs("tool-end"),
    PermissionRequest: runs("blocked"),
    Stop: runs("done"),
    Interrupt: runs("done"),
    SessionEnd: runs("clear"),
  });
});
