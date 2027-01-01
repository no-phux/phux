// Puts new bytes under the name of an asset that people download at any moment.
//
// `gh release upload --clobber` deletes the old asset first, and GitHub may then refuse the new one: on
// 2027-01-01 blood.json was gone that way, and nobody on blood could update. Here the new file is uploaded
// whole under another name, and then only names change. The old one goes last.
import { basename } from "node:path";
import { Failure } from "../lib/command.ts";
import { gh } from "../lib/github.ts";
import { ProcessError } from "../lib/process.ts";
import { list, str, table, type Table } from "../lib/value.ts";

const NEW = ".new";
const OLD = ".old";
const PAUSES_MS = [2_000, 5_000, 15_000, 40_000];

/** What the steps here need of GitHub, so that a test can refuse them one by one. */
export interface Assets {
  list(): Table[];
  /** Under `name`, in the place of a file that is there. */
  upload(path: string, name: string): void;
  rename(id: number, name: string): void;
  remove(id: number): void;
  pause(ms: number): void;
}

const refusedForNow = (error: unknown): boolean =>
  error instanceof ProcessError &&
  /HTTP 5\d\d|HTTP 429|timeout|timed out|connection|EOF/i.test(error.stderr);

/** Runs `step` again when GitHub did not take it for now. Each step here may run twice. */
export function again<T>(pause: (ms: number) => void, step: () => T): T {
  for (const ms of PAUSES_MS) {
    try {
      return step();
    } catch (error) {
      if (!refusedForNow(error)) throw error;
      console.log(`::warning::${String(error)}; once more in ${ms / 1000} s`);
      pause(ms);
    }
  }
  return step();
}

/** The asset people get under `name`: also when a replacement stopped between its two names. */
export function assetNamed(assets: readonly Table[], name: string): Table | undefined {
  const named = (wanted: string) => assets.find((asset) => asset["name"] === wanted);
  return named(name) ?? named(name + OLD);
}

/** Replaces or adds each of `paths` under its own name. */
export function replaceAssets(assets: Assets, paths: readonly string[]): void {
  const step = <T>(run: () => T): T => again((ms) => assets.pause(ms), run);
  const id = (name: string): number | undefined => {
    const found = step(() => assets.list()).find((asset) => asset["name"] === name)?.["id"];
    return typeof found === "number" ? found : undefined;
  };
  const remove = (name: string): void => {
    // Asked again each time, as one that was refused may have been done.
    step(() => {
      const found = id(name);
      if (found !== undefined) assets.remove(found);
    });
  };
  const names = paths.map((path) => basename(path));
  for (const path of paths) step(() => assets.upload(path, basename(path) + NEW));
  for (const name of names) {
    const [before, after] = [id(name), id(name + NEW)];
    if (after === undefined) throw new Failure(`${name}${NEW} is not there after its upload`);
    if (before !== undefined) {
      remove(name + OLD);
      step(() => assets.rename(before, name + OLD));
    }
    try {
      step(() => assets.rename(after, name));
    } catch (error) {
      if (before !== undefined) step(() => assets.rename(before, name));
      throw error;
    }
  }
  for (const name of names) remove(name + OLD);
}

/** The assets of the release `tag` in `repository`. */
export function assetsOn(repository: string, tag: string): Assets {
  const asset = (id: number): string => `repos/${repository}/releases/assets/${id}`;
  const release = (): Table =>
    table(JSON.parse(gh(["api", `repos/${repository}/releases/tags/${tag}`])));
  return {
    list: () => list(release()["assets"]).map(table),
    upload: (path, name) => {
      const url = (str(release()["upload_url"]) ?? "").replace(/\{.*$/, "");
      const old = list(release()["assets"])
        .map(table)
        .find((each) => each["name"] === name)?.["id"];
      if (typeof old === "number") gh(["api", "-X", "DELETE", asset(old)]);
      const type = "Content-Type: application/octet-stream";
      gh([
        "api",
        "-X",
        "POST",
        `${url}?name=${encodeURIComponent(name)}`,
        "-H",
        type,
        "--input",
        path,
      ]);
    },
    rename: (id, name) => void gh(["api", "-X", "PATCH", asset(id), "-f", `name=${name}`]),
    remove: (id) => void gh(["api", "-X", "DELETE", asset(id)]),
    pause: (ms) => Bun.sleepSync(ms),
  };
}
