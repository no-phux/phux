import { resolve } from "node:path";
import { check as checkEdge, plan as planEdge, take as takeEdge } from "./edge-build.ts";
import { screensCheck } from "./screens.ts";
import { judges } from "./judge-commands.ts";
import { wordsCheck } from "./words.ts";
import { parseArgs } from "node:util";
import { required, UsageError, type Command } from "../lib/command.ts";
import { pageCheck, webBuild, webPage } from "./web-app.ts";
import { webTry } from "./web-try.ts";
import { desk, patchCheck, patchSpare } from "./desk.ts";
import { deskPage } from "./desk-page.ts";
import { deskLive } from "./desk-live.ts";
import { deskRun } from "./desk-run.ts";
import { voice } from "./voice.ts";
import { main as chooseLanes } from "./lanes.ts";
import { busy, sum, write } from "./proof.ts";
import { built } from "./built.ts";
import { isCarried, put, take } from "./carried.ts";
import { keep as keepPhux, take as takePhux, takeCompiler, takeTests } from "./same-rust.ts";
import { check as checkArchive } from "./test-archive.ts";
import { liveCheck } from "./live.ts";
import { pointerCheck } from "./live-pointer.ts";
import { besideCheck } from "./live-beside.ts";
import { olderCheck } from "./live-older.ts";
import { idleCheck } from "./live-idle.ts";
import { luaCheck, luaServerCheck } from "./live-lua.ts";
import { showsCheck } from "./live-shows.ts";
import { talkCheck } from "./live-talk.ts";
import { filesToJudge, hookFile, lint, lintGiven, lintWritten, warmFor } from "./lint.ts";
import { serverCheck } from "./live-server.ts";
import { serverChatCheck } from "./live-server-chat.ts";
import { serverFarCheck } from "./live-server-far.ts";
import { serverTilesCheck } from "./live-server-tiles.ts";
import { echoCheck, echoGate, parseSide } from "./echo.ts";
import { oldPhux, readPin, TYPING_PIN } from "../dev/old-phux.ts";
import { exitCheck } from "./outer-exits.ts";
import { packedServerCheck } from "./packed-server.ts";
import { sizeCheck } from "./size.ts";
import { packedCheck } from "./packed.ts";
import { allCheck, upgradesCheck } from "./upgrades.ts";
import { check } from "./run.ts";
import { store } from "./store.ts";
import { wire } from "./wire.ts";

export const commands: Record<string, Command> = {
  desk: {
    summary: "Run the pinned Blood compiler on the desktop app (blood/desktop)",
    usage:
      "build desk.main -o FILE | check | test . | run [--jobs N] [--out DIR] [--config FILE] [--may-skip NAME=REASON] SCRIPT... | live [--own | --socket PATH] [--preview phone|duo] [--release] | page",
    help: "`run` builds the app and drives it by each script against a throwaway phux server (blood/desktop/README.md), with the phux of this tree or the one that PHUX names. It ends with what was skipped and why; in CI a skip fails, unless --may-skip gives a reason for that script. `live` opens the app and starts it again after each change of its source, against a throwaway server, your own (--own) or the one at PATH. `page` drives a page of a real Chrome. Everything else goes to the compiler, whose paths are relative to blood/desktop. `check` then lints the files that differ from origin/blooddesk/main; CI lints all of them.",
    run(args) {
      if (args[0] === "run") return deskRun(args.slice(1));
      if (args[0] === "live") return deskLive(args.slice(1));
      if (args[0] === "page") return deskPage();
      const code = desk(args);
      if (code !== 0 || args[0] !== "check") return code;
      return lint(filesToJudge(), "Quick");
    },
  },
  voice: {
    summary: "Build the program that turns speech into text for the desktop app (blood/voice)",
    usage: "build voice.main -o FILE | check | test .",
    help: "It is put together from blood/voice, and from Hex and Blood at their pinned commits (.config/hex.json, .config/blood-toolchain.json). On Linux the first time needs cmake and takes a minute. The program is `phux-voice` beside the app; DESK_VOICE names another one for `desk run` and `desk live`. Everything goes to the compiler, whose paths are relative to blood/voice.",
    run: (args) => voice(args),
  },
  "web-app": {
    summary: "Build the client for a browser (blood/web)",
    usage: "build DIRECTORY | page DIRECTORY | check | test . | try PHUX",
    help: "`build` writes the page, its script and the module to DIRECTORY, and fails when the module is too large. `page` does the same for a phux.wasm that is there already. `check` checks the module, then the page. `try` uses `phux web` of the program PHUX in Chromium, on a server of its own. Everything else goes to the compiler.",
    run(args) {
      if (args[0] === "build") return webBuild(required(args[1], "DIRECTORY"));
      if (args[0] === "page") return webPage(resolve(required(args[1], "DIRECTORY")));
      if (args[0] === "try") return webTry(required(args[1], "PHUX"));
      const code = desk(args, "web");
      return code === 0 && args[0] === "check" ? pageCheck() : code;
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
  "blood-wire": {
    summary: "Write protocol 2 in Blood (blood/wire/made) from docs/spec/wire-schema-2.json",
    usage: "[--check]",
    help: "--check writes nothing, and fails when the files are not what the schema gives.",
    run(args) {
      const options = { check: { type: "boolean", default: false } } as const;
      return wire(parseArgs({ args, options }).values.check);
    },
  },
  "blood-store": {
    summary: "Build and test the server's store in Blood (blood/store)",
    usage: "build store.main -o FILE | check | test . | prove",
    help: "First it fetches SQLite and Lua as .config/sqlite.json and .config/lua.json pin them. `prove` holds the store against the Rust one: each opens what the other wrote, whole, damaged, and after a kill. Everything else goes to the compiler, whose paths are relative to blood/store.",
    run: (args) => store(args),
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
    usage: "CLIENT PHUX",
    help: "CLIENT is a built blood/client, PHUX a phux binary. Neither touches the running server.",
    async run(args) {
      const [client, phux, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const checks = [
        showsCheck,
        besideCheck,
        talkCheck,
        luaCheck,
        olderCheck,
        idleCheck,
        pointerCheck,
        liveCheck,
      ];
      for (const one of checks) {
        await one(required(client, "CLIENT"), required(phux, "PHUX"), (line) => {
          console.log(line);
        });
      }
      return 0;
    },
  },
  "blood-client-check": {
    summary: "Drive the Blood client against a throwaway server",
    usage: "CLIENT PHUX",
    async run(args) {
      const [client, phux, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      for (const one of [
        serverCheck,
        serverFarCheck,
        serverTilesCheck,
        serverChatCheck,
        luaServerCheck,
      ]) {
        await one(required(client, "CLIENT"), required(phux, "PHUX"), (line) => {
          console.log(line);
        });
      }
      return 0;
    },
  },
  "blood-lanes": {
    summary: "Choose blood.yml's jobs by what changed since its last green commit (CI).",
    usage: "BRANCH [--everything] [--x86] [--released] [--beside] [--only NAMES]",
    help: "--beside leaves out what ci.yml tries of the same push. --x86: only phux's tests on x86_64, unless they have passed on these files. --released says that this run builds the release archives, which need the engine. NAMES are of pool, client, desktop, rune and rest, with spaces.",
    run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          everything: { type: "boolean", default: false },
          x86: { type: "boolean", default: false },
          released: { type: "boolean", default: false },
          beside: { type: "boolean", default: false },
          only: { type: "string", default: "" },
        },
      });
      const names = values.only.split(/[\s,]+/).filter((name) => name !== "");
      const { everything, x86, released, beside } = values;
      const options = { everything, x86, released, beside, names };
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
  "blood-same-rust": {
    summary: "Make phux of one that an earlier commit compiled from the same Rust (CI).",
    usage: "take TARGET PHUX CLIENT PAGE CHANNEL | keep TARGET | tests CPU FILE [TARGETS E2E]",
    help: "take looks for a green package run whose commit is on origin/main, and puts CLIENT, PAGE (`phux.page` of `web-app build`) and the name of this commit on CHANNEL into its phux. Output `run` names it, and is empty when phux is to be compiled. keep says in output `name` what the artifact of a compiled one has to be called. tests takes the archive of all compiled tests to FILE in the same way, if TARGETS (as PHUX_UNIT_TARGETS) and with E2E `true` the end-to-end tests are in it.",
    run([action, target, phux, client = "", last, channel]) {
      const cpu = required(target, "TARGET");
      if (action === "keep") return keepPhux(cpu);
      if (action === "tests")
        return takeTests(cpu, required(phux, "FILE"), client, last === "true");
      if (action === "take")
        return takePhux(
          required(channel, "CHANNEL"),
          cpu,
          required(phux, "PHUX"),
          required(client, "CLIENT"),
          required(last, "PAGE"),
        );
      throw new UsageError("take, keep or tests");
    },
  },
  "blood-edge": {
    summary:
      "Find the phux-edge that a build of phux carries, or say which are to be compiled (CI).",
    usage: "plan all|linux|macos | take TARGET FILE | check PROGRAM",
    help: "An edge is the same as long as nothing changed of what goes into it: its crates, the lock file, the compiler and what builds it. It comes from this run, or from a green package run whose commit is on origin/main. plan says in output `missing` which systems have none, each with the name that its artifact has to get. take fails when there is none. check reads what cargo wrote beside a compiled one, and fails if it was made of a file that does not count.",
    run([action, what, file]) {
      if (action === "plan") return planEdge(required(what, "HOSTS"));
      if (action === "take") return takeEdge(required(what, "TARGET"), required(file, "FILE"));
      if (action === "check") return checkEdge(required(what, "PROGRAM"));
      throw new UsageError("plan, take or check");
    },
  },
  "blood-test-archive": {
    summary: "Fail unless an archive of compiled tests has every program that is to run (CI).",
    usage: "FILE TARGETS E2E",
    run([file, targets = "", e2e]) {
      return checkArchive(required(file, "FILE"), targets, e2e === "true");
    },
  },
  "blood-compiler": {
    summary: "Take the Blood compiler that an earlier run kept (CI).",
    usage: "NAME FILE [--trial]",
    help: "NAME is the artifact, and FILE gets the tar in it. It comes from this run, from a green package run whose commit is on origin/main or origin/BLOOD, or from a push to one of them in which the jobs that try the compiler were green. With --trial it may be of any run of this repository: never where something is published, or kept for that. Output `run` is empty when there is none.",
    run([name, file, trial]) {
      return takeCompiler(required(name, "NAME"), required(file, "FILE"), trial === "--trial");
    },
  },
  "blood-carried": {
    summary:
      "Take the terminal client, the edge or the page of phux web out of a built phux, or put one in",
    usage: "take|put client|edge|page PHUX FILE",
    run([verb, what = "", phux, file]) {
      if (verb !== "take" && verb !== "put") throw new UsageError(`unknown verb ${verb ?? ""}`);
      if (!isCarried(what)) throw new UsageError("client, edge or page");
      return (verb === "take" ? take : put)(what, required(phux, "PHUX"), required(file, "FILE"));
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
      await packedServerCheck(required(archive, "ARCHIVE"), say);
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
    usage: "2.0|all OLDER NEWER",
    help:
      "OLDER and NEWER are programs of the blood channel, as its archives have them.\n" +
      "`all` upgrades a 2.0 server beside one of the last 1.x (.config/old-phux.json), which goes on with\n" +
      "its own program.",
    async run(args) {
      const [line, older, newer, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const which = required(line, "2.0 or all");
      if (which !== "2.0" && which !== "all")
        throw new UsageError(`${which} is neither 2.0 nor all`);
      const programs = [required(older, "OLDER"), required(newer, "NEWER")] as const;
      const say = (said: string) => {
        console.log(said);
      };
      await (which === "all" ? allCheck(...programs, say) : upgradesCheck(...programs, say));
      return 0;
    },
  },
  "blood-echo": {
    summary:
      "Time typed letters until they are drawn, and count frames, for one phux or several in turn",
    usage: "SIDE... | --gate [--late MS] [--rounds N] [--letters N] [BEFORE] AFTER",
    help:
      "A side is PHUX, which attaches with the client that it carries, or PHUX=CLIENT. All must be\n" +
      "release builds. The sides are open at once and get a letter in turn. --gate has BEFORE twice, to\n" +
      "learn how much it differs from itself, and fails when AFTER is slower. --late has AFTER answer so\n" +
      "much later, which must fail: that is how to tell that the gate sees it.\n" +
      `Without BEFORE it is the build that ${TYPING_PIN} names.`,
    async run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          gate: { type: "boolean", default: false },
          late: { type: "string" },
          rounds: { type: "string", default: "3" },
          letters: { type: "string", default: "200" },
        },
      });
      const say = (line: string) => {
        console.log(line);
      };
      const [rounds, letters] = [Number(values.rounds), Number(values.letters)];
      if (!values.gate) {
        required(positionals[0], "SIDE");
        await echoCheck(positionals, rounds, letters, say);
        return 0;
      }
      const after = parseSide(required(positionals.pop(), "AFTER"));
      const [before = oldPhux(readPin(TYPING_PIN)), ...rest] = positionals;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const slow = { ...after, late: Number(values.late ?? 0) };
      const was = parseSide(before);
      return (await echoGate(was, slow, { rounds, letters }, say)) ? 1 : 0;
    },
  },
  "blood-exits": {
    summary: "Leave the Blood client in every way and look at the terminal it was in",
    usage: "CLIENT PHUX",
    help: "It fails when the client leaves a mode, a setting or an answer behind.",
    async run([client, phux]) {
      const say = (line: string) => {
        console.log(line);
      };
      const traces = await exitCheck(required(client, "CLIENT"), required(phux, "PHUX"), say);
      return traces === 0 ? 0 : 1;
    },
  },
  "blood-tui-check": {
    summary: "Drive the Blood client through every probe, then phux's end-to-end tests with it",
    usage: "--phux PATH --blood PATH [--jobs N] [PROBE...]",
    help: "All must pass. With PROBE it runs those and no end-to-end tests.",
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
  ...judges,
};
