import { readFileSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { Failure, type Command } from "../lib/command.ts";
import { report } from "../lib/expect.ts";
import { repoPath } from "../lib/repo.ts";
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
};
