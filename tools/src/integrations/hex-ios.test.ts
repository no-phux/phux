import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import type { AddressInfo } from "node:net";
import type { Server } from "node:http";
import { connect } from "node:net";
import {
  bridge,
  BUSY,
  type Completed,
  PROMPT_PREFIX,
  QUEUED,
  REFUSED,
  type Runner,
  settings,
  submit,
  TimedOut,
  UNAVAILABLE,
  UNKNOWN,
} from "./hex-ios.ts";

describe("shortcut requests", () => {
  let sent: string[];
  let server: Server;
  let base: string;

  beforeEach(async () => {
    sent = [];
    server = bridge("Bearer test-token", (text) => {
      sent.push(text);
      return QUEUED;
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  });
  afterEach(() => {
    server.close();
  });

  async function post(
    body: string,
    { token = "test-token", path = "/" } = {},
  ): Promise<[number, string]> {
    const response = await fetch(base + path, {
      method: "POST",
      body,
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      signal: AbortSignal.timeout(2000),
    });
    return [response.status, await response.text()];
  }

  test("hex start is a no-op, then the transcript is sent as one prompt", async () => {
    expect((await post('{"text":"  "}'))[0]).toBe(200);
    expect(sent).toEqual([]);

    const text = "Check the release.\nReport on “ready” versus blocked.";
    expect(await post(JSON.stringify({ text }))).toEqual([200, QUEUED]);
    expect(sent).toEqual(["Check the release. Report on “ready” versus blocked."]);
  });

  test("bad requests never reach phux", async () => {
    expect((await post('{"text":"valid"}', { token: "wrong" }))[0]).toBe(401);
    expect((await post('{"text":"valid"}', { path: "/elsewhere" }))[0]).toBe(404);
    const invalid = [
      "not JSON",
      JSON.stringify({ text: null }),
      JSON.stringify({ text: "press \x1b then send" }),
      JSON.stringify({ text: "語".repeat(1400) }),
      JSON.stringify({ text: "lone \ud800 surrogate" }),
      JSON.stringify(["text"]),
    ];
    for (const body of invalid) expect([body, (await post(body))[0]]).toEqual([body, 400]);
    expect(sent).toEqual([]);
  });

  test("a chunked or wrongly typed request never reaches phux", async () => {
    const raw = async (head: string): Promise<string> => {
      const { port } = server.address() as AddressInfo;
      const socket = connect(port, "127.0.0.1");
      const chunks: Buffer[] = [];
      socket.on("data", (chunk: Buffer) => chunks.push(chunk));
      socket.write(head);
      await new Promise((resolve) => socket.on("close", resolve));
      return Buffer.concat(chunks).toString();
    };
    const auth = "Authorization: Bearer test-token\r\nConnection: close\r\n";
    const chunked = await raw(
      `POST / HTTP/1.1\r\nHost: x\r\n${auth}Content-Type: application/json\r\n` +
        'Transfer-Encoding: chunked\r\n\r\nf\r\n{"text":"valid"}\r\n0\r\n\r\n',
    );
    expect(chunked).toStartWith("HTTP/1.1 400");
    const plain = await raw(
      `POST / HTTP/1.1\r\nHost: x\r\n${auth}Content-Type: text/plain\r\n` +
        'Content-Length: 16\r\n\r\n{"text":"valid"}',
    );
    expect(plain).toStartWith("HTTP/1.1 400");
    const typed = await raw(
      `POST / HTTP/1.1\r\nHost: x\r\n${auth}Content-Type: Application/JSON; charset=utf-8\r\n` +
        'Content-Length: 16\r\n\r\n{"text":"valid"}',
    );
    expect(typed).toStartWith("HTTP/1.1 200");
    expect(sent).toEqual(["valid"]);
  });
});

/** A runner that records each call and answers from `replies` in order. */
function recorder(...replies: (Completed | Error)[]): [Runner, [string[], number][]] {
  const calls: [string[], number][] = [];
  const run: Runner = (argv, timeoutMs) => {
    calls.push([[...argv], timeoutMs]);
    const reply = replies.shift();
    if (reply === undefined) throw new Error("unexpected call");
    if (reply instanceof Error) throw reply;
    return reply;
  };
  return [run, calls];
}

const IDLE: Completed = { code: 0, stdout: '{"agents":[{"state":"idle"}]}', stderr: "" };

describe("prompt delivery", () => {
  test("a busy or blocked pane never gets input", () => {
    for (const state of ["working", "blocked"]) {
      const [run, calls] = recorder({
        code: 0,
        stdout: JSON.stringify({ agents: [{ state }] }),
        stderr: "",
      });
      expect(submit(run, ["/phux"], "a".repeat(26), "Please work")).toBe(BUSY);
      expect(calls).toEqual([[["/phux", "agent", "show", "--json", `^${"a".repeat(26)}`], 5000]]);
    }
  });

  test("one guarded paste and no retry on unknown", () => {
    const phux = ["/usr/local/bin/phux", "--socket", "/tmp/example.sock"];
    const paneKey = "a".repeat(26);
    const text = "/test this as a single argument";
    const cases: [Completed | Error, string][] = [
      [{ code: 0, stdout: '{"delivery":"acked"}', stderr: "" }, QUEUED],
      [{ code: 2, stdout: "", stderr: '{"error":{"code":"no_such_target"}}' }, UNAVAILABLE],
      [
        {
          code: 2,
          stdout: "",
          stderr:
            '{"error":{"code":"agent_mismatch","recovery":{"effect_certainty":"not_applied"}}}',
        },
        REFUSED,
      ],
      [{ code: 1, stdout: "", stderr: '{"error":{"code":"delivery_unknown"}}' }, UNKNOWN],
      [new TimedOut("phux"), UNKNOWN],
    ];
    for (const [result, message] of cases) {
      const [run, calls] = recorder(IDLE, result);
      expect(submit(run, phux, paneKey, text)).toBe(message);
      expect(calls.slice(1)).toEqual([
        [
          [
            ...phux,
            "agent",
            "prompt",
            "--json",
            "--expect-kind",
            "opencode",
            "--",
            `^${paneKey}`,
            PROMPT_PREFIX + text,
          ],
          10_000,
        ],
      ]);
    }
  });

  test("an unreadable status means unavailable", () => {
    for (const reply of [
      { code: 1, stdout: "", stderr: "" },
      { code: 0, stdout: "not JSON", stderr: "" },
      { code: 0, stdout: '{"agents":[]}', stderr: "" },
      { code: 0, stdout: '{"agents":[{}]}', stderr: "" },
    ]) {
      const [run, calls] = recorder(reply);
      expect(submit(run, ["/phux"], "a".repeat(26), "hi")).toBe(UNAVAILABLE);
      expect(calls.length).toBe(1);
    }
  });
});

describe("command line", () => {
  test("refuses a relative phux, a short pane key and a weak token", async () => {
    const dir = (await import("node:fs")).mkdtempSync(
      `${process.env["TMPDIR"] ?? "/tmp"}/hex-ios-test.`,
    );
    const token = `${dir}/token`;
    await Bun.write(token, `${"t".repeat(32)}\n`);
    const ok = ["--phux", "/bin/phux", "--pane-key", "a".repeat(26), "--token-file", token];
    expect(settings(ok)).toEqual({
      phux: ["/bin/phux"],
      port: 18468,
      paneKey: "a".repeat(26),
      token: "t".repeat(32),
    });
    expect(settings([...ok, "--socket", "/s", "--port", "9"])).toMatchObject({
      phux: ["/bin/phux", "--socket", "/s"],
      port: 9,
    });
    expect(() => settings(["--phux", "phux", ...ok.slice(2)])).toThrow("--phux must be absolute");
    expect(() => settings([...ok.slice(0, 2), "--pane-key", "short", ...ok.slice(4)])).toThrow(
      "full phux resource key",
    );
    await Bun.write(token, "short\n");
    expect(() => settings(ok)).toThrow("URL-safe token");
    expect(() => settings([])).toThrow("required: --phux, --pane-key, --token-file");
  });
});
