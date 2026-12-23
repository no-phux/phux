import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { PROBES, runProbes } from "./run.ts";

export const commands: Record<string, Command> = {
  "blood-tui-probe": {
    summary: "Drive phux's terminal UI, or the Blood client, on throwaway servers.",
    usage: "--phux PATH [--blood PATH] [--jobs N] [PROBE...]",
    help:
      "Without --blood it drives the Rust UI, which must pass every probe: one it fails\n" +
      "says nothing about the Blood client. --blood needs a phux built with `blood-tui`.",
    async run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          phux: { type: "string" },
          blood: { type: "string" },
          jobs: { type: "string", default: "4" },
        },
      });
      const unknown = positionals.filter((name) => PROBES[name] === undefined);
      if (unknown.length > 0) throw new UsageError(`no probe is called ${unknown.join(", ")}`);
      const names = positionals.length > 0 ? positionals : Object.keys(PROBES);
      const phux = resolve(required(values.phux, "--phux"));
      const blood = values.blood === undefined ? undefined : resolve(values.blood);
      const results = await runProbes({ phux, blood }, names, Number(values.jobs));
      const failed = names.filter((name) => results[name] !== null);
      for (const name of failed) console.log(`\n--- ${name}\n${results[name] ?? ""}`);
      console.log(`\n${names.length - failed.length} of ${names.length} probes passed`);
      return failed.length === 0 ? 0 : 1;
    },
  },
};
