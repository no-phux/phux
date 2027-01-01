import { readFileSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { Failure, required, type Command, UsageError } from "../lib/command.ts";
import { report } from "../lib/expect.ts";
import { repoPath } from "../lib/repo.ts";
import { agents } from "./real/agents.ts";
import { runInSandbox } from "./real/sandbox.ts";
import { integrationViolations } from "./versions.ts";
import { MCP_INPUTS, renderMcpInputs, renderWireTypes, WIRE_TYPES } from "./wire-types.ts";

export const commands: Record<string, Command> = {
  "integration-versions-check": {
    summary: "Check agent integration versions, publish settings and runtime ownership.",
    run: () =>
      report(
        integrationViolations(),
        "agent integration versions and neutral runtime ownership are coherent",
      ),
  },
  "runtime-wire-gen": {
    summary:
      "Generate the integration runtime's Rust document types and tool input schemas from the MCP catalog golden.",
    usage: "[--check]",
    help: "--check  refuse a committed file that differs from a fresh render",
    run(args) {
      const { values } = parseArgs({
        args,
        options: { check: { type: "boolean", default: false } },
      });
      for (const [file, fresh] of [
        [WIRE_TYPES, renderWireTypes()],
        [MCP_INPUTS, renderMcpInputs()],
      ] as const) {
        const path = repoPath(file);
        if (!values.check) writeFileSync(path, fresh);
        else if (readFileSync(path, "utf8") !== fresh) {
          throw new Failure(`stale ${file} (run bun tools/main.ts runtime-wire-gen)`);
        }
        console.log(`${file} ${values.check ? "verified" : "written"}`);
      }
      return 0;
    },
  },
  "agent-real": {
    summary: "Run a real agent in phux against a scripted model: no login, no network.",
    usage: "AGENT --phux PATH [--program PATH] [--server 1|2] [--chat]",
    help: "Checks which conversation phux knows at the start, after a new one, with another agent inside and (2) after kill -9; also its state, its question and its end. --chat (opencode, server 2) checks instead that its pane flips: one live session, in the TUI and in a client's chat.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          phux: { type: "string" },
          program: { type: "string" },
          server: { type: "string", default: "2" },
          chat: { type: "boolean", default: false },
        },
      });
      const name = required(positionals[0], "AGENT");
      if (!(name in agents))
        throw new UsageError(`AGENT is one of ${Object.keys(agents).join(", ")}`);
      const sockets: Record<string, string> = { "1": "phux.sock", "2": "phux2.sock" };
      const socket = required(sockets[values.server], "--server 1 or 2");
      if (values.chat && (name !== "opencode" || values.server !== "2")) {
        throw new UsageError("--chat is for opencode on a server 2");
      }
      return runInSandbox({
        name,
        agent: values.program ?? name,
        phux: required(values.phux, "--phux"),
        socket,
        isChat: values.chat,
      });
    },
  },
};
