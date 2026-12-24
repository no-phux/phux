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

/** What a plugin for the check brings: panes that say what they were told, until Enter. */
export const PLUGIN = `id = "live.two"
name = "Live Two"
version = "0.1.0"
min_phux_version = "0.0.2"
${["tab", "zoomed", "overlay"]
  .map(
    (place) => `[[panes]]
id = "${place}"
title = "In ${place}"
placement = "${place}"
command = ["sh", "-c", "echo $PHUX_PLUGIN_PANE_ID-$((40+2)); basename $PWD; read x"]
`,
  )
  .join("")}`;

/** Its panes, each by a key of the config. */
export async function plugins(
  { keys, step }: Pick<Both, "keys" | "step">,
  text: () => string,
  divided: () => boolean,
): Promise<void> {
  const told = (place: string): boolean => text().includes(`${place}-42`);
  keys("C-a", "T");
  await step(
    "a plugin's pane opens in a tab, in the plugin's folder",
    () => told("tab") && /│\s*plugin\s*$/m.test(text()) && text().includes("In tab"),
  );
  keys("Enter");
  await step("and goes when it ends", () => !told("tab") && divided());
  keys("C-a", "Y");
  await step("another one fills the tab", () => told("zoomed") && !divided());
  keys("Enter");
  await step("and leaves the two", () => !told("zoomed") && divided());
  keys("C-a", "W");
  await step("a third is in a box", () => told("overlay") && /[╭┌].*[╮┐]/.test(text()));
  keys("Enter");
  await step("which it takes with it", () => !told("overlay") && divided());
}
