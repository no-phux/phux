import { parseArgs } from "node:util";
import { Failure, UsageError, type Command } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { committed, renderTokens, writeExports } from "./exports.ts";
import { designPin } from "./pin.ts";
import { SOURCES, loadSources } from "./sources.ts";
import { suggest } from "./suggest.ts";

async function designGen(args: string[]): Promise<number> {
  const { values } = parseArgs({
    args,
    options: {
      check: { type: "boolean", default: false },
      suggest: { type: "boolean", default: false },
    },
  });
  if (values.suggest) {
    console.log(JSON.stringify(suggest(await loadSources(ROOT)), null, 1));
    return 0;
  }
  const { exports } = await renderTokens(ROOT);
  const stale = await writeExports(ROOT, committed(exports), values.check);
  if (stale.length > 0) {
    throw new Failure(`stale design exports (run just design-gen):\n  ${stale.join("\n  ")}`);
  }
  console.log(`design exports ${values.check ? "verified" : "written"} from ${SOURCES}`);
  return 0;
}

export const commands: Record<string, Command> = {
  "design-gen": {
    summary: "Generate the design-token exports from crates/phux-design/tokens/src.",
    usage: "[--check] [--suggest]",
    help: [
      "--check    refuse committed exports that differ from a fresh render",
      "--suggest  print the least-move fixes for failing contrast floors (writes nothing)",
    ].join("\n"),
    run: designGen,
  },
  "design-pin": {
    summary: "Open a PR in each design-token consumer that moves its pin to REVISION.",
    usage: "REVISION",
    run([revision, ...rest]) {
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      designPin(revision);
      return 0;
    },
  },
};
