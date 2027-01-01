// A model that says what the last line of the person asks for, as scripted.
let n = 0;
const tools: Record<string, [string, unknown]> = {
  permission: ["Bash", { command: "touch made", description: "Make a file" }],
  refusal: ["Bash", { command: "touch other", description: "Make another file" }],
  question: ["AskUserQuestion", { questions: [{ question: "Which one?", header: "Pick", multiSelect: false, options: [{ label: "First", description: "The first" }, { label: "Second", description: "The second" }] }] }],
  dialog: ["mcp__asker__ask", {}],
};
Bun.serve({ port: 8199, hostname: "127.0.0.1", idleTimeout: 60, async fetch(req) {
  const url = new URL(req.url);
  if (!url.pathname.endsWith("/v1/messages")) return Response.json({ input_tokens: 10 });
  const body = await req.json();
  const from = (body.messages ?? []).findLastIndex((m: any) => m.role === "assistant") + 1;
  const all = (body.messages ?? []).slice(from).flatMap((m: any) => typeof m.content === "string" ? [{ type: "text", text: m.content }] : m.content);
  const parts = all.slice(all.findLastIndex((p: any) => p.type === "tool_result") + 1);
  const text = parts.filter((p: any) => p.type === "text").map((p: any) => p.text).join("\n");
  const word = Object.keys(tools).find(w => text.split("\n").some((l: string) => l.trim() === `do ${w}`));
  const has = word && body.tools?.some((t: any) => t.name === tools[word][0]);
  const block = has ? { type: "tool_use", id: `toolu_${++n}`, name: tools[word][0], input: {} } : { type: "text", text: "" };
  const delta = has ? { type: "input_json_delta", partial_json: JSON.stringify(tools[word][1]) } : { type: "text_delta", text: "Done." };
  const stop = has ? "tool_use" : "end_turn", usage = { input_tokens: 10, output_tokens: 5 };
  const message = { id: `msg_${++n}`, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage };
  if (!body.stream) return Response.json({ ...message, stop_reason: "end_turn", content: [{ type: "text", text: "Done." }] });
  const events = [{ type: "message_start", message }, { type: "content_block_start", index: 0, content_block: block }, { type: "content_block_delta", index: 0, delta }, { type: "content_block_stop", index: 0 }, { type: "message_delta", delta: { stop_reason: stop, stop_sequence: null }, usage }, { type: "message_stop" }];
  return new Response(events.map(e => `event: ${e.type}\ndata: ${JSON.stringify(e)}\n\n`).join(""), { headers: { "content-type": "text/event-stream" } });
} });
