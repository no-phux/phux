import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { bench } from "./bench.ts";
import { compare } from "./compare.ts";
import { desk, patchCheck } from "./desk.ts";
import { deskPage } from "./desk-page.ts";
import { deskRun } from "./desk-run.ts";
import { echoCheck, overLimits, summary } from "./echo.ts";
import { main as chooseLanes } from "./lanes.ts";
import { liveCheck } from "./live.ts";
import { pointerCheck } from "./live-pointer.ts";
import { besideCheck } from "./live-beside.ts";
import { linkedCheck } from "./live-linked.ts";
import { olderCheck } from "./live-older.ts";
import { harmCheck } from "./live-harm.ts";
import { gapCheck } from "./live-gap.ts";
import { idleCheck } from "./live-idle.ts";
import { talkCheck } from "./live-talk.ts";
import { filesToJudge, hookFile, lint, lintGiven, lintWritten, warmFor } from "./lint.ts";
import { escapeGaps } from "./outer-escape.ts";
import { outerCheck } from "./outer.ts";
import { twoCheck } from "./live-two.ts";
import { twoFarCheck } from "./live-two-far.ts";
import { exitCheck } from "./outer-exits.ts";
import { ACTIONS, each, repeat } from "./repeat.ts";
import { packedCheck } from "./packed.ts";
import { report, soak } from "./soak.ts";
import { realCheck } from "./outer-real.ts";
import { PROBES, runProbes } from "./run.ts";

export const commands: Record<string, Command> = {
  desk: {
    summary: "Run the pinned Blood compiler on the desktop app (blood/desktop)",
    usage:
      "build desk.main -o FILE | check | test . | run [--jobs N] [--out DIR] [--config FILE] [--may-skip NAME=REASON] SCRIPT... | page",
    help: "`run` builds the app and drives it by each script against a throwaway phux server (blood/desktop/README.md), with the phux of this tree or the one that PHUX names. It ends with what was skipped and why; in CI a skip fails, unless --may-skip gives a reason for that script. `page` does it with a page of a real Chrome. Everything else goes to the compiler, whose paths are relative to blood/desktop. `check` then lints the files that differ from origin/blooddesk/main; CI lints all of them.",
    run(args) {
      if (args[0] === "run") return deskRun(args.slice(1));
      if (args[0] === "page") return deskPage();
      const code = desk(args);
      if (code !== 0 || args[0] !== "check") return code;
      return lint(filesToJudge(), "Quick");
    },
  },
  "blood-bench": {
    summary: "Run a Blood package's benchmarks against what its bench.json records",
    usage: "PACKAGE [--save]",
    help: "It fails when one allocates over a tenth more than recorded, or takes over five times as long. --save records what it finds. BLOOD names the compiler.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: { save: { type: "boolean", default: false } },
      });
      return bench(required(positionals[0], "PACKAGE"), values.save);
    },
  },
  "blood-lint": {
    summary: "Lint phux's own Blood; any finding fails, advice too",
    usage: "[--written] [FILE...]",
    help:
      "Without FILE all of blood/client, blood/desktop and blood/ghostty. Findings from before this gate\n" +
      "stand in blood/lint-known.json, which it lowers and never raises. --written is for the hook of an\n" +
      "agent: one FILE, or the hook's JSON on stdin. It is silent unless there are findings, exit 2.",
    async run(args) {
      if (args[0] === "--written") return lintWritten(args[1] ?? hookFile(await Bun.stdin.text()));
      if (args[0] === "--warm") return warmFor(required(args[1], "FILE"));
      return args.length > 0 ? lintGiven(args) : lint();
    },
  },
  "desk-patches": {
    summary: "Check that phux's patches (blood/desktop/patches) fit Blood",
    usage: "[COMMIT]",
    help: "COMMIT is a whole commit of Blood, without one the pinned commit. Run it with each new pin; it needs no compiler. `desk check` then says whether the patched packages compile.",
    run([commit, ...rest]) {
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      return patchCheck(commit);
    },
  },
  "blood-client-live": {
    summary: "Drive the Blood client against a throwaway server and compare it with phux snapshot",
    usage: "CLIENT PHUX",
    help: "CLIENT is a built blood/client, PHUX a phux binary. Neither touches the running server.",
    async run(args) {
      const [client, phux, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      for (const check of [
        besideCheck,
        talkCheck,
        linkedCheck,
        olderCheck,
        harmCheck,
        gapCheck,
        idleCheck,
        pointerCheck,
        liveCheck,
      ]) {
        await check(required(client, "CLIENT"), required(phux, "PHUX"), (line) => {
          console.log(line);
        });
      }
      return 0;
    },
  },
  "blood-client-two": {
    summary: "Drive the Blood client against a throwaway server of protocol 2.0",
    usage: "CLIENT PHUX PHUX2-SERVER PHUX2-ATTACH",
    help: "PHUX is built with `--features blood-tui`, the last two with `--features line2`.",
    async run(args) {
      const [client, phux, server, rust, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const two = {
        client: required(client, "CLIENT"),
        server: required(server, "PHUX2-SERVER"),
        rust: required(rust, "PHUX2-ATTACH"),
      };
      for (const check of [twoCheck, twoFarCheck]) {
        await check(two, required(phux, "PHUX"), (line) => {
          console.log(line);
        });
      }
      return 0;
    },
  },
  "blood-lanes": {
    summary: "Choose blood.yml's jobs by what changed since its last green commit (CI).",
    usage: "BRANCH [--everything] [--released] [--only NAMES]",
    help: "--released says that this run builds the release archives, which need the engine. NAMES are of pool, client, desktop, browser and rune, with spaces.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          everything: { type: "boolean", default: false },
          released: { type: "boolean", default: false },
          only: { type: "string", default: "" },
        },
      });
      const names = values.only.split(/[\s,]+/).filter((name) => name !== "");
      const { everything, released } = values;
      return chooseLanes(required(positionals[0], "BRANCH"), { everything, released, names });
    },
  },
  "blood-packed": {
    summary:
      "Install a packed archive of the blood channel into a temporary HOME and attach with it",
    usage: "ARCHIVE",
    help: "ARCHIVE is what packaging/pack-release.sh makes for this machine, named by its commit.",
    async run(args) {
      const [archive, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      await packedCheck(required(archive, "ARCHIVE"), (line) => {
        console.log(line);
      });
      return 0;
    },
  },
  "blood-echo": {
    summary:
      "Time typed letters and count frames in the Blood client and the Rust one, side by side",
    usage: "CLIENT PHUX [ROUNDS]",
    help:
      "Both binaries must be release builds. It fails when a letter takes more than 1.5 times as\n" +
      "long as in the Rust client and over 1 ms more, or a flood is drawn more than 1.25 times as often.",
    async run(args) {
      const [client, phux, rounds = "8"] = args;
      const rust = required(phux, "PHUX");
      const clients = { rust, blood: required(client, "CLIENT") };
      const all = await echoCheck(clients, rust, Number(rounds), 60, (line) => {
        console.log(line);
      });
      for (const line of summary(all)) console.log(`all  ${line}`);
      const over = overLimits(all);
      for (const line of over) console.log(`over  ${line}`);
      return over.length === 0 ? 0 : 1;
    },
  },
  "blood-outer": {
    summary: "Type the same at the Blood client and the Rust one in the same outer terminals",
    usage: "CLIENT PHUX [PART...]",
    help: "PART picks the cases whose name has it. It fails when a pane got something else.",
    async run(args) {
      const [client, phux, ...only] = args;
      const clients = { rust: required(phux, "PHUX"), blood: required(client, "CLIENT") };
      const differ = await outerCheck(clients, only, (line) => {
        console.log(line);
      });
      return differ === 0 ? 0 : 1;
    },
  },
  "blood-escape": {
    summary: "Measure how far apart an Escape and the rest of a key may arrive",
    usage: "CLIENT PHUX [PART...]",
    help: "PART picks the measurements whose name has it. tmux, nvim and bash are measured too.",
    async run(args) {
      const [client, phux, ...only] = args;
      const clients = { rust: required(phux, "PHUX"), blood: required(client, "CLIENT") };
      await escapeGaps(clients, only, (line) => {
        console.log(line);
      });
      return 0;
    },
  },
  "blood-outer-real": {
    summary: "The same in real terminals, on displays nobody looks at",
    usage: "CLIENT PHUX [TERMINAL...]",
    help:
      "OUTER_WAYLAND and OUTER_X11 name scripts that run a command on a sway without a screen and\n" +
      "on an Xvfb. TERMINAL is foot, kitty, alacritty or xterm.",
    async run(args) {
      const [client, phux, ...only] = args;
      const clients = { rust: required(phux, "PHUX"), blood: required(client, "CLIENT") };
      const wrong = await realCheck(clients, only, (line) => {
        console.log(line);
      });
      return wrong === 0 ? 0 : 1;
    },
  },
  "blood-soak": {
    summary: "Keep both clients attached for hours and write down what they hold and cost",
    usage: "CLIENT PHUX FILE [MINUTES] [RESTART]",
    help: "FILE gets a line of JSON for each client every minute. The server is killed every RESTART minutes.",
    async run(args) {
      const [client, phux, file, minutes = "150", restart = "20"] = args;
      const rust = required(phux, "PHUX");
      const clients = { rust, blood: required(client, "CLIENT") };
      const plan = {
        file: required(file, "FILE"),
        minutes: Number(minutes),
        restart: Number(restart),
      };
      const rows = await soak(clients, rust, plan, (line) => {
        console.log(line);
      });
      for (const line of report(rows)) console.log(line);
      return 0;
    },
  },
  "blood-repeat": {
    summary: "Let the Blood client do one thing thousands of times and see what it keeps",
    usage: "CLIENT PHUX FILE [SECONDS=60] [ACTION...]",
    help: "FILE gets a line of JSON for each measurement. ACTION is one of those in repeat.ts, or all.",
    async run(args) {
      const [client, phux, file, seconds = "60", ...only] = args;
      for (const action of only.length > 0 ? only : Object.keys(ACTIONS)) {
        const counts = await repeat(
          required(client, "CLIENT"),
          required(phux, "PHUX"),
          action,
          Number(seconds),
          required(file, "FILE"),
        );
        const some = counts.filter((_, i) => i % 3 === 0 || i === counts.length - 1);
        const line = some
          .map(({ turns, own }) => `${turns}: ${(own / 1024).toFixed(2)}`)
          .join("  ");
        console.log(`${action} · ${each(counts).toFixed(0)} bytes each time · MiB after ${line}`);
      }
      return 0;
    },
  },
  "blood-exits": {
    summary: "Leave both clients in every way and look at the terminal they were in",
    usage: "CLIENT PHUX",
    help: "It fails when the Blood client leaves a mode, a setting or an answer behind.",
    async run(args) {
      const [client, phux] = args;
      const clients = { rust: required(phux, "PHUX"), blood: required(client, "CLIENT") };
      const traces = await exitCheck(clients, (line) => {
        console.log(line);
      });
      return traces === 0 ? 0 : 1;
    },
  },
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
  "blood-tui-compare": {
    summary: "Measure the Blood client against the Rust terminal UI; fails on a regression.",
    usage: "--phux PATH --blood PATH [--jobs N] [--no-suites] [--engine] [--record]",
    help:
      "Runs the probes on both, then phux's end-to-end suites with the Blood client.\n" +
      "--record writes the results to blood/parity instead of comparing with them. --engine keeps\n" +
      "those of a phux built with the Blood engine, whose end-to-end tests need the same GHOSTTY_DIR.",
    run(args) {
      const { values } = parseArgs({
        args,
        allowNegative: true,
        options: {
          phux: { type: "string" },
          blood: { type: "string" },
          jobs: { type: "string", default: "4" },
          suites: { type: "boolean", default: true },
          record: { type: "boolean", default: false },
          engine: { type: "boolean", default: false },
        },
      });
      return compare({
        phux: resolve(required(values.phux, "--phux")),
        blood: resolve(required(values.blood, "--blood")),
        jobs: Number(values.jobs),
        suites: values.suites,
        record: values.record,
        engine: values.engine,
      });
    },
  },
};
