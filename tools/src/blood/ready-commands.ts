import { parseArgs } from "node:util";
import { writeOutputs } from "../lib/actions.ts";
import { required, UsageError, type Command } from "../lib/command.ts";
import { edge, page, pageOfHead, phux, test, tests } from "./ready.ts";
import { takeTests } from "./same-rust.ts";

// What is not compiled again: for a developer, and in CI.
export const ready: Record<string, Command> = {
  "blood-same-rust": {
    summary: "Take the tests that an earlier commit compiled from the same Rust (CI).",
    usage: "tests CPU FILE [TARGETS E2E [--trial]]",
    help: "It looks for a green package run whose commit is on origin/main, and takes the archive of all compiled tests to FILE, if TARGETS (as PHUX_UNIT_TARGETS) and with E2E `true` the end-to-end tests are in it. With --trial the run may be any of this repository: never where something is published, or kept for that. Output `run` names that run, and is empty when they are to be compiled.",
    run([action, cpu, file, targets = "", e2e, trial]) {
      if (action !== "tests") throw new UsageError("tests");
      const [from, into] = [required(cpu, "CPU"), required(file, "FILE")];
      return takeTests(from, into, targets, e2e === "true", trial === "--trial");
    },
  },
  "blood-ready": {
    summary: "Build phux in Blood for a developer, and take what it carries ready-made.",
    usage:
      "phux FILE [--release] [--without-page] [--edge FILE | --without-edge] | test [PACKAGE...] | edge | page | tests | page-name",
    help: "phux builds blood/cli to FILE and puts phux-edge and the page of `phux web` into it, or the named edge. test runs Blood's own tests of the packages that differ from main, or of those named. edge and page print where theirs is: in ~/.cache/phux/ready, under a name made of its sources as they are now, committed or not. What is not there comes from a run on a commit of main or before this one, and is built when there is none or GitHub can't be asked. tests prints the archive of phux's tests of the committed Rust, or nothing while that is being changed. The last four of each stay. CI has to name the edge or leave it out, and the page too. Never for what is published. page-name writes in CI what a run has to call the page that it built.",
    async run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          release: { type: "boolean", default: false },
          "without-page": { type: "boolean", default: false },
          "without-edge": { type: "boolean", default: false },
          edge: { type: "string" },
        },
      });
      const [what, ...given] = positionals;
      if (values.edge !== undefined && values["without-edge"])
        throw new UsageError("--edge or --without-edge");
      const how = {
        release: values.release,
        page: !values["without-page"],
        edge: values.edge ?? !values["without-edge"],
      };
      if (what === "phux") return phux(required(given[0], "FILE"), how);
      if (what === "test") return test(given);
      if (what === "edge") console.log(edge());
      else if (what === "page") console.log(await page());
      else if (what === "tests") console.log(tests() ?? "");
      else if (what === "page-name") writeOutputs({ name: pageOfHead() });
      else throw new UsageError("phux, test, edge, page, tests or page-name");
      return 0;
    },
  },
};
