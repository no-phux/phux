#!/usr/bin/env bun
// Qualify native Windows MCP stdio without PowerShell/.NET text encoders.
// Usage: bun install/test-windows-mcp.ts DISTRIBUTION
import { strict as assert } from "node:assert";

/** Resolve with `promise`'s value, or undefined after `ms`. */
async function within<T>(promise: Promise<T>, ms: number): Promise<T | undefined> {
  let timer: Timer | undefined;
  const timeout = new Promise<undefined>((resolve) => {
    timer = setTimeout(resolve, ms);
  });
  try {
    return await Promise.race([promise, timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Drain `stream` to the end, so the child never blocks on a full pipe.
 * Resolves with the first line (with its newline), or "" when the stream closes first.
 */
function firstLine(stream: ReadableStream<Uint8Array>): Promise<string> {
  let found: (line: string) => void = () => {};
  const line = new Promise<string>((resolve) => {
    found = resolve;
  });
  void (async () => {
    const decoder = new TextDecoder();
    let text = "";
    for await (const chunk of stream) {
      text += decoder.decode(chunk, { stream: true });
      const end = text.indexOf("\n");
      if (end >= 0) found(text.slice(0, end + 1));
    }
    found("");
  })();
  return line;
}

async function qualify(distribution: string): Promise<void> {
  assert.equal(process.platform, "win32", "This qualification must run in native Windows Bun");
  const child = Bun.spawn(
    ["wsl.exe", "--distribution", distribution, "--exec", "sh", "-c", "exec ~/.local/bin/phux-mcp"],
    { stdin: "pipe", stdout: "pipe", stderr: "pipe", windowsHide: true },
  );
  console.log(`Native Windows MCP child pid: ${child.pid}`);
  const stderr = new Response(child.stderr).text();
  const reply = firstLine(child.stdout);
  try {
    const request = {
      jsonrpc: "2.0",
      id: "\u{1f355}",
      method: "initialize",
      params: {
        protocolVersion: "2025-03-26",
        capabilities: {},
        clientInfo: { name: "windows-native-ci", version: "1" },
      },
    };
    void child.stdin.write(`${JSON.stringify(request)}\n`);
    await child.stdin.flush();
    // Receive a reply BEFORE closing stdin: a buffered relay cannot pass.
    const response = await within(reply, 20_000);
    assert.ok(response !== undefined, "MCP did not reply within 20 s");
    if (!response)
      throw new assert.AssertionError({ message: `MCP closed stdout: ${await stderr}` });
    const parsed = JSON.parse(response) as {
      id?: unknown;
      result?: { serverInfo?: { name?: unknown } };
    };
    assert.equal(parsed.id, request.id, response);
    assert.equal(parsed.result?.serverInfo?.name, "phux", response);
    await child.stdin.end();
    const code = await within(child.exited, 10_000);
    assert.equal(code, 0, code === undefined ? "MCP did not exit within 10 s" : await stderr);
    console.log("Native Windows MCP full-duplex UTF-8 stdio passed.");
  } finally {
    try {
      await child.stdin.end();
    } catch {
      // Already closed.
    }
    if ((await within(child.exited, 5000)) === undefined) {
      child.kill(); // Only the exact child PID this test created.
      await within(child.exited, 5000);
    }
  }
}

const [distribution, ...rest] = process.argv.slice(2);
if (distribution === undefined || rest.length > 0) {
  console.error("usage: bun install/test-windows-mcp.ts DISTRIBUTION");
  process.exit(2);
}
await qualify(distribution);
