import { UsageError, type Command } from "../lib/command.ts";
import { bloodP2p } from "./blood-p2p.ts";
import { bloodClient, bloodPhux } from "./blood-client.ts";
import { bloodEngine, installBlood, rollBlood } from "./blood.ts";
import { DOCTOR_SCOPES, doctor, isDoctorScope } from "./doctor.ts";
import { readSuites } from "../blood/suites.ts";
import { e2eAssignments, selectE2e } from "./e2e.ts";
import { claim, DEFAULT_LEASE_SECONDS, release, verify } from "./lease.ts";
import { healMbxTarget } from "./mbx-target.ts";
import { oldPhux } from "./old-phux.ts";
import { prune } from "./prune.ts";
import { installZig, isRustScope, nativeSmoke, RUST_SCOPES, setupRust } from "./setup.ts";
import { testReport } from "./test-report.ts";

function oneScope<T extends string>(
  args: string[],
  fallback: T,
  valid: (value: string) => value is T,
): T {
  if (args.length > 1) throw new UsageError(`unexpected ${args.slice(1).join(" ")}`);
  const scope = args[0] ?? fallback;
  if (!valid(scope)) throw new UsageError(`unknown scope ${scope}`);
  return scope;
}

export const commands: Record<string, Command> = {
  doctor: {
    summary: "Check one work area's prerequisites; never installs anything.",
    usage: `[${DOCTOR_SCOPES.join("|")}]`,
    help: "Works before just is installed. The default scope is native.",
    run: (args) => doctor(oneScope(args, "native", isDoctorScope)),
  },
  "setup-rust": {
    summary: "Install the pinned Rust with rustup, plus a scope's opt-in components (native CI).",
    usage: `[${RUST_SCOPES.join("|")}]`,
    run: (args) => setupRust(oneScope(args, "core", isRustScope)),
  },
  "install-zig": {
    summary: "Install the release-pinned Zig under DIRECTORY; prints only its bin directory.",
    usage: "DIRECTORY",
    run(args) {
      const [directory, ...rest] = args;
      if (directory === undefined || rest.length > 0) {
        throw new UsageError("takes one DIRECTORY (prints the compiler directory)");
      }
      return installZig(directory);
    },
  },
  "install-blood": {
    summary:
      "Take the pinned Blood compiler from our CI into DIRECTORY; prints only the compiler's directory.",
    usage: "DIRECTORY",
    run(args) {
      const [directory, ...rest] = args;
      if (directory === undefined || rest.length > 0) {
        throw new UsageError("takes one DIRECTORY (prints the compiler directory)");
      }
      return installBlood(directory);
    },
  },
  "old-phux": {
    summary:
      "Download the released phux 1.x that the old client's tests start; prints only its path.",
    run() {
      console.log(oldPhux());
      return 0;
    },
  },
  "blood-engine": {
    summary: "Build phux's Blood engine under DIRECTORY; prints only the prefix for GHOSTTY_DIR.",
    usage: "DIRECTORY [TARGET]",
    run(args) {
      const [directory, target, ...rest] = args;
      if (directory === undefined || rest.length > 0) {
        throw new UsageError("takes a DIRECTORY and at most one Blood TARGET, such as ios-arm64");
      }
      return bloodEngine(directory, target);
    },
  },
  "blood-p2p": {
    summary: "Build blood-p2p under DIRECTORY; prints only the prefix for PHUX_P2P_DIR.",
    usage: "DIRECTORY [TARGET]",
    help: "For this host its relay is built too, which the tests of phux-p2p start.",
    run(args) {
      const [directory, target, ...rest] = args;
      if (directory === undefined || rest.length > 0) {
        throw new UsageError("takes a DIRECTORY and at most one Blood TARGET, such as ios-arm64");
      }
      return bloodP2p(directory, target);
    },
  },
  "blood-client": {
    summary: "Build the Blood terminal client for a release, with the compiler under DIRECTORY.",
    usage: "DIRECTORY FILE",
    run(args) {
      const [directory, file, ...rest] = args;
      if (directory === undefined || file === undefined || rest.length > 0) {
        throw new UsageError("takes the compiler's DIRECTORY and the FILE to write");
      }
      return bloodClient(directory, file);
    },
  },
  "blood-phux": {
    summary:
      "Build phux in Blood for a release, with the compiler under DIRECTORY and no edge in it yet.",
    usage: "DIRECTORY FILE",
    run(args) {
      const [directory, file, ...rest] = args;
      if (directory === undefined || file === undefined || rest.length > 0) {
        throw new UsageError("takes the compiler's DIRECTORY and the FILE to write");
      }
      return bloodPhux(directory, file);
    },
  },
  "roll-blood": {
    summary: "Move the Blood pin to its newest green commit and print it; nothing if unreleased.",
    usage: "[COMMIT]",
    help: "COMMIT is one that an earlier roll-blood printed, for another machine of the same run.",
    run(args) {
      const [commit, ...rest] = args;
      const isOne = commit === undefined || /^[0-9a-f]{40}$/.test(commit);
      if (rest.length > 0 || !isOne) throw new UsageError("takes one full COMMIT at most");
      return rollBlood(undefined, commit);
    },
  },
  "native-smoke": {
    summary: "Native contributor smoke: doctor, codec and VT tests, CLI and MCP build.",
    run: () => nativeSmoke(),
  },
  "test-report": {
    summary: "Run the unit pool to the end; report only failures --base does not explain.",
    usage: "[--base REF] [nextest args...]",
    help: "Other arguments replace the workspace selection, e.g. -p phux-server.",
    run(args) {
      let base = "";
      let rest = args;
      if (args[0] === "--base") {
        const ref = args[1];
        if (ref === undefined || ref === "") throw new UsageError("--base needs a ref");
        base = ref;
        rest = args.slice(2);
      }
      return testReport(base, rest);
    },
  },
  "worktree-lease": {
    summary: "Claim, verify or release this worktree's agent-session lease (exit 3 refuses).",
    usage: "claim|verify|release [CALLER]",
    run(args) {
      const [op, label = "just", ...rest] = args;
      if (rest.length > 0) throw new UsageError(`unexpected ${rest.join(" ")}`);
      const dir = process.cwd();
      switch (op) {
        case "claim": {
          const code = claim(dir, label);
          if (code !== 0) return code;
          // Repair pruned mbx links before recipes enter their Cargo workspace.
          healMbxTarget(dir);
          return 0;
        }
        case "verify":
          return verify(dir, label);
        case "release":
          return release(dir, label);
        default:
          throw new UsageError("choose claim, verify or release");
      }
    },
  },
  "worktree-prune": {
    summary: "Prune idle linked worktrees: remove landed clean ones, drop build output elsewhere.",
    usage: "[--apply] [--outputs-only] [--idle-hours N]",
    help: [
      "  --apply         act instead of reporting (dry run by default)",
      "  --outputs-only  never remove a worktree; only prune build output",
      "  --idle-hours N  minimum quiet time before a worktree counts as idle (6)",
      "Environment: PHUX_PRUNE_BASE (default origin/main), PHUX_WORKTREE_LEASE_SECONDS.",
    ].join("\n"),
    run(args) {
      let apply = false;
      let remove = true;
      let idle = "6";
      for (let index = 0; index < args.length; index += 1) {
        const arg = args[index];
        if (arg === "--apply") apply = true;
        else if (arg === "--outputs-only") remove = false;
        else if (arg === "--idle-hours") {
          index += 1;
          idle = args[index] ?? "";
          if (idle === "") throw new UsageError("--idle-hours needs a value");
        } else throw new UsageError(`unknown argument: ${arg}`);
      }
      if (!/^\d+$/.test(idle)) throw new UsageError("--idle-hours must be a whole number");
      return prune({
        apply,
        remove,
        idleHours: Number(idle),
        base: process.env["PHUX_PRUNE_BASE"] || "origin/main",
        leaseSeconds: Number(process.env["PHUX_WORKTREE_LEASE_SECONDS"] || DEFAULT_LEASE_SECONDS),
      });
    },
  },
  "e2e-select": {
    summary: "Print the e2e lane's selection for PHUX_UNIT_TARGETS as bash assignments (eval).",
    run() {
      const { judges } = readSuites();
      const selection = selectE2e(process.env["PHUX_UNIT_TARGETS"] ?? "", judges);
      console.log(e2eAssignments(selection, judges));
      return 0;
    },
  },
};
