// What the hooks of Codex tell of a conversation.
import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { driven } from "./hook-harness.mjs";

test("Codex tells what was said as Claude does, and PHUX_AGENT_TRANSCRIPT=0 opts out", async () => {
  const hookScript = fileURLToPath(new URL("../../codex/scripts/phux-hook.sh", import.meta.url));
  const entry = '{"provider":"codex","schema":"phux.transcript/v1","entry":{"id":"user-1","role":"user","text":"PROMPT-MARKER","truncated":false,"final":true}}';
  const env = { FAKE_FEATURES: '["resource_kinds"]', FAKE_FIELDS: "sess-1 Event Bash - 13 - -", FAKE_TRANSCRIPT: entry };
  const runs = ["working", "tool-start", "tool-end", "done"].map((arm) => [arm, '{"prompt":"PROMPT-MARKER"}']);
  const [working, toolStart, toolEnd, done] = await driven(env, runs, hookScript);
  const told = ["agent emit @42 --type provider_raw --data -", `stdin:${entry}`];
  assert.deepEqual(working.slice(-2), told);
  assert.deepEqual(toolEnd.slice(-2), told);
  assert.deepEqual(done.slice(-3), [...told, "agent emit @42 --type stop"]);
  assert.ok(toolStart.every((line) => !line.includes("transcript")));
  for (const lines of await driven({ ...env, PHUX_AGENT_TRANSCRIPT: "0" }, runs, hookScript)) {
    assert.ok(lines.every((line) => !line.includes("transcript") && !line.includes("provider_raw")), `${lines}`);
  }
});
