import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { oldPhux, readPin, RELEASED_PIN } from "../dev/old-phux.ts";
import { besideStable } from "./beside-stable.ts";
import { EVERY, judge, judgeCli, parseShard, type Shard } from "./judge.ts";
import { forJudges } from "./ready.ts";
import { policyCheck } from "./policy.ts";
import { countSwitch } from "./switch-count.ts";
import { judgeSwitch } from "./switch-judge.ts";
import { wordsCheck } from "./words.ts";
import { screensCheck } from "./screens.ts";

const shardOf = (text: string | undefined): Shard | undefined =>
  text === undefined ? undefined : parseShard(text);

export const judges: Record<string, Command> = {
  "blood-policy": {
    summary: "Run phux where an administrator forbids things, with a real policy",
    usage: "[--without] PHUX",
    help: "It writes that file with sudo, so it refuses to run but on a runner of GitHub. --without writes none, and only looks whether all goes well where there is none.",
    async run(args) {
      const without = args[0] === "--without";
      const [phux, ...rest] = without ? args.slice(1) : args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      await policyCheck(required(phux, "PHUX"), without, (line) => {
        console.log(line);
      });
      return 0;
    },
  },
  "server-judge": {
    summary: "Run phux's end-to-end tests against another server program",
    usage: "--server PROGRAM [--late] [--listed [--shard M/N] | FILTER]",
    help: "The program is started wherever a test would start `phux server`, with its arguments and environment (crates/phux/tests/common/runner.rs). Every test in tools/src/blood/server-judge.toml and the lists beside it has to pass; those in server-judge-browser.toml count only where CHROME names a browser, which it has to in CI. One that passes and is not listed there is named, unless it also passes with a server that does nothing. --listed runs only the listed ones, with --shard the Mth of N parts of them, FILTER (a nextest filterset) only what it selects. With --late each change takes the store 300 ms more, and without a FILTER only the listed tests run.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          server: { type: "string" },
          listed: { type: "boolean", default: false },
          shard: { type: "string" },
          late: { type: "boolean", default: false },
        },
      });
      const [filter, more] = positionals;
      if (more !== undefined || (values.listed && filter !== undefined))
        throw new UsageError("name either --listed or one FILTER");
      if (values.shard !== undefined && !values.listed)
        throw new UsageError("--shard goes with --listed");
      const server = resolve(required(values.server, "--server"));
      const listed = values.listed || (values.late && filter === undefined);
      forJudges();
      const how = { late: values.late, shard: shardOf(values.shard) };
      return judge(server, listed ? "listed" : (filter ?? "all()"), how);
    },
  },
  "cli-judge": {
    summary: "Run phux's end-to-end tests with another command line",
    usage: "--cli PROGRAM [--shard M/N] [FILTER]",
    help: "The program is run wherever a test runs `phux`, and the Rust server wherever that starts one (crates/phux/tests/common/runner.rs). What tools/src/blood/cli-judge.toml names under `rust` goes to the Rust command line. Every test has to pass but those that it names under `fails`, each with its cause; one of those that passes is named. What only lacks a browser or a screen has to pass where CHROME names a browser, which it has to in CI. --shard runs the Mth of N parts. FILTER is a nextest filterset. With `--cli false` the tests that pass are those that need no command line.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: { cli: { type: "string" }, shard: { type: "string" } },
      });
      const [filter = EVERY, more] = positionals;
      if (more !== undefined) throw new UsageError("name one FILTER");
      forJudges();
      return judgeCli(resolve(required(values.cli, "--cli")), filter, shardOf(values.shard));
    },
  },
  "switch-judge": {
    summary: "Run phux's end-to-end tests with one program as all of phux, and no Rust",
    usage: "--phux PROGRAM [--shard M/N] [--count FILE] [FILTER]",
    help: "The program is the command line and the server, as people get it, with the edge beside it. No Rust phux is beside it, in PATH or in a variable of cargo's; the tests about the phux that ran before an update have it as PHUX_TEST_RUST. Prints how many pass, what these still have of Rust, and the red ones by the command that they ask for: for that they run once more with what `rust` in tools/src/blood/cli-judge.toml names done by Rust. Every test has to pass but those that lack something on this computer. With --count a red one is no error: what it came to goes to FILE, for `switch-count`.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          phux: { type: "string" },
          shard: { type: "string" },
          count: { type: "string" },
        },
      });
      const [filter = EVERY, more] = positionals;
      if (more !== undefined) throw new UsageError("name one FILTER");
      forJudges();
      return judgeSwitch(resolve(required(values.phux, "--phux")), filter, {
        shard: shardOf(values.shard),
        count: values.count,
      });
    },
  },
  "beside-stable": {
    summary: "Try the terminal client with this phux and with the one that is out",
    usage: "--phux PROGRAM --blood CLIENT [--jobs N]",
    help: "Runs every probe of `blood-tui-check` and every check of `blood-client-live` and `blood-client-check` with the release in .config/released-phux.json, and then with PROGRAM. Prints what fails with either, also into the summary of a run of GitHub's. One that passes with the release and not with PROGRAM is an error.",
    run(args) {
      const { values } = parseArgs({
        args,
        options: {
          phux: { type: "string" },
          blood: { type: "string" },
          jobs: { type: "string", default: "4" },
        },
      });
      const phux = resolve(required(values.phux, "--phux"));
      const blood = resolve(required(values.blood, "--blood"));
      return besideStable(oldPhux(readPin(RELEASED_PIN)), phux, blood, Number(values.jobs));
    },
  },
  "switch-count": {
    summary: "Add the counts of switch-judge, and hold them against earlier commits",
    usage: "FOLDER [--earlier]",
    help: "FOLDER has what the parts of one run wrote with `switch-judge --count`. Prints the whole, also into the summary of a run of GitHub's, and leaves it there as switch-count.json. With --earlier it takes the counts that GitHub kept of the runs of earlier commits, and a test that was green in one of them and is red now is an error; without, every red test that asks for more than missions is one. So is a part that gave no count.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: { earlier: { type: "boolean", default: false } },
      });
      const [folder, more] = positionals;
      if (folder === undefined || more !== undefined) throw new UsageError("name one FOLDER");
      const repo = values.earlier
        ? (process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux")
        : undefined;
      return countSwitch(resolve(folder), repo);
    },
  },
  "blood-words": {
    summary: "Type the words that plugins bring to phux, `phux omarchy` among them",
    usage: "PHUX",
    async run(args) {
      const [phux, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      await wordsCheck(required(phux, "PHUX"), (line) => {
        console.log(line);
      });
      return 0;
    },
  },
  "blood-screens": {
    summary:
      "End the programs behind a program's own screen at a bad moment, and look at what is left",
    usage: "PHUX [SERVER]",
    help: "Needs sway and dbus-daemon. SERVER is phuxd, where phux does not have it in itself.",
    async run(args) {
      const [phux, server, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      await screensCheck(required(phux, "PHUX"), server, (line) => {
        console.log(line);
      });
      return 0;
    },
  },
};
