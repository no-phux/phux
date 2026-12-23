import { required, UsageError, type Command } from "../lib/command.ts";
import { liveCheck } from "./live.ts";

export const commands: Record<string, Command> = {
  "blood-client-live": {
    summary: "Drive the Blood client against a throwaway server and compare it with phux snapshot",
    usage: "CLIENT PHUX",
    help: "CLIENT is a built blood/client, PHUX a phux binary. Neither touches the running server.",
    async run(args) {
      const [client, phux, ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      await liveCheck(required(client, "CLIENT"), required(phux, "PHUX"), (line) => {
        console.log(line);
      });
      return 0;
    },
  },
};
