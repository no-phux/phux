import { spawnSync } from "node:child_process";

import { otherMajorProblem, protocolMajor } from "./version-gate.js";

/** The agent starts behind this. A server that is slow to answer changes nothing. */
const TIMEOUT_MS = 1_000;

export interface OwnPaneOptions {
  /** The `phux` to run; defaults to `$PHUX_BIN` in `env`, else `phux`. */
  readonly executable?: string;
  /** Told why the pane is not used, once. */
  readonly onProblem?: (problem: string) => void;
}

/**
 * `env`, without `PHUX_TERMINAL_ID` when phux finds this process does not run
 * in that pane.
 *
 * Every descendant of a pane inherits the variable, including a service that
 * left it, so an integration that trusts it reports for, mails as and guards
 * the wrong pane. phux decides (`pane_problem` of `phux status --json`); a
 * phux that does not say, because it is older or unreachable, changes nothing.
 *
 * A phux of another protocol major turns reporting off, and the problem says
 * which side to update. The same answer carries its protocol; a phux that gave
 * none, as one without a server does, is asked for it on its own.
 */
export function confirmOwnPane(env: NodeJS.ProcessEnv, options: OwnPaneOptions = {}): NodeJS.ProcessEnv {
  if (!env.PHUX_TERMINAL_ID?.trim()) return env;
  const executable = options.executable ?? (env.PHUX_BIN || "phux");
  const ask = (args: readonly string[], timeout: number) => spawnSync(executable, args, {
    env, encoding: "utf8", timeout, stdio: ["ignore", "pipe", "ignore"],
  });
  const { stdout, error } = ask(["status", "--json"], TIMEOUT_MS);
  const problem = paneProblem(stdout);
  if (problem !== undefined) {
    options.onProblem?.(`${problem}. This agent reports for no pane and gets no pane's mail; set PHUX_AGENT_ADDRESS to give it an address`);
    const { PHUX_TERMINAL_ID: _, ...confirmed } = env;
    return confirmed;
  }
  const major = protocolMajor(stdout, "client_protocol")
    ?? (error === undefined ? protocolMajor(ask(["runtime-info", "--json"], 1_000).stdout, "protocol") : undefined);
  const incompatible = otherMajorProblem(major);
  if (incompatible !== undefined) {
    options.onProblem?.(incompatible);
    return { ...env, PHUX_AGENT_REPORTING: "0" };
  }
  return env;
}

function paneProblem(stdout: string | null): string | undefined {
  try {
    const problem = (JSON.parse(stdout ?? "") as { readonly pane_problem?: unknown } | null)?.pane_problem;
    return typeof problem === "string" ? problem : undefined;
  } catch {
    return undefined;
  }
}
