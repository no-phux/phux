// An MCP server whose one tool asks the person.
const say = (m: unknown) => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...(m as object) }) + "\n");
let call: unknown;
for await (const line of console) {
  if (!line.trim()) continue;
  const m = JSON.parse(line);
  if (m.method === "initialize") say({ id: m.id, result: { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "asker", version: "1" } } });
  else if (m.method === "tools/list") say({ id: m.id, result: { tools: [{ name: "ask", description: "Ask", inputSchema: { type: "object", properties: {} } }] } });
  else if (m.method === "tools/call") { call = m.id; say({ id: "e1", method: "elicitation/create", params: { message: "Go on?", requestedSchema: { type: "object", properties: { sure: { type: "boolean", title: "Sure" } }, required: ["sure"] } } }); }
  else if (m.id === "e1") say({ id: call, result: { content: [{ type: "text", text: JSON.stringify(m.result ?? m.error) }] } });
  else if (m.id !== undefined) say({ id: m.id, result: {} });
}
