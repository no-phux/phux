// Lints the Blood files that opencode has just written, and gives the findings back with the tool's answer.
import { homedir } from "node:os";
import { join, resolve } from "node:path";

/** opencode's service does not have the shell's PATH, so mise's programs are named here. */
const PATH = `${process.env["PATH"] ?? ""}:${join(homedir(), ".local/share/mise/shims")}`;

type Content = string | readonly unknown[] | undefined;

interface Written {
  readonly tool: string;
  readonly input: unknown;
  readonly status: "completed" | "error";
  result: { readonly content?: Content; readonly output?: unknown };
}

interface Context {
  readonly location: { readonly directory: string };
  readonly tool: { hook(name: "execute.after", run: (event: Written) => Promise<void>): Promise<unknown> };
}

/** The Blood files that a call of `write`, `edit` or `patch` names. */
function bloodFiles({ tool, input }: Written): string[] {
  if (!["write", "edit", "patch"].includes(tool)) return [];
  const values = typeof input === "string" ? [input] : Object.values(input ?? {});
  const texts = values.filter((value) => typeof value === "string");
  const path = (input as { path?: unknown } | null)?.path;
  const named =
    tool === "patch"
      ? texts.flatMap((text) => [...text.matchAll(/^\*\*\* (?:Add File|Update File|Move to): (.+)$/gm)].map((m) => m[1]))
      : [path];
  return named.filter((file) => typeof file === "string" && file.endsWith(".blood")) as string[];
}

async function findings(directory: string, file: string): Promise<string> {
  const command = ["bun", "tools/main.ts", "blood-lint", "--written", resolve(directory, file)];
  try {
    const run = Bun.spawn(command, {
      cwd: join(import.meta.dir, "../.."),
      env: { ...process.env, PATH },
      stdout: "ignore",
      stderr: "pipe",
    });
    const said = await new Response(run.stderr).text();
    return (await run.exited) === 2 ? said : "";
  } catch {
    // Without bun nothing is linted here; CI does it.
    return "";
  }
}

function parts({ content, output }: Written["result"]): readonly unknown[] {
  if (Array.isArray(content)) return content;
  const text = content ?? (typeof output === "string" ? output : JSON.stringify(output ?? ""));
  return [{ type: "text", text }];
}

export default {
  id: "phux.blood-lint",
  async setup({ location, tool }: Context) {
    await tool.hook("execute.after", async (event) => {
      if (event.status !== "completed") return;
      let said = "";
      for (const file of bloodFiles(event)) said += await findings(location.directory, file);
      if (said === "") return;
      const note = { type: "text", text: `blood lint:\n${said}` };
      event.result = { ...event.result, content: [note, ...parts(event.result)] };
    });
  },
};
