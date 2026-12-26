// Folders, paths, other sessions, the size lock and what the client runs phux for.
import { answered, cleanEnd, focused, reaches, ready, secondTab, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

const F1 = "\x1bOP";
const F2 = "\x1bOQ";

/** Closes a notice that waits for a key, and leaves nothing behind in a shell. */
const aside = "q\x7f";

/** The Rust client goes back to the session list after a question; the Blood client leaves it. */
async function leaveList(c: Client): Promise<void> {
  await until(
    async () => {
      await Bun.sleep(300);
      if (!(await c.screen()).includes("╭ Sessions")) return true;
      c.type("\x1b");
      return false;
    },
    "the session list to close",
    { show: c.screen },
  );
}

/** Presses the right button on the first cell of `text`. */
async function rightClick(c: Client, text: string): Promise<void> {
  const lines = await c.lines();
  const row = lines.findIndex((line) => line.includes(text));
  expect(row !== -1, `${text} on the screen:\n${lines.join("\n")}`);
  const at = `${lines[row]!.indexOf(text) + 2};${row + 1}`;
  await answered(c, () => c.type(`\x1b[<2;${at}M\x1b[<2;${at}m`));
}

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
      await c.loses("ready");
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
  "delete-an-empty-session": {
    covers: ["action:delete-empty-session"],
    async run(c) {
      await c.server.run("new", "--json", "--empty", "-s", "void");
      await ready(c);
      await answered(c, async () => c.leader("s"));
      c.type("void\t");
      await c.sees("Delete empty session");
      c.type("delete\r");
      await c.sees("Delete empty session?");
      await answered(c, () => c.type("n"));
      await c.loses("Delete empty session?");
      await sessions(c, "void", true);
      await leaveList(c);
      await answered(c, async () => c.leader("s"));
      c.type("void\t");
      await c.sees("Delete empty session");
      c.type("delete\r");
      await c.sees("Delete empty session?");
      c.type("y");
      await sessions(c, "void", false);
      await leaveList(c);
      // One that holds something is told so, and stays.
      await answered(c, async () => c.leader("s"));
      c.type("work\t");
      await c.sees("Delete empty session");
      c.type("delete\r");
      await c.sees("still holds 1");
      await sessions(c, "work", true);
    },
  },
  // By the pane itself: the Rust client leaves out a `tab` and `pane` it is given for another session.
  "go-to-a-place-in-a-session": {
    covers: ["action:switch-session"],
    config:
      '[keybindings.global]\n"F1" = { action = "switch-session", name = "far", resource = "@5" }\n"F2" = { action = "switch-session", name = "work" }',
    async run(c) {
      await c.server.create("far");
      const second = (await c.server.run("spawn", "--session", "far")).trim();
      const beside = await c.server.run("spawn", "--target", second, "--split", "vertical");
      await ready(c);
      c.type(F1);
      c.session = "far";
      await c.loses("ready");
      await reaches(c, "arrived", beside.trim(), "the second pane of the second tab");
      c.type(F2);
      await c.sees("ready");
    },
  },
  "right-click-a-tab": {
    covers: ["input:mouse", "action:rename-tab"],
    async run(c) {
      const first = await ready(c);
      await secondTab(c);
      await rightClick(c, " 0 home");
      await c.sees("Move right", "Kill…");
      c.type("\x1b");
      await c.loses("Move right");
      await reaches(c, "here", first, "the press to have gone to the tab first");
      await rightClick(c, "Agents");
      await c.sees("Kill session…", "Detach");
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
  "move-a-stray-pane": {
    covers: ["action:organize", "action:organize-undo"],
    config: '[keybindings.global]\n"F1" = "organize"\n"F2" = "organize-undo"',
    seed: "for d in alpha beta; do mkdir $d; git -C $d init -q; done; echo ready; exec sh",
    async run(c) {
      await ready(c);
      const home = c.server.env["HOME"] ?? "";
      for (const name of ["alpha", "beta"]) {
        await c.server.run("new", "--json", "-s", name, "-c", `${home}/${name}`);
      }
      const stray = await c.server.run("spawn", "--session", "beta", "-c", `${home}/alpha`);
      const isIn = async (session: string): Promise<void> => {
        await until(
          async () => (await c.server.panes(session)).includes(stray.trim()),
          `${stray.trim()} to be in ${session}`,
          { show: c.screen },
        );
      };
      await isIn("beta");
      c.type(F1);
      await isIn("alpha");
      // What it did takes the keys until it is put aside.
      await c.sees("Considered");
      c.type(aside);
      c.type(F2);
      await isIn("beta");
    },
  },
  "restore-ended-panes": {
    covers: ["action:restore-sessions"],
    config: '[keybindings.global]\n"F1" = "restore-sessions"',
    async run(c) {
      const pane = await ready(c);
      // A client leaves when its server is told to stop.
      await c.server.restart();
      await cleanEnd(c);
      const running = async (): Promise<boolean> =>
        /work\s+1 running/.test(await c.server.run("ls"));
      expect(!(await running()), "the shell to have ended with its server");
      const back = await c.another();
      await answered(back, () => back.type(F1));
      // The pane of the session every server starts with is the other one.
      await back.sees("relaunched 2 panes");
      expect(await running(), "the shell to run again");
      // The Rust client that asked keeps an empty session on the screen; one that comes later does not.
      const later = await back.another();
      await later.sees("$");
      await reaches(later, "after", pane, "the same pane to take keys");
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
