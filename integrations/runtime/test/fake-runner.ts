import { PhuxError } from "../src/errors.js";
import type { ProcessResult, ProcessRunner, RunRequest } from "../src/runner.js";

/** Scripted process runners for the CLI adapter tests. */
export const completed = (stdout: string, exitCode = 0, stderr = ""): ProcessResult => ({
  termination: "completed",
  exitCode,
  stdout,
  stderr,
});

export function fakeRunner(result: ProcessResult): { runner: ProcessRunner; requests: RunRequest[] } {
  const requests: RunRequest[] = [];
  return {
    requests,
    runner: async (request) => {
      requests.push(request);
      return result;
    },
  };
}

/** A runner that answers each request with the next scripted output, in order. */
export function scriptedRunner(outputs: ProcessResult[]): { runner: ProcessRunner; requests: RunRequest[] } {
  const requests: RunRequest[] = [];
  return {
    requests,
    runner: async (request) => {
      requests.push(request);
      const result = outputs.shift();
      if (result === undefined) throw new Error("unexpected request");
      return result;
    },
  };
}

export function expectCode(code: PhuxError["code"]): (error: unknown) => boolean {
  return (error) => error instanceof PhuxError && error.code === code;
}
