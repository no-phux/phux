// The phux in Rust has to put the client that it carries into a folder before it can attach. This goes with it.
import { chmodSync, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import type { Attach, Attempt, Env, Home } from "./packed.ts";

const attached = async (one: Attach): Promise<void> => {
  await one.shown();
  await one.detach();
};

const refused = async (one: Attach): Promise<void> => {
  await one.ended(1);
  const why = one.output.split("\n").filter((line) => line.includes("cannot start"));
  if (why.length !== 1) throw new Failure(`not one line with the reason:\n${one.output}`);
};

/** SESSION are the words that attach here, and FAR those with the variables that attach by ssh. */
export async function carriedCases(
  home: Home,
  attempt: Attempt,
  session: readonly string[],
  [far, link]: readonly [readonly string[], Env],
): Promise<void> {
  // Nowhere to put the client: a file is where its directory should be.
  const directory = join(home.folder, ".local/state/phux/blood-ui");
  const beside = join(home.folder, "run/phux/blood-ui");
  if (!existsSync(directory)) throw new Failure(`the client is not in ${directory}`);
  rmSync(directory, { recursive: true });
  writeFileSync(directory, "");
  mkdirSync(join(home.folder, "run/phux"), { recursive: true, mode: 0o700 });
  await attempt("a client that has no place in the state directory", session, attached);
  if (!existsSync(beside)) throw new Failure(`the client is not in ${beside}`);
  rmSync(beside, { recursive: true });
  writeFileSync(beside, "");
  await attempt("a client that has no place at all", session, refused);
  await attempt("the same with --ssh", far, refused, link);
  rmSync(beside);
  rmSync(directory);

  await attempt("a client written anew", session, attached);
  for (const name of readdirSync(directory)) chmodSync(join(directory, name), 0o600);
  await attempt("a client that may not be run is written anew", session, attached);
  rmSync(directory, { recursive: true });
}
