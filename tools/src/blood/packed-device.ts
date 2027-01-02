// Pairs a device that may only look with the server of a build as it ships, and asks it for what only
// the owner may do. The tests of phux run builds with `testing` on, so they do not see what a shipped one
// decides about who a caller is. Devices that may type have their access taken away while they are connected.
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { list, table } from "../lib/value.ts";
import { carries } from "./carried.ts";
import { Attach, Home, run, serves, until } from "./packed.ts";

/** What the device asks for on the way `way`, none of which it may do. */
const DEEDS: Record<string, (way: string) => string[]> = {
  "type into a pane": (way) => ["send-keys", "--json", `${way}/@1`, "from-afar", "Enter"],
  "end a pane": (way) => ["kill", "--yes", "--json", `${way}/@1`],
  "open a session": (way) => ["new", "--json", "--remote", way, "-s", "taken"],
};

export const POLICY = '[policy]\nmode = "paired"\n';
const WAYS = ["near", "web"];
/** How often a device loses its access on each way: what it types may be faster than the server only now and then. */
const ROUNDS = 3;

/** A server in Rust looks every quarter of a second whose access was taken away. One in Blood knows it at once. */
const LOOKS_WITHIN = 1000;

/** A port on which nobody listens. */
export async function port(): Promise<number> {
  const listener = createServer();
  const { promise, resolve } = Promise.withResolvers<number>();
  listener.listen(0, "127.0.0.1", () => {
    const at = listener.address();
    resolve(typeof at === "object" && at !== null ? at.port : 0);
  });
  const free = await promise;
  listener.close();
  return free;
}

/** Fails unless phux says that whoever asks may not do it. */
async function refused(home: Home, what: string, args: readonly string[]): Promise<void> {
  const ran = Bun.spawn([home.phux, ...args], {
    env: home.env,
    stdin: "ignore",
    stdout: "pipe",
    stderr: "pipe",
    timeout: 20_000,
  });
  const [out, err] = await Promise.all([ran.stdout.text(), ran.stderr.text()]);
  if ((await ran.exited) === 0) throw new Failure(`a device that may only look could ${what}`);
  if (!err.includes('"code":"permission_denied"')) {
    throw new Failure(`${what}: no word that it may not: ${out}${err}`);
  }
}

export interface Device {
  /** What `phux workload revoke` calls it. */
  readonly id: string;
  /** What a dial needs to show its key. */
  readonly shows: string[];
}

/** Lets a key of its own in, for `scope`. */
export async function enrolled(home: Home, name: string, scope: string): Promise<Device> {
  const [key, request, certificate] = ["key", "request", "certificate"].map((part) =>
    join(home.folder, `${name}-${part}`),
  ) as [string, string, string];
  const openssl = (...args: string[]) => run(["openssl", ...args], home.env);
  await openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", key);
  chmodSync(key, 0o600);
  await openssl("req", "-new", "-key", key, "-subj", `/CN=${name}`, "-out", request);
  await run([home.phux, "workload", "authority", "--init"], home.env);
  const lets = [home.phux, "workload", "add-key", "--file", request, "--cert-out", certificate];
  const said = await run([...lets, "--scope", scope], home.env);
  const id = /sha256:[0-9a-f]{64}/.exec(said)?.[0];
  if (id === undefined) throw new Failure(`no id of the key that was let in: ${said}`);
  return { id, shows: [`client-cert = "${certificate}"`, `client-key = "${key}"`] };
}

/**
 * Takes the access of a device away while it is connected through `way`. What it types from `within` ms after the
 * command on must not arrive, and the server then closes its connection.
 */
async function revoked(
  home: Home,
  way: string,
  device: Device,
  round: string,
  within: number,
): Promise<void> {
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const arrives = (text: string) =>
    until(
      async () => (await phux("snapshot", "@1")).includes(text),
      () => `${text} in the pane`,
    );
  /** How many look at a session, as the server sees it. */
  const looking = async () =>
    list(table(JSON.parse(await phux("status", "--json")))["sessions"])
      .map((session) => Number(table(session)["attached_clients"]))
      .reduce((all, some) => all + some, 0);
  const one = new Attach(home, ["attach", way], {}, home.phux);
  try {
    await one.shown();
    one.type(`before-${round}\r`);
    await arrives(`before-${round}`);
    if ((await looking()) !== 1) throw new Failure(`the device is not seen to look (${way})`);
    await phux("workload", "revoke", device.id);
    await Bun.sleep(within);
    one.type(`late-${round}\r`);
    // The same, sent a little later.
    await Bun.sleep(50);
    one.type(`late-${round}\r`);
    await Bun.sleep(1000);
    // All that came before this is in the pane by now.
    await phux("send-keys", "@1", `after-${round}`, "Enter");
    await arrives(`after-${round}`);
    if ((await looking()) !== 0) throw new Failure(`its connection is still open (${way})`);
    const pane = await phux("snapshot", "@1");
    if (pane.includes("late-")) {
      throw new Failure(`typed after its access was taken away, and it arrived (${way}):\n${pane}`);
    }
  } finally {
    await one.close();
  }
  const again = await phux("ls", "--remote", way).then(
    () => true,
    () => false,
  );
  if (again) throw new Failure(`a device whose access was taken away is let in again (${way})`);
}

export async function deviceCheck(program: string, say: (line: string) => void): Promise<void> {
  const home = new Home(mkdtempSync(join(tmpdir(), "bd.")), "phux2.sock");
  try {
    await looks(home, program, say);
  } finally {
    rmSync(home.folder, { recursive: true, force: true });
  }
}

async function looks(home: Home, program: string, say: (line: string) => void): Promise<void> {
  for (const name of ["run", "bin"]) mkdirSync(join(home.folder, name), { mode: 0o700 });
  copyFileSync(program, home.phux);
  home.configure(POLICY);
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const looker = await enrolled(home, "looker", "inventory,observe@global");
  const [quic, web] = [`127.0.0.1:${await port()}`, `127.0.0.1:${await port()}`];
  const args = ["--session", "ours", "--quic", quic, "--listen", web];
  // As on an address that others reach: here a token would not be asked for.
  const { server, said } = serves(home, args, { ...home.env, PHUX_WS_SECURE: "1" });
  try {
    let pair: Record<string, unknown> = {};
    await until(
      async () => {
        const said = await phux("pair", "--json").catch(() => undefined);
        if (said !== undefined) pair = table(JSON.parse(said));
        return said !== undefined;
      },
      () => `a server to pair with: ${said()}`,
    );
    const token = join(home.folder, "token");
    writeFileSync(token, String(pair["token"]), { mode: 0o600 });
    const ends = [`quic://${quic}`, `wss://${web}`];
    /** From now on `near` and `web` dial as this device. */
    const dialsAs = (device: Device) => {
      const remotes = WAYS.map((way, at) =>
        [
          "[[remote]]",
          `name = "${way}"`,
          `endpoint = "${ends[at] ?? ""}"`,
          ...device.shows,
          `token-file = "${token}"`,
          `cert-fingerprint = "${String(pair["cert_fingerprint"])}"`,
        ].join("\n"),
      );
      home.configure(`${POLICY}${remotes.join("\n")}\n`);
    };
    dialsAs(looker);
    const within = carries("edge", program) === undefined ? LOOKS_WITHIN : 0;
    for (const way of WAYS) {
      if (!(await phux("ls", "--remote", way)).includes("ours")) {
        throw new Failure(`the device does not see the session through ${way}`);
      }
      for (const [what, deed] of Object.entries(DEEDS)) await refused(home, what, deed(way));
    }
    await phux("send-keys", "@1", "from-here", "Enter");
    await until(
      async () => (await phux("snapshot", "@1")).includes("from-here"),
      () => "what the owner types",
    );
    const seen = `${await phux("snapshot", "@1")}${await phux("ls")}`;
    if (/from-afar|taken/.test(seen)) throw new Failure(`the device did more than look:\n${seen}`);
    say("ok  2.0: a device that may only look does no more, over QUIC and WebSocket");
    for (const way of WAYS) {
      for (let round = 1; round <= ROUNDS; round += 1) {
        const name = `${way}-${String(round)}`;
        const device = await enrolled(home, name, "*@global");
        dialsAs(device);
        await revoked(home, way, device, name, within);
      }
    }
    say(
      "ok  2.0: nothing arrives from a device once its access is taken away, over QUIC and WebSocket",
    );
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    server.kill("SIGKILL");
    await server.exited;
  }
}
