// The compiler's stores. It keeps one for each folder it was run in, in the user's cache and not in the
// folder, so that a checkout that is removed leaves several hundred megabytes behind.
import { existsSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { str, table } from "../lib/value.ts";

export interface Store {
  readonly directory: string;
  /** The folder it was made for. */
  readonly of: string;
}

/** Of a package of phux, or of a workspace that phux's tools put together. */
const OURS =
  /\/blood(?:\/(?:\.work|bench|client|desktop|dev|engine|ghostty|edge|model|server|state|store|terminal|wire|words)(?:\/|$)|$)/;

export function storeRoot(env = process.env): string {
  const cache = env["XDG_CACHE_HOME"] ?? join(env["HOME"] ?? homedir(), ".cache");
  return join(env["BLOOD_CACHE_DIR"] ?? join(cache, "blood"), "v1/ws");
}

function madeFor(directory: string): string | undefined {
  try {
    const origin = readFileSync(join(directory, "origin"), "utf8");
    return str(table(JSON.parse(origin))["physical_path"]);
  } catch {
    // Another process is making or dropping it.
    return undefined;
  }
}

/** The stores of phux's own Blood, in every checkout. */
export function stores(root = storeRoot()): Store[] {
  if (!existsSync(root)) return [];
  return readdirSync(root).flatMap((name) => {
    const directory = join(root, name);
    const of = madeFor(directory);
    return of !== undefined && OURS.test(of) ? [{ directory, of }] : [];
  });
}

/** Drops those whose folder is gone; gives the folders. */
export function dropDeadStores(root = storeRoot()): string[] {
  const dead = stores(root).filter(({ of }) => !existsSync(of));
  for (const { directory } of dead) rmSync(directory, { recursive: true, force: true });
  return dead.map(({ of }) => of);
}

/**
 * Where the objects are that the compiler made when it was run in FOLDER, one directory for each format
 * it had. A workspace has one store for all of it.
 */
export function objectsOf(folder: string, root = storeRoot()): string[] {
  const around = stores(root).filter(({ of }) => folder === of || folder.startsWith(`${of}/`));
  return around.flatMap(({ directory }) =>
    readdirSync(directory)
      .map((format) => join(directory, format, "k2-objects"))
      .filter((objects) => existsSync(objects)),
  );
}
