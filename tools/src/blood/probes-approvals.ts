// Actions the server holds for a person: a workload with the right only to ask closes a pane.
import { appendFileSync, chmodSync, readFileSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";
import { answered, cleanEnd, ready, type Probe } from "./probe.ts";
import { expect, Missed, until, type Client, type Server } from "./rig.ts";

const REMOTE = "loop";

/** A port nobody has just now. */
async function freePort(): Promise<number> {
  const { promise, resolve, reject } = Promise.withResolvers<number>();
  const probe = createServer();
  probe.once("error", reject);
  probe.listen(0, "127.0.0.1", () => {
    const at = probe.address();
    probe.close(() => {
      if (at === null || typeof at === "string") reject(new Missed("no free port"));
      else resolve(at.port);
    });
  });
  return promise;
}

/** Starts the server again so that it serves workloads, and enrols one. Returns its variables. */
async function enrol(server: Server): Promise<Record<string, string>> {
  const port = await freePort();
  const config = join(server.folder, "config/phux/config.toml");
  appendFileSync(
    config,
    `\n[policy]\nmode = "paired"\n\n[[remote]]\nname = "${REMOTE}"\nendpoint = "quic://127.0.0.1:${port}"\n`,
  );
  await server.run("workload", "authority", "--init");
  const [key, csr, cert] = ["w.key", "w.csr", "w.pem"].map((name) => join(server.folder, name));
  if (key === undefined || csr === undefined || cert === undefined) throw new Missed("three names");
  const curve = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes"];
  await Bun.$`openssl req -new ${curve} -keyout ${key} -subj /CN=workload -addext subjectAltName=DNS:workload -out ${csr}`.quiet();
  chmodSync(key, 0o600);
  const add = ["workload", "add-key", "--json", "--cert-out", cert];
  const added = Bun.spawn([server.phux, ...add, "--scope", "inventory,observe,?signal@global"], {
    env: server.env,
    stdin: Buffer.from(readFileSync(csr)),
    stdout: "ignore",
    stderr: "pipe",
    timeout: 30_000,
  });
  const why = await added.stderr.text();
  expect((await added.exited) === 0, `the workload to be enrolled: ${why}`);
  server.env["PHUX_QUIC_ADDR"] = `127.0.0.1:${port}`;
  // Nothing but this machine may reach it.
  server.env["PHUX_NO_AUTO_LISTEN"] = "1";
  await server.restart();
  return { ...server.env, PHUX_WORKLOAD_CERT: cert, PHUX_WORKLOAD_KEY: key };
}

/** Asks as the workload for the end of `pane`, and waits until the server holds that. */
async function askToClose(
  server: Server,
  env: Record<string, string>,
  pane: string,
): Promise<Bun.Subprocess> {
  const asking = Bun.spawn([server.phux, "kill", "--yes", "--remote", REMOTE, pane], {
    env,
    stdin: "ignore",
    stdout: "ignore",
    stderr: "pipe",
    timeout: 60_000,
  });
  await until(async () => {
    if (asking.exitCode !== null) {
      throw new Missed(`the workload was not held: ${await new Response(asking.stderr).text()}`);
    }
    return (await server.run("approvals")).includes(`Close pane ${pane}`);
  }, "the server to hold it");
  return asking;
}

async function review(c: Client, pane: string): Promise<void> {
  await answered(c, () => c.type("\x1bOP"));
  await c.sees(`Close pane ${pane} · requester`);
  await answered(c, () => c.type("\r"));
  await c.sees("Review approval", "KILL_RESOURCE", "a approve", "d deny");
}

/** Parity takes these into its run when it next records. */
export const APPROVALS: Record<string, Probe> = {
  "decide-held-actions": {
    covers: ["action:approvals"],
    config: '[keybindings.global]\n"F1" = "approvals"',
    async run(first) {
      await ready(first);
      const { server } = first;
      const env = await enrol(server);
      await cleanEnd(first);
      await server.run("restore");
      const c = await first.another();
      await ready(c);
      const pane = await server.create("aside");
      const there = async (id: string): Promise<boolean> =>
        (await server.panes("aside")).includes(id);

      const refused = await askToClose(server, env, pane);
      await review(c, pane);
      // Enter agrees to nothing.
      c.type("\r");
      await Bun.sleep(500);
      expect((await server.run("approvals")).includes(pane), "Enter to decide nothing");
      await answered(c, () => c.type("d"));
      await c.sees("Approval decided", "Server accepted deny");
      expect(
        (await refused.exited) !== 0 && (await there(pane)),
        "a denied close to close nothing",
      );
      await answered(c, () => c.type("\x1b"));

      const agreed = await askToClose(server, env, pane);
      await review(c, pane);
      await answered(c, () => c.type("a"));
      await c.sees("Approval decided", "Server accepted approve");
      expect((await agreed.exited) === 0, "the workload to be told that it was done");
      await until(async () => !(await there(pane)), "the approved close to be carried out");
      await answered(c, () => c.type("\x1b"));

      // One that is decided elsewhere while it is on the screen cannot be decided again.
      const other = (await server.run("spawn", "--session", "aside")).trim();
      const late = await askToClose(server, env, other);
      await review(c, other);
      const id = /[0-9a-f]{32}/.exec(await server.run("approvals"))?.[0] ?? "";
      await server.run("deny", id);
      await answered(c, () => c.type("a"));
      await c.sees("Approval not confirmed", "Not retried");
      expect(
        (await late.exited) !== 0 && (await there(other)),
        "a stale approval to close nothing",
      );
    },
  },
};
