// A download whose server may not be reached once: a build of many minutes is not lost by it.
import { status } from "./output.ts";
import { capture, ProcessError, type RunOptions } from "./process.ts";

/** Seconds before it is asked again. */
export const PAUSES: readonly number[] = [5, 15, 40];

/** What the other side decided. Git may add that the line was cut, so this counts first. */
const REFUSED =
  /returned error: 4(?!29)\d\d|HTTP 4(?!29)\d\d|not our ref|couldn't find remote ref|Repository not found|Authentication failed|could not read (?:Username|Password)|Permission denied/i;
const NETWORK =
  /Could not resolve|Failed to connect|Couldn't connect|Connection (?:reset|refused|timed out|closed)|timed out|too slow|Network is unreachable|No route to host|Empty reply|Recv failure|Send failure|early EOF|unexpected disconnect|hung up unexpectedly|RPC failed|SSL_ERROR|SSL connection|SSL connect|GnuTLS|TLS connect|returned error: (?:429|5\d\d)|HTTP (?:429|5\d\d)/i;

/** Whether git or curl, which said this, failed at the network and not at what was asked. */
export function isNetwork(said: string): boolean {
  return !REFUSED.test(said) && NETWORK.test(said);
}

/** Runs ARGV, which may run twice, and again while the network fails. Any other failure is final. */
export function download(
  argv: readonly string[],
  options: RunOptions = {},
  sleep: (ms: number) => void = Bun.sleepSync,
): string {
  // Only what is said in English is understood here.
  const env = { ...process.env, ...options.env, LC_ALL: "C" };
  for (let tries = 0; ; tries++) {
    try {
      return capture(argv, { ...options, env });
    } catch (error) {
      const pause = PAUSES[tries];
      if (!(error instanceof ProcessError) || !isNetwork(error.stderr) || pause === undefined)
        throw error;
      status("warn", `${error.message}; once more in ${String(pause)} s`);
      sleep(pause * 1000);
    }
  }
}
