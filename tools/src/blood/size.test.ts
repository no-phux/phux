import { expect, test } from "bun:test";
import { asked, compared, published } from "./size.ts";

const name = (commit: string, more = "") =>
  `phux-blood.${commit.repeat(40)}-aarch64-apple-darwin.tar.gz${more}`;
const asset = (called: string, size: number, day: number) => ({
  name: called,
  size,
  state: "uploaded",
  created_at: `2026-12-0${String(day)}T00:00:00Z`,
});

test("an archive is held against the newest one of its system that is not itself", () => {
  const release = {
    assets: [
      asset(name("b"), 100, 3),
      asset(name("a"), 90, 2),
      asset(name("c"), 500, 5),
      { ...asset(name("e"), 0, 9), state: "starter" },
      asset(name("d", ".sha256"), 1, 6),
      asset(name("d").replace("aarch64", "x86_64x"), 2, 7),
      asset(name("d").replace("phux-", "phux-server-"), 3, 8),
    ],
  };
  expect(published(release, name("c"))).toMatchObject({ name: name("b"), size: 100 });
  expect(() => published({ assets: [] }, name("c"))).toThrow("no other archive");
  expect(() => published(release, "phux-v1.tar.gz")).toThrow("not named by its commit");
});

test("more than 15 % larger fails", () => {
  const before = { name: "before", size: 1000 };
  expect(compared(1150, before)).toContain("15.0 % against");
  expect(() => compared(1151, before)).toThrow("too large");
});

test("GitHub is asked again when it cannot be reached, and not when it refuses", async () => {
  const waits: number[] = [];
  const answers = (...all: (Response | Error)[]): Promise<unknown> => {
    waits.length = 0;
    return asked(
      "it",
      () => {
        const next = all.shift() ?? new Error("asked too often");
        return next instanceof Error ? Promise.reject(next) : Promise.resolve(next);
      },
      (ms) => {
        waits.push(ms);
        return Promise.resolve();
      },
    );
  };
  const lost = new Error("ENOTFOUND api.github.com");
  const busy = new Response("", { status: 503 });
  expect(await answers(lost, busy, Response.json({ assets: [] }))).toEqual({ assets: [] });
  expect(waits).toEqual([5000, 15_000]);
  // It gives up, and says why.
  await expect(answers(lost, lost, lost, lost, Response.json({}))).rejects.toThrow("ENOTFOUND");
  await expect(answers(new Response("", { status: 404 }), Response.json({}))).rejects.toThrow(
    "404",
  );
  expect(waits).toEqual([]);
});
