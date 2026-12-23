// The sidebar's project groups: folding one, what stays in sight, and that it is remembered.
import { answered, cleanEnd, ready, type Probe } from "./probe.ts";
import { type Client } from "./rig.ts";

const F1 = "\x1bOP";

async function press(c: Client, text: string): Promise<void> {
  const at = await c.find(text);
  const place = `${String(at.x + 1)};${String(at.y + 1)}`;
  c.type(`\x1b[<0;${place}M\x1b[<0;${place}m`);
}

/** Parity takes these into its run when it next records. */
export const PROJECTS: Record<string, Probe> = {
  "fold-a-project": {
    covers: ["action:toggle-project-group"],
    config:
      '[keybindings.global]\n"F1" = { action = "toggle-project-group", project = "label:farm" }',
    async run(first) {
      await ready(first);
      const { server } = first;
      const panes: string[] = [];
      for (const name of ["barn", "mill", "yard"]) {
        panes.push(await server.create(name));
        await server.run("project", "link", name, "farm");
      }
      await first.sees("▾ farm", "barn", "mill", "yard");

      await answered(first, () => first.type(F1));
      await first.sees("▸ farm", "+2", "barn");
      await first.loses("mill");
      // One that waits for a person comes back into sight.
      const mill = panes[1] ?? "";
      await server.run("agent", "set", "--name", "wizard", "--state", "blocked", mill);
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
