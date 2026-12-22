import assert from "node:assert/strict";
import { chmodSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { confirmOwnPane } from "../src/own-pane.js";

test("the pane is dropped only when phux says this process is not in it", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "phux-own-pane-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const phux = (answer: string, status = 0) => {
    const path = join(dir, "phux");
    writeFileSync(path, `#!/bin/sh\n[ "$*" = "status --json" ] || exit 9\ncat <<'END'\n${answer}\nEND\nexit ${status}\n`);
    chmodSync(path, 0o755);
    return path;
  };
  const env = { PATH: "/usr/bin:/bin", PHUX_TERMINAL_ID: "3053", OTHER: "kept" };
  const problems: string[] = [];
  const confirm = (executable: string) => confirmOwnPane(env, { executable, onProblem: (problem) => problems.push(problem) });

  // Confirmed, an older phux, no server, garbage, and no phux at all.
  for (const [answer, status] of [['{"running":true}', 0], ['{"running":false}', 1], ["", 1], ["no", 0], ["null", 0]] as const) {
    assert.equal(confirm(phux(answer, status)), env, answer);
  }
  assert.equal(confirm(join(dir, "absent")), env);
  assert.deepEqual(problems, []);

  assert.deepEqual(confirm(phux('{"pane_problem":"it left @3053"}')), { PATH: "/usr/bin:/bin", OTHER: "kept" });
  assert.equal(problems.length, 1);
  assert.match(problems[0]!, /it left @3053.*PHUX_AGENT_ADDRESS/);

  // Outside a pane there is nothing to ask.
  const outside = { PATH: "/usr/bin:/bin" };
  assert.equal(confirmOwnPane(outside, { executable: phux('{"pane_problem":"x"}') }), outside);
});
