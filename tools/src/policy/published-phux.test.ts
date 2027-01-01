// Whatever a channel gives out next has taken over from what people have there now.
import { expect, test } from "bun:test";
import { CHANNELS } from "../release/manifest.ts";
import { job, run, steps, workflow } from "./workflows.ts";

const UPGRADES = 'bash packaging/upgrade-published.sh target/release/phux "$CHANNEL" stable';

const has = (file: string, id: string, text: string): boolean =>
  steps(job(workflow(file), id)).some((step) => run(step).includes(text));

test("each channel is upgraded from what is out before it gives out another build", () => {
  // build-cli.yml makes what every channel gives out, and release-install.yml tries a numbered release as a person gets it.
  const moving = ["build", "mac", "mac-upgrade"].every((id) => has("build-cli.yml", id, UPGRADES));
  const numbered = has("release-install.yml", "install", "blood-desktop/stable-update.sh dist");
  const proved: Record<(typeof CHANNELS)[number], boolean> = {
    stable: moving && numbered,
    next: moving,
    blood: moving,
    // One release of stable, which builds nothing: lts.yml promotes it.
    lts: numbered,
  };
  for (const channel of CHANNELS) expect([channel, proved[channel]]).toEqual([channel, true]);
});
