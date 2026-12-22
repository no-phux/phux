import { expect, test } from "bun:test";

import mcp from "../../../integrations/codex/.mcp.json";

// Codex starts an MCP server with a bare environment plus this list, so a
// variable missing here is one phux never sees there. These decide who the
// agent speaks as (crates/phux-client/src/own_pane): without the tmux pair, an
// agent in tmux in a pane is taken for one that left the pane.
test("codex hands phux every variable that says which pane it is in", () => {
  for (const name of [
    "PHUX_AGENT_ADDRESS",
    "PHUX_TERMINAL_ID",
    "PHUX_SOCKET",
    "TMUX",
    "TMUX_PANE",
  ]) {
    expect(mcp.mcpServers.phux.env_vars).toContain(name);
  }
});
