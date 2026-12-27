// The sidebar's project groups: folding one, what stays in sight, and that it is remembered.
import { join } from "node:path";
import { answered, cleanEnd, ready, type Probe } from "./probe.ts";
import { type Client } from "./rig.ts";

async function press(c: Client, text: string): Promise<void> {
  const at = await c.find(text);
  const place = `${String(at.x + 1)};${String(at.y + 1)}`;
  c.type(`\x1b[<0;${place}M\x1b[<0;${place}m`);
}

export const PROJECTS: Record<string, Probe> = {
  "fold-a-project": {
    covers: ["action:toggle-project-group"],
    async run(first) {
      await ready(first);
      const { server } = first;
      const panes: string[] = [];
      const home = server.env["HOME"] ?? "";
      const git = ["-c", "user.name=a", "-c", "user.email=a@localhost"];
      await Bun.$`git init -q farm && git ${git} -C farm commit -q --allow-empty -m a`
        .cwd(home)
        .quiet();
      // Sessions in one repository are one project.
      for (const name of ["barn", "mill", "yard"]) {
        await Bun.$`git -C farm worktree add -q ${join(home, name)}`.cwd(home).quiet();
        const made = await server.json("new", "--json", "-s", name, "-c", join(home, name));
        panes.push(`@${String(made["terminal_id"])}`);
      }
      await first.sees("▾ farm", "barn", "mill", "yard");

      await answered(first, async () => press(first, "farm"));
      await first.sees("▸ farm", "+2", "barn");
      await first.loses("mill");
      // One that waits for a person comes back into sight.
      const mill = panes[1] ?? "";
      await server.agent(mill, "wizard", "blocked");
      await first.sees("▸ farm", "+1", "mill");

      // The next client finds it folded.
      await first.leader("d");
      await cleanEnd(first);
      const c = await first.another();
      await ready(c);
      await c.sees("▸ farm", "+1");
      await answered(c, async () => press(c, "farm"));
      await c.sees("▾ farm", "yard");
      await answered(c, async () => press(c, "farm"));
      await c.sees("▸ farm");
      await c.loses("yard");
    },
  },
};
