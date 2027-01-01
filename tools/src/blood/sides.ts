// Two servers of different builds side by side, each with the phux-edge that came out of its own program. What one
// clears away is never the other's, and of its own earlier builds nothing stays.
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { describe, Failure } from "../lib/command.ts";
import { name, replace } from "../release/build-name.ts";
import { type Env, Home, run } from "./packed.ts";

/** No commit is called so. */
const commit = (digit: number): string => String(digit).repeat(40);

/** PROGRAM has to be of `next` or `blood`, with an edge in it. */
export async function sidesCheck(program: string, say: (line: string) => void): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bs.")));
  for (const folder of ["run", "bin", "one", "two"])
    mkdirSync(join(home.folder, folder), { mode: 0o700 });
  home.configure();
  const sides = ["one", "two"].map((side, at) => {
    const phux = join(home.folder, side, "phux");
    const env = { ...home.env, PHUX_SOCKET: join(home.folder, "run", side) };
    copyFileSync(program, phux);
    return { side, phux, env, becomes: (build: number) => renamed(phux, build), first: at + 1 };
  });
  /** The edges that the server on the socket called SIDE keeps. */
  const kept = (side: string): string[] => {
    const files = readdirSync(home.folder, { recursive: true, encoding: "utf8" });
    const own = files.filter((file) => file.includes("/builds/") && basename(file) === "phux-edge");
    return own.filter((file) => (file.split("/builds/")[0] ?? "").endsWith(side)).toSorted();
  };
  const one = (side: string): string => {
    const [edge, ...more] = kept(side);
    if (edge === undefined || more.length > 0)
      throw new Failure(`server ${side} keeps ${String(more.length + (edge ? 1 : 0))} edges`);
    return edge;
  };
  const [left, right] = sides;
  if (left === undefined || right === undefined) throw new Failure("there are two");
  try {
    for (const { phux, env, becomes, first } of sides) {
      becomes(first);
      await run([phux, "server", "--ensure"], env);
      await asks(phux, env);
    }
    const [theirs, before] = [one(left.side), one(right.side)];
    right.becomes(3);
    await run([right.phux, "upgrade", "--json"], right.env);
    await asks(right.phux, right.env);
    if (one(right.side) === before)
      throw new Failure("the next build has the edge of the one before");
    if (one(left.side) !== theirs) throw new Failure("another server's edge was taken away");
    for (const { phux, env } of sides) await run([phux, "ls"], env);
    await asks(left.phux, left.env);
    if (!existsSync(join(home.folder, theirs))) throw new Failure("a server lost its edge");
    say("ok  2.0: two servers of two builds keep each its own edge, and no earlier one");
  } finally {
    for (const { phux, env } of sides)
      await run([phux, "server", "stop", "--yes"], env).catch(() => "");
    rmSync(home.folder, { recursive: true, force: true });
  }
}

/** A command has the edge in a folder that all builds share. Nobody answers it. */
async function asks(phux: string, env: Env): Promise<void> {
  const why = await run([phux, "ls", "--remote", "nobody.invalid"], env).catch(describe);
  if (!why.includes("nobody.invalid is not a registered host"))
    throw new Failure(`the edge was not asked: ${why}`);
}

function renamed(phux: string, build: number): void {
  const program = readFileSync(phux);
  name(program, "blood", commit(build), []);
  replace(phux, program);
}
