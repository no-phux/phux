import assert from "node:assert/strict";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { driven } from "./hook-harness.mjs";

test("hooks report nothing to a phux of another protocol major, and Claude's person is told", async () => {
  const speaking = (major) => ({
    FAKE_FEATURES: '["resource_kinds"]', FAKE_FIELDS: "sess-1 Stop - - 0 - -",
    FAKE_STATUS: `,\n  "client_protocol": {\n    "major": ${major},\n    "minor": 0\n  }`,
  });
  const arms = ["start", "blocked", "clear"].map((arm) => [arm, "{}"]);
  const asked = [["status --json"], ["status --json"], ["status --json"]];
  for (const [major, says] of [[3, "claude plugin update phux@phux"], [0, "phux update"]]) {
    // Only a `systemMessage`, which Claude shows to the person and not the model.
    const told = new RegExp(`^\\{"systemMessage":"[^"]*needs updating[^"]*\`${says}\`[^"]*"\\}\\n$`);
    assert.deepEqual(await driven(speaking(major), arms, undefined, [told, /^$/, /^$/]), asked);
    // Updated under a running Claude: the next hook says it, and only that one.
    const running = ["working", "tool-start", "done", "clear"].map((arm) => [arm, "{}"]);
    const runs = await driven(speaking(major), running, undefined, [told, /^$/, /^$/, /^$/]);
    assert.deepEqual(runs, running.map(() => ["status --json"]));
    // Pane 42 of another server is another pane.
    const servers = ["/run/a.sock", "/run/b.sock", "/run/a.sock"];
    const elsewhere = servers.map((socket) => ["working", "{}", { PHUX_SOCKET: socket }]);
    await driven(speaking(major), elsewhere, undefined, [told, told, /^$/]);
    const grok = fileURLToPath(new URL("../../grok/scripts/phux-hook.sh", import.meta.url));
    assert.deepEqual(await driven(speaking(major), arms, grok), asked);
  }
  const [first] = await driven(speaking(1), [["start", "{}"]]);
  assert.ok(first.length > 1, "this major is reported to");
  // A 2.0 server names no features, and keeps the sessions all the same.
  const [second] = await driven({ ...speaking(2), FAKE_FEATURES: "[]" }, [["start", "{}"]]);
  assert.deepEqual(second, first);
});
