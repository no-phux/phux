import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { desk, patchCheck, patchSpare } from "./desk.ts";
import { deskPage } from "./desk-page.ts";
import { deskRun } from "./desk-run.ts";
import { echoCheck, overLimits, summary } from "./echo.ts";
import { main as chooseLanes } from "./lanes.ts";
import { busy, sum, write } from "./proof.ts";
import { built } from "./built.ts";
import { put, take } from "./carried.ts";
import { keep as keepDeps, take as takeDeps } from "./deps.ts";
import { liveCheck, Server } from "./live.ts";
import { pointerCheck } from "./live-pointer.ts";
import { besideCheck } from "./live-beside.ts";
import { linkedCheck } from "./live-linked.ts";
import { olderCheck } from "./live-older.ts";
import { harmCheck } from "./live-harm.ts";
import { gapCheck } from "./live-gap.ts";
import { idleCheck } from "./live-idle.ts";
import { luaCheck, luaTwoCheck } from "./live-lua.ts";
import { showsCheck } from "./live-shows.ts";
import { talkCheck } from "./live-talk.ts";
import { filesToJudge, hookFile, lint, lintGiven, lintWritten, warmFor } from "./lint.ts";
import { escapeGaps } from "./outer-escape.ts";
import { outerCheck } from "./outer.ts";
import { twoCheck } from "./live-two.ts";
import { twoFarCheck } from "./live-two-far.ts";
import { twoTilesCheck } from "./live-two-tiles.ts";
import { exitCheck } from "./outer-exits.ts";
import { packedTwoCheck } from "./packed-two.ts";
import { sizeCheck } from "./size.ts";
import { packedCheck } from "./packed.ts";
import { allCheck, upgradesCheck } from "./upgrades.ts";
import { realCheck } from "./outer-real.ts";
import { check } from "./run.ts";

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
  "blood-lint": {
    summary: "Lint phux's own Blood; any finding fails, advice too",
    usage: "[--written] [FILE...]",
    help:
      "Without FILE all of blood/{client,desktop,dev,engine,model}. Findings from before this gate\n" +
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
    usage: "[COMMIT | --spare]",
    help: "COMMIT is a whole commit of Blood, without one the pinned commit. Run it with each new pin; it needs no compiler. `desk check` then says whether the patched packages compile. --spare prints the patches whose issue Blood has closed (needs gh).",
    run([commit, ...rest]) {
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      return commit === "--spare" ? patchSpare() : patchCheck(commit);
    },
  },
  "blood-client-live": {
    summary: "Drive the Blood client against a throwaway server and compare it with phux snapshot",
    usage: "CLIENT PHUX [--two]",
    help: "CLIENT is a built blood/client, PHUX a phux binary. Neither touches the running server. --two: against a 2.0 server, which a PHUX with `--features line2` has; without the checks that change what 1.x sends or link computers its way.",
    async run(args) {
      const two = args.includes("--two");
      const [client, phux, ...rest] = args.filter((word) => word !== "--two");
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      if (two) Server.socketName = "phux2.sock";
      const both = [
        besideCheck,
        talkCheck,
        luaCheck,
        olderCheck,
        idleCheck,
        pointerCheck,
        liveCheck,
      ];
      for (const one of two ? [showsCheck, ...both] : [...both, linkedCheck, harmCheck, gapCheck]) {
        await one(required(client, "CLIENT"), required(phux, "PHUX"), (line) => {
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
      for (const one of [twoCheck, twoFarCheck, twoTilesCheck, luaTwoCheck]) {
        await one(two, required(phux, "PHUX"), (line) => {
          console.log(line);
        });
      }
      return 0;
    },
  },
  "blood-lanes": {
    summary: "Choose blood.yml's jobs by what changed since its last green commit (CI).",
    usage: "BRANCH [--everything] [--x86] [--released] [--only NAMES]",
    help: "--x86: only phux's tests on x86_64, unless they have passed on these files. --released says that this run builds the release archives, which need the engine. NAMES are of pool, client, desktop, browser and rune, with spaces.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          everything: { type: "boolean", default: false },
          x86: { type: "boolean", default: false },
          released: { type: "boolean", default: false },
          only: { type: "string", default: "" },
        },
      });
      const names = values.only.split(/[\s,]+/).filter((name) => name !== "");
      const { everything, x86, released } = values;
      const options = { everything, x86, released, names };
      return chooseLanes(required(positionals[0], "BRANCH"), options);
    },
  },
  "blood-proof": {
    summary: "Write down or look up what blood.yml has proven of a commit's files (CI).",
    usage: "busy SHA | write SHA ENGINES FILE | sum DIRECTORY",
    help: "write takes GitHub's `needs` from NEEDS. ENGINES has a folder for each engine that the run built.",
    run(args) {
      const [verb, first, engines, file] = args;
      const what = required(first, verb === "sum" ? "DIRECTORY" : "SHA");
      if (verb === "busy") return busy(what);
      if (verb === "write") {
        const needs = required(process.env["NEEDS"], "NEEDS");
        return write(what, needs, required(engines, "ENGINES"), required(file, "FILE"));
      }
      if (verb !== "sum") throw new UsageError(`unknown verb ${verb ?? ""}`);
      console.log(sum(what));
      return 0;
    },
  },
  "blood-built": {
    summary: "Take the archives of an earlier run of blood.yml on the same commit (CI).",
    usage: "SHA DIRECTORY cli|desk...",
    help: "cli is phux and desk its app; one run must have them all. Output `run` names the run. It is empty when there is none whose archives a publish may have, and the log says why.",
    run([sha, into, ...products]) {
      const known = products.filter((each) => each === "cli" || each === "desk");
      if (known.length === 0 || known.length < products.length) throw new UsageError("cli or desk");
      return built(required(sha, "SHA"), required(into, "DIRECTORY"), known);
    },
  },
  "blood-deps": {
    summary: "Hand what a candidate compiled of crates.io to the next one (CI).",
    usage: "take TARGET TARGET-DIR | keep TARGET TARGET-DIR INTO",
    help: "take fills an empty TARGET-DIR from the newest green package run whose commit is on origin/BLOOD, if lock file, compiler and flags are the same. Output `run` names it, and is empty when all is to be compiled. keep packs it into the folder INTO; output `name` is what the artifact has to be called.",
    run([action, target, from, into]) {
      const [cpu, dir] = [required(target, "TARGET"), required(from, "TARGET-DIR")];
      if (action === "take") return takeDeps(cpu, dir);
      if (action === "keep") return keepDeps(cpu, dir, required(into, "INTO"));
      throw new UsageError("take or keep");
    },
  },
  "blood-carried": {
    summary: "Take the terminal client out of a built phux to sign it, or put it back",
    usage: "take|put PHUX FILE",
    run([verb, phux, file]) {
      if (verb !== "take" && verb !== "put") throw new UsageError(`unknown verb ${verb ?? ""}`);
      return (verb === "take" ? take : put)(required(phux, "PHUX"), required(file, "FILE"));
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
      const say = (line: string) => {
        console.log(line);
      };
      await packedCheck(required(archive, "ARCHIVE"), say);
      await packedTwoCheck(required(archive, "ARCHIVE"), say);
      return 0;
    },
  },
  "blood-size": {
    summary: "Fail when a packed archive is much larger than the one that its channel has now",
    usage: "ARCHIVE",
    async run(args) {
      const [archive, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      console.log(await sizeCheck(required(archive, "ARCHIVE"), process.env["GITHUB_TOKEN"]));
      return 0;
    },
  },
  "blood-upgrades": {
    summary: "Upgrade a server from one phux to a later one, and that one nine times to itself",
    usage: "1.x|2.0|all OLDER NEWER",
    help:
      "OLDER and NEWER are programs of the blood channel, as its archives have them.\n" +
      "`all` upgrades a server of each kind, side by side, by one command.",
    async run(args) {
      const [line, older, newer, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const which = required(line, "1.x, 2.0 or all");
      const programs = [required(older, "OLDER"), required(newer, "NEWER")] as const;
      const say = (said: string) => {
        console.log(said);
      };
      await (which === "all" ? allCheck(...programs, say) : upgradesCheck(which, ...programs, say));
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
  "blood-tui-check": {
    summary: "Drive the Blood client through every probe, then phux's end-to-end tests with it",
    usage: "--phux PATH --blood PATH [--jobs N] [PROBE...]",
    help: "PHUX is built with `blood-tui`. All must pass. With PROBE it runs those and no end-to-end tests.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          phux: { type: "string" },
          blood: { type: "string" },
          jobs: { type: "string", default: "4" },
        },
      });
      const phux = resolve(required(values.phux, "--phux"));
      const blood = resolve(required(values.blood, "--blood"));
      return check({ phux, blood }, positionals, Number(values.jobs));
    },
  },
};
