// Credential requests: a stand-in 1Password answers what a person approves, and nothing else.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { answered, ready, type Probe } from "./probe.ts";
import { expect, until, type Client, type Server } from "./rig.ts";

const SECRET = "not-for-the-screen";

/** Runs a provider whose `op` answers `SECRET` and notes that it was asked. Returns the note. */
async function provide(server: Server): Promise<{ provider: Bun.Subprocess; asked: string }> {
  const bin = join(server.folder, "bin");
  const asked = join(server.folder, "op-asked");
  mkdirSync(bin, { recursive: true });
  writeFileSync(join(bin, "op"), `#!/bin/sh\necho x >> '${asked}'\nprintf %s ${SECRET}\n`, {
    mode: 0o755,
  });
  const said = join(server.folder, "provider.log");
  const provider = Bun.spawn([server.phux, "credentials", "serve", "--name", "op"], {
    env: {
      ...server.env,
      PATH: `${bin}:${server.env["PATH"] ?? "/usr/bin:/bin"}`,
    },
    stdin: "ignore",
    stdout: "ignore",
    stderr: Bun.file(said),
    timeout: 90_000,
  });
  await until(
    async () => (await Bun.file(said).text()).includes("connected"),
    "the provider to be there",
  );
  return { provider, asked };
}

/** Asks for a credential, waits until the server holds that, and reads it on the screen. */
async function askForSecret(
  c: Client,
): Promise<{ asking: Bun.Subprocess<"ignore", "pipe">; id: string }> {
  const { server } = c;
  const what = ["--provider", "op", "--env", "T=op://vault/item/field", "--purpose", "run tests"];
  const asking = Bun.spawn(
    [server.phux, "credentials", "run", ...what, "--", "/bin/sh", "-c", 'printf %s "$T"'],
    {
      env: server.env,
      stdin: "ignore",
      stdout: "pipe",
      stderr: "ignore",
      timeout: 60_000,
    },
  );
  let id = "";
  await until(async () => {
    id = /[0-9a-f]{32}/.exec(await server.run("approvals"))?.[0] ?? "";
    return id !== "";
  }, "the server to hold it");
  await answered(c, () => c.type("\x1bOP"));
  await c.sees("Approvals · attached", "1Password credential request");
  await answered(c, () => c.type("\r"));
  await c.sees("Review approval", "receive these credential values once", "a approve", "d deny");
  return { asking, id };
}

/** Parity takes these into its run when it next records. */
export const CREDENTIALS: Record<string, Probe> = {
  "release-credential": {
    covers: ["action:approvals"],
    config: '[keybindings.global]\n"F1" = "approvals"',
    async run(c) {
      await ready(c);
      const { server } = c;
      const { provider, asked } = await provide(server);
      const pending = async (id: string): Promise<boolean> =>
        (await server.run("approvals")).includes(id);

      const denied = await askForSecret(c);
      // Neither Enter nor another program agrees to it.
      c.type("\r");
      const forced = Bun.spawn([server.phux, "approve", "--yes", denied.id], {
        env: server.env,
        stdin: "ignore",
        stdout: "ignore",
        stderr: "ignore",
        timeout: 10_000,
      });
      expect((await forced.exited) !== 0, "phux approve to refuse a credential");
      await Bun.sleep(500);
      expect(await pending(denied.id), "nothing to be decided yet");
      await answered(c, () => c.type("d"));
      await c.sees("Approval decided", "Server accepted deny");
      expect((await denied.asking.exited) !== 0, "a denied request to get nothing");
      expect(!existsSync(asked), "1Password not to be asked for a denied request");
      await answered(c, () => c.type("\x1b"));

      const agreed = await askForSecret(c);
      await answered(c, () => c.type("a"));
      await c.sees("Approval decided", "Server accepted approve");
      expect((await agreed.asking.exited) === 0, "the approved request to be answered");
      const got = await new Response(agreed.asking.stdout).text();
      expect(got === SECRET, "the requester to receive the value");
      expect(readFileSync(asked, "utf8") === "x\n", "1Password to be asked once");
      expect(!c.wrote().includes(SECRET), "the value never to reach the screen");
      await answered(c, () => c.type("\x1b"));

      // One that is decided elsewhere while it is on the screen cannot be approved.
      const late = await askForSecret(c);
      await server.run("deny", late.id);
      await answered(c, () => c.type("a"));
      await c.sees("Approval not confirmed", "Not retried");
      expect((await late.asking.exited) !== 0, "a stale approval to release nothing");
      expect(readFileSync(asked, "utf8") === "x\n", "1Password not to be asked again");
      provider.kill();
      await provider.exited;
    },
  },
};
