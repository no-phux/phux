// What Claude Code reports of itself (OSC 7501) while its dialogs are open:
//
//   bun capture.ts "$(readlink -f "$(command -v claude)")" > reports.jsonl
//
// It is the real program, but it talks to `model.ts` on its own machine, in a
// sandbox (bubblewrap) with an empty home and no network. So it needs no login
// and nothing of the person who runs it gets into the capture.
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

// The line to say, words of its dialog, and what is typed there.
const moments: [string, [string, string][]][] = [
  ["permission", [["Do you want to proceed?", "\r"]]],
  ["refusal", [["Do you want to proceed?", "\x1b"]]],
  ["question", [["Which one?", "\r"]]],
  ["dialog", [["Do you want to proceed?", "\r"], ["Go on?", "\x1b"]]],
]
const claude = process.argv[2]
if (!claude) throw new Error("which claude?")
const work = mkdtempSync(join(tmpdir(), "claude-reports-"))
const key = "sk-ant-api03-for-a-model-on-this-machine-alone"
const json = (file: string, value: unknown) => writeFileSync(join(work, file), JSON.stringify(value))
mkdirSync(join(work, "conf"))
mkdirSync(join(work, "home"))
json("conf/.claude.json", {
  hasCompletedOnboarding: true,
  theme: "dark",
  customApiKeyResponses: { approved: [key.slice(-20)], rejected: [] },
  projects: { "/work/home": { hasTrustDialogAccepted: true, hasCompletedProjectOnboarding: true } },
})
const events = ["UserPromptSubmit", "PreToolUse", "PermissionRequest", "Elicitation", "ElicitationResult", "PostToolUse", "PostToolUseFailure", "Stop"]
const hook = (event: string) => ({ type: "command", command: `echo "$(date +%s%3N) ${event}" >> /work/hooks` })
json("conf/settings.json", { hooks: Object.fromEntries(events.map((event) => [event, [{ matcher: "", hooks: [hook(event)] }]])) })
json("mcp.json", { mcpServers: { asker: { command: "/bun", args: ["/here/asker.ts"] } } })

const found: { at: number; line: Record<string, string> }[] = []
let shown = ""
const terminal = new Bun.Terminal({
  cols: 100,
  rows: 40,
  data(self, bytes) {
    const text = new TextDecoder().decode(bytes)
    for (const [, report = ""] of text.matchAll(/\x1b\]7501;([^\x07\x1b]*)/g)) {
      if (report !== "?") found.push({ at: Date.now(), line: { report } })
      else self.write("\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\")
    }
    if (text.includes("\x1b[c")) self.write("\x1b[?62;22c")
    // Words are apart by moves of the cursor, so blanks are left out.
    shown += text.replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b\[[0-9;?<>=]*[a-zA-Z]|\s/g, "")
  },
})
const env = {
  HOME: "/work/home", PATH: "/usr/bin:/bin", TERM: "xterm-256color", LANG: "C.UTF-8",
  CLAUDE_CONFIG_DIR: "/work/conf", ANTHROPIC_BASE_URL: "http://127.0.0.1:8199", ANTHROPIC_API_KEY: key,
  DISABLE_AUTOUPDATER: "1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1", ENABLE_TOOL_SEARCH: "false",
}
const run = "/bun /here/model.ts & sleep 1; exec /claude --model haiku --mcp-config /work/mcp.json --strict-mcp-config --permission-mode default"
const box = [
  "--ro-bind", "/usr", "/usr", "--ro-bind", "/etc", "/etc",
  ...["bin", "lib", "lib64"].flatMap((dir) => ["--symlink", `usr/${dir}`, `/${dir}`]),
  "--tmpfs", "/tmp", "--dev", "/dev", "--proc", "/proc", "--bind", work, "/work", "--ro-bind", import.meta.dir, "/here",
  "--ro-bind", process.execPath, "/bun", "--ro-bind", claude, "/claude", "--unshare-all", "--die-with-parent", "--clearenv",
  ...Object.entries(env).flatMap(([name, value]) => ["--setenv", name, value]), "--chdir", "/work/home",
]
const program = Bun.spawn(["bwrap", ...box, "/bin/sh", "-c", run], { terminal })

const shows = async (words: string) => {
  for (const end = Date.now() + 20_000; !shown.includes(words.replace(/\s/g, "")); await Bun.sleep(50))
    if (Date.now() > end) throw new Error(`never: ${words}\n${shown.slice(-600)}`)
  await Bun.sleep(1500)
}
const type = (keys: string) => {
  shown = ""
  terminal.write(keys)
}
try {
  await shows("? for shortcuts")
  for (const [moment, dialogs] of moments) {
    found.push({ at: Date.now(), line: { moment } })
    type(`do ${moment}`)
    await Bun.sleep(500)
    terminal.write("\r")
    for (const [words, keys] of dialogs) {
      await shows(words)
      found.push({ at: Date.now(), line: { answered: words } })
      type(keys)
    }
    await Bun.sleep(4000)
  }
  for (const line of readFileSync(join(work, "hooks"), "utf8").trim().split("\n")) {
    const [at, hook = ""] = line.split(" ")
    found.push({ at: Number(at), line: { hook } })
  }
  const lines = found.sort((one, other) => one.at - other.at).map(({ line }) => JSON.stringify(line))
  process.stdout.write(`${lines.join("\n")}\n`)
} finally {
  program.kill()
  await program.exited
  rmSync(work, { recursive: true, force: true })
}
process.exit(0)
