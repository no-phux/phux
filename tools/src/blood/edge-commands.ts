// The commands for what phux carries: its edge, and the page of `phux web`.
import { required, UsageError, type Command } from "../lib/command.ts";
import { isCarried, put, take } from "./carried.ts";
import { check, fits, plan, take as takeEdge } from "./edge-build.ts";

export const edges: Record<string, Command> = {
  "blood-edge": {
    summary:
      "Find the phux-edge that a build of phux carries, or say which are to be compiled (CI).",
    usage: "plan all|linux|macos CHANNEL | take TARGET FILE CHANNEL | check PROGRAM | fits PROGRAM",
    help: "An edge is the same as long as nothing changed of what goes into it: its crates, the lock file, the compiler and what builds it. It comes from this run, or from a green package run whose commit is on origin/main; for the CHANNEL stable only from this run. plan says in output `missing` which systems have none, each with the name that its artifact has to get. take fails when there is none. check reads what cargo wrote beside a compiled one, and fails if it was made of a file that does not count, or does not fit. fits says alone whether PROGRAM, stripped, has room in phux, before phux is built, and warns from nine tenths of the room on.",
    run([action, what, file, channel]) {
      if (action === "plan") return plan(required(what, "HOSTS"), required(file, "CHANNEL"));
      if (action === "take") {
        const [target, into] = [required(what, "TARGET"), required(file, "FILE")];
        return takeEdge(target, into, required(channel, "CHANNEL"));
      }
      if (action === "check") return check(required(what, "PROGRAM"));
      if (action === "fits") return fits(required(what, "PROGRAM"));
      throw new UsageError("plan, take, check or fits");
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
};
