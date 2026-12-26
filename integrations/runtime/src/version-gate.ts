import { PhuxError } from "./errors.js";
import { nodeProcessRunner, type ProcessRunner, type RunRequest } from "./runner.js";

/** The phux protocol majors whose commands and documents this integration knows. */
export const PROTOCOL_MAJORS: readonly number[] = [1, 2];

/** How long one answer holds, so a phux updated under a running agent is noticed. */
const RECHECK_MS = 30_000;
const CHECK_TIMEOUT_MS = 2_000;
const RUNTIME_INFO = ["runtime-info", "--json"];

let updateIntegration = "Update the phux integration";

/** Name the command that updates this package, for the message people see. */
export function setIntegrationUpdate(command: string): void {
  updateIntegration = `Run \`${command}\``;
}

/** The protocol major under `field` of a phux JSON document, when it says one. */
export function protocolMajor(stdout: string | null, field: "protocol" | "client_protocol"): number | undefined {
  try {
    const document = JSON.parse(stdout ?? "") as Readonly<Record<string, { readonly major?: unknown } | undefined>> | null;
    const major = document?.[field]?.major;
    return typeof major === "number" ? major : undefined;
  } catch {
    return undefined;
  }
}

/** Which side to update, or undefined when phux speaks one of these majors or does not say. */
export function otherMajorProblem(major: number | undefined): string | undefined {
  if (major === undefined || PROTOCOL_MAJORS.includes(major)) return undefined;
  const found = `phux speaks protocol ${major} and this integration speaks ${PROTOCOL_MAJORS.join(" and ")}`;
  return major > Math.max(...PROTOCOL_MAJORS)
    ? `This phux integration needs updating: ${found}. ${updateIntegration}, then restart this agent`
    : `phux needs updating: ${found}. Run \`phux update\``;
}

/**
 * A runner that asks phux for its protocol before the first command, again
 * after {@link RECHECK_MS}, and again after a command fails. A phux of another
 * major gets no command: it could take one to mean something else.
 */
export class VersionGate {
  private readonly answers = new Map<string, { readonly at: number; readonly problem: Promise<string | undefined> }>();

  constructor(private readonly inner: ProcessRunner, private readonly now: () => number = Date.now) {}

  readonly runner: ProcessRunner = async (request) => {
    if (request.args[0] !== RUNTIME_INFO[0]) await this.check(request);
    const result = await this.inner(request);
    if (result.exitCode !== 0) this.answers.delete(key(request));
    return result;
  };

  /** Throws `incompatible_version` for another major; `fresh` ignores the last answer. */
  async check(request: Pick<RunRequest, "executable" | "env" | "cwd">, fresh = false): Promise<void> {
    const id = key(request);
    let answer = this.answers.get(id);
    if (fresh || answer === undefined || this.now() - answer.at >= RECHECK_MS) {
      answer = { at: this.now(), problem: this.ask(request) };
      this.answers.set(id, answer);
    }
    const problem = await answer.problem;
    if (problem !== undefined) {
      throw new PhuxError("incompatible_version", problem, { argv: [request.executable, ...RUNTIME_INFO] });
    }
  }

  private async ask({ executable, env, cwd }: Pick<RunRequest, "executable" | "env" | "cwd">): Promise<string | undefined> {
    try {
      const { stdout } = await this.inner({
        executable, args: RUNTIME_INFO, timeoutMs: CHECK_TIMEOUT_MS,
        ...(env === undefined ? {} : { env }),
        ...(cwd === undefined ? {} : { cwd }),
      });
      return otherMajorProblem(protocolMajor(stdout, "protocol"));
    } catch {
      // The command itself reports a phux that cannot be started.
      return undefined;
    }
  }
}

function key({ executable, env, cwd }: Pick<RunRequest, "executable" | "env" | "cwd">): string {
  return JSON.stringify([executable, env?.PATH, cwd]);
}

/** Runs every phux command of an integration that brings no runner of its own. */
export const phuxGate = new VersionGate(nodeProcessRunner);

/** `report`, told of an incompatible phux once, not at every refused command. */
export function reportOnce(report: (error: unknown) => void): (error: unknown) => void {
  let told = false;
  return (error) => {
    if (error instanceof PhuxError && error.code === "incompatible_version") {
      if (told) return;
      told = true;
    }
    report(error);
  };
}
