// Pairs a device that may only look with the 2.0 server of a build as it ships, and asks it for what only
// the owner may do. The tests of phux run builds with `testing` on, so they do not see what a shipped one
// decides about who a caller is.
import {
  appendFileSync,
  chmodSync,
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { Home, run, until } from "./packed.ts";

/** What the device asks for on the way `way`, none of which it may do. */
const DEEDS: Record<string, (way: string) => string[]> = {
  "type into a pane": (way) => ["send-keys", "--json", `${way}/@1`, "from-afar", "Enter"],
  "end a pane": (way) => ["kill", "--yes", "--json", `${way}/@1`],
  "open a session": (way) => ["new", "--json", "--remote", way, "-s", "taken"],
};

/** A port on which nobody listens. */
async function port(): Promise<number> {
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

/** Lets a key of its own in, to look and no more. What a dial of `near` needs to show it. */
async function enrolled(home: Home): Promise<string[]> {
  const [key, request, certificate] = ["key", "request", "certificate"].map((name) =>
    join(home.folder, name),
  ) as [string, string, string];
  const openssl = (...args: string[]) => run(["openssl", ...args], home.env);
  await openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", key);
  chmodSync(key, 0o600);
  await openssl("req", "-new", "-key", key, "-subj", "/CN=device", "-out", request);
  await run([home.phux, "workload", "authority", "--init"], home.env);
  const lets = [home.phux, "workload", "add-key", "--file", request, "--cert-out", certificate];
  await run([...lets, "--scope", "inventory,observe@global"], home.env);
  return [`client-cert = "${certificate}"`, `client-key = "${key}"`];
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
  home.configure('[policy]\nmode = "paired"\n');
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const shows = await enrolled(home);
  const [quic, web] = [`127.0.0.1:${await port()}`, `127.0.0.1:${await port()}`];
  const server = Bun.spawn(
    [home.phux, "server", "--session", "ours", "--quic", quic, "--listen", web],
    {
      // As on an address that others reach: here a token would not be asked for.
      env: { ...home.env, PHUX_WS_SECURE: "1" },
      stdin: "ignore",
      stdout: "ignore",
      stderr: "ignore",
    },
  );
  try {
    let pair: Record<string, unknown> = {};
    await until(
      async () => {
        const said = await phux("pair", "--json").catch(() => undefined);
        if (said !== undefined) pair = table(JSON.parse(said));
        return said !== undefined;
      },
      () => "a server to pair with",
    );
    const token = join(home.folder, "token");
    writeFileSync(token, String(pair["token"]), { mode: 0o600 });
    for (const [name, endpoint] of [
      ["near", `quic://${quic}`],
      ["web", `wss://${web}`],
    ]) {
      const lines = ["[[remote]]", `name = "${name}"`, `endpoint = "${endpoint}"`, ...shows];
      lines.push(`token-file = "${token}"`);
      lines.push(`cert-fingerprint = "${String(pair["cert_fingerprint"])}"`);
      appendFileSync(join(home.folder, ".config/phux/config.toml"), `${lines.join("\n")}\n`);
    }
    for (const way of ["near", "web"]) {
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
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    server.kill("SIGKILL");
    await server.exited;
  }
}
