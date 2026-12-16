import { expect, test } from "bun:test";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ROOT } from "../lib/repo.ts";

test("a slow state sweep cannot block tests or overlap another sweep", async () => {
  const dir = mkdtempSync(join(tmpdir(), "runner-"));
  const root = join(dir, "phux-test-state");
  const runner = join(dir, "runner");
  const env = { TMPDIR: dir, PATH: `${dir}:${process.env["PATH"]}`, PHUX_SOCKET: "unset-me" };
  const old = new Date(Date.now() - 48 * 3600_000);
  const count = (file: string) => readFileSync(join(dir, file), "utf8").split("\n").length - 1;
  const waitFor = async (file: string, n: number) => {
    const deadline = Date.now() + 5000;
    while (Date.now() < deadline && count(file) < n) await Bun.sleep(10);
    expect(count(file)).toBe(n);
  };
  const run = async () => {
    const child = Bun.spawn(
      ["bash", runner, "--all", "sh", "-c", 'echo "$$:$PHUX_SOCKET:$XDG_STATE_HOME"; exit 17'],
      { env, stdout: "pipe", stderr: "pipe" },
    );
    const output = await new Response(child.stdout).text();
    expect(await new Response(child.stderr).text()).toBe("");
    expect(await child.exited).toBe(17);
    expect(output.startsWith(`${child.pid}::${root}/`)).toBe(true);
    return output.trim().slice(`${child.pid}::`.length);
  };

  try {
    // Force the sampled branch in a private copy. Count completed contenders
    // so the assertions never depend on a sleep racing a background process.
    const script = readFileSync(join(ROOT, "dev/test-env-runner.sh"), "utf8");
    writeFileSync(runner, script.replace("RANDOM % 64", "0"));
    writeFileSync(join(dir, "done"), "");
    writeFileSync(join(dir, "scans"), "");
    writeFileSync(
      join(dir, "python3"),
      `#!/bin/sh
"${Bun.which("python3")}" "$@"
echo done >> "$TMPDIR/done"
`,
      { mode: 0o755 },
    );
    writeFileSync(
      join(dir, "find"),
      `#!/bin/bash
echo scan >> "$TMPDIR/scans"
for ((i=0; i<200; i++)); do
  [ -f "$TMPDIR/go" ] && exec "${Bun.which("find")}" "$@"
  sleep 0.05
done
`,
      { mode: 0o755 },
    );
    mkdirSync(join(root, "expired"), { recursive: true });
    utimesSync(join(root, "expired"), old, old);
    const first = await run();
    await waitFor("scans", 1);
    // Simulate a scan running past its cooldown even as new callers arrive.
    utimesSync(join(root, ".prune"), old, old);
    const states = await Promise.all(Array.from({ length: 4 }, run));
    expect(new Set([first, ...states]).size).toBe(5);
    await waitFor("done", 4);
    expect(count("scans")).toBe(1);
    writeFileSync(join(dir, "go"), "");
    await waitFor("done", 5);
    expect(existsSync(join(root, "expired"))).toBe(false);
    for (const state of [first, ...states]) expect(existsSync(state)).toBe(true);
    await run();
    await waitFor("done", 6);
    await run();
    await waitFor("done", 7);
    expect(count("scans")).toBe(2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 20_000);
