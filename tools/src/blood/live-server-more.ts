// More of the check in live-server.ts: what two clients of one session do to each other.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The first session of the server. */
export const WORK = "main";

/** The two clients, by what is typed into them, and the half of ours that shows the shared pane. */
export interface Both {
  readonly keys: (...keys: string[]) => void;
  readonly other: (...keys: string[]) => void;
  readonly right: () => string[];
  readonly step: (name: string, done: () => boolean) => Promise<void>;
}

/** Whoever types in a pane sizes it, unless a client locks its own size. */
export async function sizes({ keys, other, right, step }: Both): Promise<void> {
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
    () => (theirs = measured(other)) > 0 && theirs !== own,
  );
  keys("C-a", "L");
  await step("locked, it has ours", () => measured(other) === own);
  await Bun.sleep(500);
  await step("and keeps it while they type", () => measured(other) === own);
  keys("C-a", "U");
  await step("until it is unlocked", () => measured(other) === theirs);
  await step("typing here takes it back", () => measured(keys) === own);
}

/** What a plugin for the check brings: panes that say what they were told, until Enter. */
export const PLUGIN = `id = "live.panes"
name = "Live Panes"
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

/** Paths of the server's machine: one is typed, and a tab opens in a folder. `home` is a directory to use. */
export async function paths(
  { keys, right, step }: Pick<Both, "keys" | "right" | "step">,
  text: () => string,
  divided: () => boolean,
  home: string,
): Promise<void> {
  const look = join(home, "look");
  mkdirSync(join(look, "attic/inner"), { recursive: true });
  writeFileSync(join(look, "attic/it's needle"), "");
  keys(`cd ${look}; clear; echo at$((6*7))`, "Enter");
  await step("a folder to look in", () => text().includes("at42"));
  await step("which the client knows", () => text().includes(" look "));
  keys("C-a", "F");
  keys("needle");
  await step("a path is found by a part of its name", () => text().includes("attic/it's needle"));
  keys("Enter");
  // It goes over several lines of so narrow a pane, and one may end with its space.
  await step("and typed, quoted for a shell", () =>
    right().join("").replaceAll(" ", "").includes("it'\\''sneedle'"),
  );
  keys("C-u");
  keys("C-a", "G");
  await step(
    "the folder is listed",
    () => text().includes("Open a new tab here") && text().includes("attic/"),
  );
  keys("attic");
  keys("Enter");
  await step("and one in it", () => text().includes("inner/"));
  keys("Enter");
  await step("a tab opens", () => !divided());
  keys("clear; pwd | tail -c 7", "Enter");
  await step("in that folder", () => text().includes("/attic"));
  keys("exit", "Enter");
  await step("and goes with its shell", () => divided());
}

/** Another session: made, gone to and from, and ended. */
export async function switches(
  { keys, step }: Pick<Both, "keys" | "step">,
  text: () => string,
  divided: () => boolean,
): Promise<void> {
  keys("C-a", ":");
  keys("session");
  await step(
    "the palette has what is done with a session",
    () => text().includes("New session…") && text().includes("Organize this session"),
  );
  keys("Escape");
  await step("and goes away", () => !text().includes("New session…"));
  keys("C-a", "C");
  await step("a name for a session is asked for", () => text().includes("Session name"));
  keys("side", "Enter");
  await step("it is made and shown", () => /side \w{3} \d/.test(text()) && !divided());
  await step("the list has both", () => /○ side/.test(text()) && text().includes(`○ ${WORK}`));
  keys("echo asi''de", "Enter");
  await step("typing reaches it", () => text().includes("aside"));
  keys("C-a", ")");
  await step("and back", () => /main \w{3} \d/.test(text()) && divided());
  keys("C-a", ":");
  keys("all panes", "Enter");
  await step("what to find in all sessions is asked", () => text().includes("Text to find"));
  keys("aside", "Enter");
  await step("and found in the other one", () => /aside +side @\d+ · \d+ up/.test(text()));
  keys("Enter");
  await step("which it goes to", () => text().includes("?aside") && !divided());
  keys("q");
  keys("C-a", ")");
  await step("back from there", () => divided());
  keys("C-a", "s");
  keys("side", "Enter");
  await step("the picker goes there", () => text().includes("aside") && !divided());
  keys("C-a", ")");
  await step("back once more", () => divided());
  keys("C-a", "Q");
  await step("ending it asks first", () => /kill session side/i.test(text()));
  keys("y");
  await step("and it leaves the list", () => !text().includes("side") && divided());
}

/** Whether a line has what a shell printed. What is typed before the prompt is there comes out behind it. */
export const prints = (word: string) => (line: string) =>
  line.trim() === word || line.trim() === `$ ${word}`;

/** A server that is killed and started again, with a client attached. */
export async function returns(
  { keys, right, step }: Pick<Both, "keys" | "right" | "step">,
  text: () => string,
  divided: () => boolean,
  { left, die, boot }: { left: () => string[]; die: () => Promise<void>; boot: () => void },
): Promise<void> {
  await die();
  await step("a server that dies is said to be gone", () => text().includes("trying again"));
  keys("Enter", "echo st''ray", "Enter");
  boot();
  await step("what was typed for a program that has ended is left out", () =>
    text().includes("did not arrive. Pause"),
  );
  await step(
    "and is attached to again when it returns",
    () => !text().includes("trying again") && text().includes("+ session") && divided(),
  );
  await step("its programs ended with it, and it says so", () =>
    left().join("").includes("Press Enter"),
  );
  await step("what they showed last is still there", () =>
    left().some((line) => line.trim() === "left"),
  );
  // The keyboard is where it was last, on the right.
  keys("C-a", "h");
  // What is typed at once comes before the program runs, and is for it.
  keys("Enter", "echo at o''nce", "Enter");
  await step("Enter starts one again, with what was typed at once", () =>
    left().some(prints("at once")),
  );
  keys("C-a", "l");
  keys("Enter");
  const prompt = (): boolean =>
    right().some((line) => line.trim() === "$") && !right().join("").includes("Press Enter");
  await step("the other one starts too", prompt);
  keys("echo ba''ck", "Enter");
  await step("typing works again", () => right().some(prints("back")));
}
