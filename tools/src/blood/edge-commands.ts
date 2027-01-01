// The commands for what phux carries: its edge, and the page of `phux web`.
import { required, UsageError, type Command } from "../lib/command.ts";
import { isCarried, put, take } from "./carried.ts";

export const edges: Record<string, Command> = {
  "blood-carried": {
    summary: "Take the edge or the page of phux web out of a built phux, or put one in",
    usage: "take|put edge|page PHUX FILE",
    run([verb, what = "", phux, file]) {
      if (verb !== "take" && verb !== "put") throw new UsageError("take or put");
      if (!isCarried(what)) throw new UsageError("edge or page");
      return (verb === "take" ? take : put)(what, required(phux, "PHUX"), required(file, "FILE"));
    },
  },
};
