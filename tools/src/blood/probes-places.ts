// Folders, paths, other sessions, the size lock and what the client runs phux for.
import { answered, focused, ready, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

const F1 = "\x1bOP";
const F2 = "\x1bOQ";

/** Closes a notice that waits for a key, and leaves nothing behind in a shell. */
const aside = "q\x7f";

async function sessions(c: Client, name: string, there: boolean): Promise<void> {
  await until(
    async () => (await c.server.sessions()).includes(name) === there,
    `${name} to be ${there ? "there" : "gone"}`,
    { show: c.screen },
  );
}

/** Parity takes these into its run when it next records. */
export const PLACES: Record<string, Probe> = {
  "open-in-a-folder": {
    covers: ["action:go-to-directory", "frame:DIRECTORY_LISTING"],
    seed: "mkdir -p attic/inner; echo ready; exec sh",
    async run(c) {
      await ready(c);
      await c.leader("G");
      await c.sees("Open a new tab here", "attic/");
      c.type("attic\r");
      await c.sees("inner/");
      c.type("\r");
      await until(async () => (await c.server.tabs(c.session)) === 2, "a second tab", {
        show: c.screen,
      });
      c.line("pwd | tail -c 7");
      await c.sees("/attic");
    },
  },
  "insert-a-path": {
    covers: ["action:find-path", "action:insert-path", "frame:PATH_RESULTS"],
    seed: 'mkdir -p attic; touch "attic/it\'s needle"; echo ready; exec sh',
    async run(c) {
      await ready(c);
      await c.leader("F");
      c.type("needle");
      await c.sees("attic/it's needle");
      c.type("\r");
      // Quoted, and nothing has run.
      await c.sees("attic/it'\\''s");
    },
  },
  "manage-another-session": {
    covers: ["action:session-actions", "action:delete-empty-session"],
    async run(c) {
      await c.server.create("spare");
      await ready(c);
      await sessions(c, "spare", true);
      await answered(c, async () => c.leader("s"));
      c.type("spare\t");
      await c.sees("Delete empty session");
      c.type("kill\r");
      await c.sees("Cancel");
      c.type("y");
      await sessions(c, "spare", false);
      await c.sees("ready");
    },
  },
  "lock-the-size": {
    covers: ["action:lock-size", "action:unlock-size"],
    config: '[keybindings.global]\n"F1" = "lock-size"\n"F2" = "unlock-size"',
    async run(c) {
      const pane = await ready(c);
      const cols = async (): Promise<number> => (await c.server.screen(pane)).cols;
      const wide = await cols();
      await answered(c, () => c.type(F1));
      c.type(aside);
      const other = await c.another();
      await other.resize(50, 15);
      await focused(other, "beside");
      expect((await cols()) === wide, `the pane to stay ${wide} wide, not ${await cols()}`);
      await answered(c, () => c.type(F2));
      c.type(aside);
      // The next change of size is when it counts again.
      await other.resize(48, 15);
      await until(async () => (await cols()) < wide, "the pane to fit the small client", {
        show: c.screen,
      });
    },
  },
  "make-a-worktree": {
    covers: ["action:new-worktree"],
    config: '[keybindings.global]\n"F1" = "new-worktree"',
    seed: "mkdir repo; cd repo; git init -q; git -c user.name=a -c user.email=a@example.com commit -q --allow-empty -m one; echo ready; exec sh",
    async run(c) {
      await ready(c);
      await answered(c, () => c.type(F1));
      await c.sees("Branch name");
      c.type("feat\r");
      await until(
        async () => (await c.server.sessions()).some((name) => name.includes("feat")),
        "the worktree's session",
        { show: c.screen },
      );
      await c.loses("ready");
      c.line("git branch --show-current");
      await c.sees("feat");
    },
  },
  "organize-panes": {
    covers: ["action:organize", "action:restore-sessions"],
    config: '[keybindings.global]\n"F1" = "organize"\n"F2" = "restore-sessions"',
    async run(c) {
      await ready(c);
      c.type(F2);
      await c.sees("restore");
      c.type(F1);
      await c.sees("belongs");
    },
  },
};
