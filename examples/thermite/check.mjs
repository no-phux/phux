// Exercise the stack helper offline, without a provider account.
import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { fileURLToPath } from "node:url"
import { phuxConsole } from "./phux.js"

for (const invalid of [
  null, "auth", [], ["auth", "auth"], ["-n"], ["a.service"], ["a\nb"],
  ["a;id"], ["$(id)"], ["a".repeat(201)], [1], Array.from({ length: 33 }, (_, i) => `a${i}`),
]) {
  assert.throws(() => phuxConsole(invalid))
}

const config = phuxConsole(["auth", "auth-logs", "app-auth"])
const script = config.write_files.find(file => file.path === "/usr/local/libexec/phux-ops")
const unit = config.write_files.find(file => file.path === "/etc/systemd/system/phux-ops.service")
assert.match(unit.content, /^RestrictAddressFamilies=AF_UNIX$/m)
assert.match(unit.content, /^User=phuxops$/m)
execFileSync("sh", ["-n"], { input: script.content })

if (process.argv.includes("--linux")) {
  const dir = mkdtempSync(join(tmpdir(), "phux-console-"))
  try {
    const path = join(dir, "phux-ops")
    writeFileSync(path, script.content)
    execFileSync("bash", [fileURLToPath(new URL("./smoke.sh", import.meta.url)), path], { stdio: "inherit" })
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}
