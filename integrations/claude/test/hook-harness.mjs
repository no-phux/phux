// The hook-script harness: a fake `phux` and a driver that runs the plugin's
// lifecycle script against it, shared by this package's tests.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmod, mkdtemp, open, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = new URL("../", import.meta.url);
const script = fileURLToPath(new URL("../scripts/phux-hook.sh", import.meta.url));

/**
 * A fake `phux` that logs every argv line, answers the capability probe from
 * `FAKE_FEATURES`, stands in for `agent hook-payload` with the canned
 * `FAKE_FIELDS` line and for `agent hook-transcript` with `FAKE_TRANSCRIPT`
 * (the real helpers are pinned in the phux crate), and logs
 * whatever an `emit --data -` was fed on stdin. `agent show` changes nothing and
 * is not logged. With `FAKE_RECORD` that file holds the pane's record, and while
 * the file `FAKE_HANGS` is there no server answers. A phux old enough to lack the
 * helper is modelled by an empty `FAKE_FIELDS`.
 */
export async function fakePhux(temp) {
  const fake = join(temp, "phux");
  await writeFile(fake, `#!/bin/sh
[ "$1 \${2:-}" = "agent show" ] || printf '%s\\n' "$*" >> "$PHUX_TEST_LOG"
case "$1 \${2:-}" in
  "status --json") [ ! -e "\${FAKE_HANGS:-}" ] || exit 4
    printf '{"running":true,"features":%s%s}\\n' "\${FAKE_FEATURES:-[]}" "\${FAKE_STATUS:-}"; exit 0 ;;
  "agent show")
    kind=no_agent_record; [ ! -s "\${FAKE_RECORD:-}" ] || kind=agent_record
    printf '{"sources":[{"kind":"%s","observed":"%s"}]}\\n' "$kind" "$(cat "\${FAKE_RECORD:-/dev/null}" 2>/dev/null)"; exit 0 ;;
  "agent set")
    [ -n "\${FAKE_RECORD:-}" ] || exit 0
    shift 3; text=
    while [ "$#" -gt 0 ]; do text="$text,\\\\\\"\${1#--}\\\\\\":\\\\\\"$2\\\\\\""; shift 2; done
    printf %s "{\${text#,}}" > "$FAKE_RECORD"; exit 0 ;;
  "agent clear") [ -z "\${FAKE_RECORD:-}" ] || rm -f "$FAKE_RECORD"; exit 0 ;;
  "agent hook-payload") cat > /dev/null; [ -z "\${FAKE_FIELDS:-}" ] || printf '%s\\n' "$FAKE_FIELDS"; exit 0 ;;
  "agent session") [ "$3" != open ] || printf '%s\\n' "\${FAKE_SESSION:-}"; exit 0 ;;
  "agent hook-transcript") cat > /dev/null; [ -z "\${FAKE_TRANSCRIPT:-}" ] || printf '%s\\n' "$FAKE_TRANSCRIPT"; exit 0 ;;
  "ask --for-program") exit "\${FAKE_DIALOG:-0}" ;;
  "mail hook-context") [ -z "\${FAKE_MAIL:-}" ] || printf '%s\\n' "$FAKE_MAIL"; exit 0 ;;
esac
case "$*" in *"--data -") printf 'stdin:%s\\n' "$(cat)" >> "$PHUX_TEST_LOG" ;; esac
if [ "$1 \${2:-}" = "agent emit" ] && [ -n "\${FAKE_REFUSALS:-}" ]; then
  left=$(cat "$FAKE_REFUSALS")
  if [ "$left" -gt 0 ]; then
    printf '%s\\n' "$((left - 1))" > "$FAKE_REFUSALS"
    printf 'phux: agent emit: overflow: %s\\n' "\${FAKE_REFUSAL:-the server is upgrading; retry the append}" >&2
    exit 2
  fi
fi
exit 0
`);
  await chmod(fake, 0o755);
  return fake;
}

export async function driven(env, runs, hookScript = script, outputs = []) {
  const temp = await mkdtemp(join(tmpdir(), "phux-claude-hook-"));
  const log = join(temp, "argv.log");
  const fake = await fakePhux(temp);
  try {
    await writeFile(log, "");
    const lines = [];
    for (const [action, payload, extra] of runs) {
      // Disabled hooks may exit without reading. A prewritten input descriptor
      // preserves the real payload without a parent pipe-write/EPIPE race.
      const inputPath = join(temp, "payload.json");
      await writeFile(inputPath, payload);
      const input = await open(inputPath, "r");
      let output;
      try {
        output = execFileSync("sh", [hookScript, action], {
          cwd: root,
          env: { ...process.env, TMPDIR: temp, PHUX_AGENT_PHUX_BIN: fake, PHUX_TERMINAL_ID: "42", PHUX_TEST_LOG: log, ...env, ...extra },
          encoding: "utf8",
          stdio: [input.fd, "pipe", "pipe"],
        });
      } finally {
        await input.close();
      }
      if (outputs.length === 0) assert.equal(output, "", `${action} must print nothing back to Claude`);
      else assert.match(output, outputs.shift());
      lines.push((await readFile(log, "utf8")).trim().split("\n"));
      await writeFile(log, "");
    }
    return lines;
  } finally {
    await rm(temp, { recursive: true, force: true });
  }
}
