// The two programs between which a server goes there and back in the tests: the phux that people have, and the one that
// is judged as a release hands it out. And another build of that, for two that are on one computer.
import { appendFileSync, copyFileSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { oldPhux, readPin, RELEASED_PIN } from "../dev/old-phux.ts";
import { step } from "../dev/blood.ts";
import { markRelease } from "../release/build-name.ts";
import { carries, put, take } from "./carried.ts";

export interface BothWays {
  /** For the tests, and nothing when SERVER is no whole phux. */
  readonly env: Readonly<Record<string, string>>;
  readonly forget: () => void;
}

export function bothWays(server: string): BothWays {
  const has = carries("edge", server);
  const beside = join(dirname(server), "phux-edge");
  if (has === undefined || (!has && !existsSync(beside)))
    return { env: {}, forget: () => undefined };
  const folder = mkdtempSync(join(tmpdir(), "both-ways."));
  const one = join(folder, "phux");
  copyFileSync(server, one);
  if (!has) {
    const edge = join(folder, "phux-edge");
    // With its names it is larger than its place in phux.
    step(["strip", "-o", edge, beside], folder);
    put("edge", one, edge);
  }
  const other = join(folder, "other");
  copyFileSync(one, other);
  const edge = join(folder, "other-edge");
  take("edge", one, edge);
  // It is another file for whoever compares, and the same program.
  appendFileSync(edge, "another build");
  put("edge", other, edge);
  for (const phux of [one, other]) markRelease(phux);
  return {
    env: {
      PHUX_TEST_ONE: one,
      PHUX_TEST_OTHER: other,
      PHUX_TEST_RELEASED: oldPhux(readPin(RELEASED_PIN)),
    },
    forget: () => {
      rmSync(folder, { recursive: true, force: true });
    },
  };
}
