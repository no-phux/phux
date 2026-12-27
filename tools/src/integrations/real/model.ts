// A model that answers "say WORD" with "ANSWER WORD" and runs a script when it
// is told "run NAME", in the three ways that the agents ask one.

export const MODEL_PORT = 8199;

interface Tool {
  readonly name?: string;
  readonly function?: { readonly name: string; readonly parameters?: Schema };
  readonly input_schema?: Schema;
  readonly parameters?: Schema;
}
interface Schema {
  readonly properties?: Record<string, { readonly type?: string }>;
}
interface Message {
  readonly role?: string;
  readonly type?: string;
}
interface Request {
  readonly messages?: Message[];
  readonly input?: Message[] | string;
  readonly tools?: Tool[];
  readonly stream?: boolean;
}
interface Call {
  readonly name: string;
  readonly args: object;
}
/** What it does next: say something, or call the tool that runs commands. */
interface Turn {
  readonly id: number;
  readonly text: string;
  readonly call: Call | undefined;
}

const SHELLS = new Set(["Bash", "bash", "shell", "exec_command", "run_terminal_command"]);
const nameOf = (tool: Tool) => tool.name ?? tool.function?.name ?? "";

/** All text in a message, whatever it is wrapped in. */
function textsIn(value: unknown): string[] {
  if (typeof value === "string") return [value];
  if (Array.isArray(value)) return value.flatMap(textsIn);
  if (value === null || typeof value !== "object") return [];
  const part = value as { text?: unknown; content?: unknown; output?: unknown };
  return textsIn(part.text ?? part.content ?? part.output);
}

function shellCall(tools: readonly Tool[], script: string): Call | undefined {
  const tool = tools.find((one) => SHELLS.has(nameOf(one)));
  if (tool === undefined) return undefined;
  const schema = tool.input_schema ?? tool.parameters ?? tool.function?.parameters;
  const fields = schema?.properties ?? {};
  const field = "cmd" in fields ? "cmd" : "command";
  const args = {
    [field]: `sh /work/${script}`,
    ...("description" in fields && { description: script }),
  };
  return { name: nameOf(tool), args };
}

let turns = 0;
function turnOf(request: Request): Turn {
  const all = request.messages ?? request.input ?? [];
  const messages = typeof all === "string" ? [{ content: all }] : all;
  const before = messages.findLastIndex(
    (one: Message) => one.role === "assistant" || one.type === "function_call",
  );
  const fresh = messages.slice(before + 1);
  const words = fresh.flatMap(textsIn).join("\n");
  const ran = /tool_result|function_call_output|"role":"tool"/.test(JSON.stringify(fresh));
  const script = ran ? undefined : /\brun (asked|nested)\s*$/m.exec(words)?.[1];
  return {
    id: ++turns,
    text: `ANSWER ${[...words.matchAll(/\bsay (\w+)\s*$/gm)].at(-1)?.[1] ?? "done"}`,
    call: script === undefined ? undefined : shellCall(request.tools ?? [], script),
  };
}

interface Event {
  readonly type?: string;
  readonly [field: string]: unknown;
}

const events = (all: readonly Event[]) =>
  new Response(
    all
      .map(
        (one) =>
          `${one.type === undefined ? "" : `event: ${one.type}\n`}data: ${JSON.stringify(one)}\n\n`,
      )
      .join(""),
    { headers: { "content-type": "text/event-stream" } },
  );

/** Anthropic Messages. */
function messages({ id, text, call }: Turn, isStream: boolean): Response {
  const usage = { input_tokens: 10, output_tokens: 5 };
  const message = { id: `msg_${id}`, type: "message", role: "assistant", model: "m", usage };
  if (!isStream) {
    return Response.json({
      ...message,
      stop_reason: "end_turn",
      content: [{ type: "text", text }],
    });
  }
  const block =
    call === undefined
      ? { type: "text", text: "" }
      : { type: "tool_use", id: `toolu_${id}`, name: call.name, input: {} };
  const delta =
    call === undefined
      ? { type: "text_delta", text }
      : { type: "input_json_delta", partial_json: JSON.stringify(call.args) };
  return events([
    { type: "message_start", message: { ...message, content: [], stop_reason: null } },
    { type: "content_block_start", index: 0, content_block: block },
    { type: "content_block_delta", index: 0, delta },
    { type: "content_block_stop", index: 0 },
    {
      type: "message_delta",
      delta: { stop_reason: call === undefined ? "end_turn" : "tool_use" },
      usage,
    },
    { type: "message_stop" },
  ]);
}

/** OpenAI Responses. */
function responses({ id, text, call }: Turn): Response {
  const item =
    call === undefined
      ? {
          type: "message",
          id: `msg_${id}`,
          role: "assistant",
          status: "completed",
          content: [{ type: "output_text", text, annotations: [] }],
        }
      : {
          type: "function_call",
          id: `fc_${id}`,
          call_id: `call_${id}`,
          name: call.name,
          arguments: JSON.stringify(call.args),
          status: "completed",
        };
  const usage = { input_tokens: 10, output_tokens: 5, total_tokens: 15 };
  const response = { id: `resp_${id}`, object: "response", model: "m", output: [item], usage };
  return events([
    { type: "response.created", response: { ...response, status: "in_progress", output: [] } },
    { type: "response.output_item.added", output_index: 0, item },
    { type: "response.output_item.done", output_index: 0, item },
    { type: "response.completed", response: { ...response, status: "completed" } },
  ]);
}

/** OpenAI chat completions. */
function completions({ id, text, call }: Turn, isStream: boolean): Response {
  const usage = { prompt_tokens: 10, completion_tokens: 5, total_tokens: 15 };
  const base = { id: `c${id}`, created: 1, model: "m" };
  if (!isStream) {
    const message = { role: "assistant", content: text };
    const choices = [{ index: 0, message, finish_reason: "stop" }];
    return Response.json({ ...base, object: "chat.completion", choices, usage });
  }
  const made = call && { name: call.name, arguments: JSON.stringify(call.args) };
  const delta =
    made === undefined
      ? { role: "assistant", content: text }
      : {
          role: "assistant",
          tool_calls: [{ index: 0, id: `call_${id}`, type: "function", function: made }],
        };
  const chunk = { ...base, object: "chat.completion.chunk" };
  const why = made === undefined ? "stop" : "tool_calls";
  return events([
    { ...chunk, choices: [{ index: 0, delta, finish_reason: null }] },
    { ...chunk, choices: [{ index: 0, delta: {}, finish_reason: why }], usage },
  ]);
}

export function serveModel() {
  return Bun.serve({
    port: MODEL_PORT,
    hostname: "127.0.0.1",
    async fetch(incoming) {
      const { pathname } = new URL(incoming.url);
      if (incoming.method !== "POST") return Response.json({ object: "list", data: [{ id: "m" }] });
      const request = (await incoming.json()) as Request;
      if (pathname.endsWith("/messages")) return messages(turnOf(request), request.stream === true);
      if (pathname.endsWith("/responses")) return responses(turnOf(request));
      if (pathname.endsWith("/chat/completions")) {
        return completions(turnOf(request), request.stream === true);
      }
      return Response.json({ input_tokens: 10 });
    },
  });
}
