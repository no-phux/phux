import { expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { dropDeadStores, objectsOf, storeRoot, stores } from "./blood-stores.ts";

test("only the store of a phux checkout that is gone is dropped", () => {
  const base = mkdtempSync(join(tmpdir(), "blood-stores-"));
  try {
    const root = join(base, "ws");
    const store = (name: string, origin: string): string => {
      mkdirSync(join(root, name, "f36"), { recursive: true });
      writeFileSync(join(root, name, "origin"), origin);
      return join(root, name);
    };
    const of = (path: string): string => JSON.stringify({ version: 1, physical_path: path });
    const here = join(base, "here/blood/client");
    mkdirSync(here, { recursive: true });
    const kept = [
      store("live", of(here)),
      store("another-project", of(join(base, "gone/tool"))),
      store("unread", "{"),
    ];
    const gone = [
      join(base, "gone/blood"),
      join(base, "gone/blood/engine"),
      join(base, "gone/blood/.work/desk"),
      join(base, "gone/blood/dev"),
    ];
    const dead = gone.map((path, at) => store(`dead-${at}`, of(path)));
    expect(dropDeadStores(root).toSorted()).toEqual(gone.toSorted());
    expect(kept.map((path) => existsSync(path))).toEqual([true, true, true]);
    expect(dead.map((path) => existsSync(path))).toEqual([false, false, false, false]);
    expect(stores(root)).toEqual([{ directory: join(root, "live"), of: here }]);
    expect(stores(join(base, "none"))).toEqual([]);
    expect(objectsOf(here, root)).toEqual([]);
    const objects = join(root, "live/f36/k2-objects");
    mkdirSync(objects);
    expect(objectsOf(here, root)).toEqual([objects]);
    expect(objectsOf(join(here, "net"), root)).toEqual([objects]);
    expect(objectsOf(`${here}-2`, root)).toEqual([]);
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
});

test("the stores are where the compiler looks for them", () => {
  expect(storeRoot({ HOME: "/h" })).toBe("/h/.cache/blood/v1/ws");
  expect(storeRoot({ HOME: "/h", XDG_CACHE_HOME: "/c" })).toBe("/c/blood/v1/ws");
  expect(storeRoot({ HOME: "/h", BLOOD_CACHE_DIR: "/b" })).toBe("/b/v1/ws");
});
