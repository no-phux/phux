import { parseArgs } from "node:util";
import { describe, UsageError, type Command } from "../lib/command.ts";
import { ROOT } from "../lib/repo.ts";
import { check, fetchRelease, install, type Lock } from "./brand.ts";
import { update } from "./update.ts";

const OPERATIONS = ["check", "sync", "restore"];

export const commands: Record<string, Command> = {
  brand: {
    summary: "Verify committed brand assets, install a checksummed release, or restore the pin.",
    usage: "check|sync|restore [--root DIR] [--archive ZIP --sha256 HEX]",
    help: "sync requires --archive and --sha256; restore downloads the pinned public archive",
    async run(args) {
      const { values, positionals } = parseArgs({
        args,
        allowPositionals: true,
        options: {
          root: { type: "string", default: ROOT },
          archive: { type: "string" },
          sha256: { type: "string" },
        },
      });
      const [operation, ...extra] = positionals;
      if (operation === undefined || !OPERATIONS.includes(operation) || extra.length > 0) {
        throw new UsageError(`expected one of ${OPERATIONS.join(", ")}`);
      }
      const { root, archive, sha256 } = values;
      if (operation === "sync" && !(archive && sha256)) {
        throw new UsageError("sync requires --archive and --sha256; restore uses the existing pin");
      }
      let lock: Lock;
      try {
        if (operation === "check") lock = check(root);
        else if (operation === "restore") lock = await fetchRelease(root);
        else lock = install(root, archive ?? "", sha256 ?? "");
      } catch (error) {
        console.error(`brand: ${describe(error)}`);
        return 1;
      }
      console.log(`brand: ${lock.consumer} verified release ${lock.version}`);
      return 0;
    },
  },
  "brand-update": {
    summary: "Propose an immutable phux-brand release to every consumer repository (CI).",
    usage: "[--version X.Y.Z] [--allow-rollback]",
    run(args) {
      const { values } = parseArgs({
        args,
        options: {
          version: { type: "string" },
          "allow-rollback": { type: "boolean", default: false },
        },
      });
      if (values["allow-rollback"] && !values.version) {
        throw new UsageError("rollback requires an explicit --version");
      }
      update(values.version, values["allow-rollback"]);
      return 0;
    },
  },
};
