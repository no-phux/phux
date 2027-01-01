import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { EVERY, judge, judgeCli } from "./judge.ts";

export const judges: Record<string, Command> = {
  "server-judge": {
    summary: "Run phux's end-to-end tests against another server program",
    usage: "--server PROGRAM [--late] [--listed | FILTER]",
    help: "The program is started wherever a test would start `phux server`, with its arguments and environment (crates/phux/tests/common/runner.rs). Every test in tools/src/blood/server-judge.toml and the lists beside it has to pass; those in server-judge-browser.toml count only where CHROME names a browser, which it has to in CI. One that passes and is not listed there is named, unless it also passes with a server that does nothing. --listed runs only the listed ones, FILTER (a nextest filterset) only what it selects. With --late each change takes the store 300 ms more, and without a FILTER only the listed tests run.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          server: { type: "string" },
          listed: { type: "boolean", default: false },
          late: { type: "boolean", default: false },
        },
      });
      const [filter, more] = positionals;
      if (more !== undefined || (values.listed && filter !== undefined))
        throw new UsageError("name either --listed or one FILTER");
      const server = resolve(required(values.server, "--server"));
      const listed = values.listed || (values.late && filter === undefined);
      return judge(server, listed ? "listed" : (filter ?? "all()"), values.late);
    },
  },
  "cli-judge": {
    summary: "Run phux's end-to-end tests with another command line",
    usage: "--cli PROGRAM [FILTER]",
    help: "The program is run wherever a test runs `phux`, and the Rust server wherever that starts one (crates/phux/tests/common/runner.rs). What tools/src/blood/cli-judge.toml names under `rust` goes to the Rust command line. Every test has to pass but those that it names under `fails`, each with its cause; one of those that passes is named. Without a FILTER (a nextest filterset) each tool of `phux mcp` is called too, and has to answer as its schema says. With `--cli false` the tests that pass are those that need no command line.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: { cli: { type: "string" } },
      });
      const [filter = EVERY, more] = positionals;
      if (more !== undefined) throw new UsageError("name one FILTER");
      return judgeCli(resolve(required(values.cli, "--cli")), filter);
    },
  },
};
