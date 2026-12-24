// More of the check in live-two.ts: what two clients of one session do to each other.

/** The two clients, by what is typed into them, and the half of ours that shows the shared pane. */
export interface Both {
  readonly keys: (...keys: string[]) => void;
  readonly rust: (...keys: string[]) => void;
  readonly right: () => string[];
  readonly step: (name: string, done: () => boolean) => Promise<void>;
}

/** Whoever types in a pane sizes it, unless a client locks its own size. */
export async function sizes({ keys, rust, right, step }: Both): Promise<void> {
  const width = (): number =>
    Number(
      [
        ...right()
          .join("\n")
          .matchAll(/^\d+ (\d+)/gm),
      ].at(-1)?.[1] ?? 0,
    );
  const measured = (by: Both["keys"]): number => {
    by("clear; stty size", "Enter");
    return width();
  };
  let own = 0;
  let theirs = 0;
  await step("typed in here, a pane has our width", () => (own = measured(keys)) > 20);
  await step(
    "typed in by the other client, theirs",
    () => (theirs = measured(rust)) > 0 && theirs !== own,
  );
  keys("C-a", "L");
  await step("locked, it has ours", () => measured(rust) === own);
  await Bun.sleep(500);
  await step("and keeps it while they type", () => measured(rust) === own);
  keys("C-a", "U");
  await step("until it is unlocked", () => measured(rust) === theirs);
  await step("typing here takes it back", () => measured(keys) === own);
}
