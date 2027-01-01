import { expect, test } from "bun:test";
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { keep, look, prune } from "./kept.ts";

function within(act: (all: string) => void): void {
  const work = mkdtempSync(join(tmpdir(), "phux-kept."));
  try {
    act(join(work, "all"));
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

const writes =
  (text: string) =>
  (path: string): boolean => {
    writeFileSync(path, text);
    return true;
  };

test("one is made once, and nobody finds half of one", () => {
  within((all) => {
    expect(keep(all, "a", "f", () => false)).toBeUndefined();
    expect(() =>
      keep(all, "a", "f", () => {
        throw new Error("broke");
      }),
    ).toThrow("broke");
    expect(readdirSync(all)).toEqual([]);
    const path = keep(all, "a", "f", writes("1")) ?? "";
    expect(readFileSync(path, "utf8")).toBe("1");
    expect(keep(all, "a", "f", writes("2"))).toBe(path);
    expect(readFileSync(path, "utf8")).toBe("1");
    // Another worktree was quicker.
    const late = keep(all, "b", "f", (own) => {
      keep(all, "b", "f", writes("theirs"));
      return writes("ours")(own);
    });
    expect(readFileSync(late ?? "", "utf8")).toBe("theirs");
  });
});

test("the last few stay, and one that was just asked for", () => {
  within((all) => {
    const now = Date.now();
    for (let hours = 2; hours < 9; hours += 1) {
      mkdirSync(join(all, `${hours}`), { recursive: true });
      writeFileSync(join(all, `${hours}`, "f"), "");
      const then = new Date(now - hours * 3_600_000);
      utimesSync(join(all, `${hours}`), then, then);
    }
    expect(look(all, "8", "f")).toBeDefined();
    prune(all, now);
    expect(readdirSync(all).toSorted()).toEqual(["2", "3", "4", "8"]);
    // Six worktrees at once: none loses what it was told a moment ago.
    for (const name of ["a", "b", "c", "d", "e", "g"]) keep(all, name, "f", writes(""));
    expect(readdirSync(all).toSorted()).toEqual(["8", "a", "b", "c", "d", "e", "g"]);
  });
});
