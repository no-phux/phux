// The phux of a release as a browser leaves it: marked as downloaded, so that the Mac asks Apple about it before it
// runs. The server that people have goes on with it, and a device reaches it over the network. The mark stays on.
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { enrolled, POLICY, port } from "./packed-device.ts";
import { Home, run, serves, until } from "./packed.ts";
import { runsFrom } from "./runs-from.ts";
import { installed, place, tells } from "./upgrades.ts";

const MARK = "com.apple.quarantine";

export async function markedCheck(
  older: string,
  newer: string,
  say: (line: string) => void,
): Promise<void> {
  if (process.platform !== "darwin") throw new Failure("only a Mac marks what was downloaded");
  const home = new Home(mkdtempSync(join(tmpdir(), "bm.")), "phux2.sock");
  const phux = (...args: string[]) => run([home.phux, ...args], home.env);
  const status = async () => table(JSON.parse(await phux("status", "--json")));
  const quic = `127.0.0.1:${String(await port())}`;
  let server: Bun.Subprocess | undefined;
  try {
    mkdirSync(join(home.folder, "run"), { mode: 0o700 });
    home.configure(POLICY);
    place(home, older, "older");
    // As on an address that others reach.
    const secure = { ...home.env, PHUX_WS_SECURE: "1" };
    const started = serves(home, ["--session", "ours", "--quic", quic], secure, installed(home));
    server = started.server;
    await until(
      async () => (await phux("status", "--json").catch(() => "")) !== "",
      () => `a server: ${started.said()}`,
    );
    const device = await enrolled(home, "phone", "*@global");
    const pair = table(JSON.parse(await phux("pair", "--json")));
    const token = join(home.folder, "token");
    writeFileSync(token, String(pair["token"]), { mode: 0o600 });
    const remote = [
      "[[remote]]",
      'name = "near"',
      `endpoint = "quic://${quic}"`,
      ...device.shows,
      `token-file = "${token}"`,
      `cert-fingerprint = "${String(pair["cert_fingerprint"])}"`,
    ];
    home.configure(`${POLICY}${remote.join("\n")}\n`);
    const types = async (word: string) => {
      await phux("send-keys", "near/@1", word, "Enter");
      await until(
        async () => (await phux("snapshot", "@1")).includes(word),
        () => `${word}, typed on the device`,
      );
    };
    await types("before");
    const pid = (await status())["pid"];

    place(home, newer, "newer");
    const [program, app] = [installed(home), join(installed(home), "../../..")];
    const mark = `0081;${Math.floor(Date.now() / 1000).toString(16)};Safari;`;
    await run(["/usr/bin/xattr", "-r", "-w", MARK, mark, app, home.phux], home.env);
    const named = (await phux("--version")).trim().split(" ").at(-1) ?? "";
    await phux("upgrade", "--json");
    const now = await status();
    if (now["pid"] !== pid || !String(now["server_version"]).includes(named))
      throw new Failure(`not ${named} in process ${String(pid)}: ${JSON.stringify(now)}`);
    await runsFrom(pid, program);
    await types("after");
    for (const file of [program, home.phux]) {
      const left = await run(["/usr/bin/xattr", "-p", MARK, file], home.env);
      if (!left.startsWith("0")) throw new Failure(`${file} lost its mark: ${left}`);
    }
    say(
      "ok  marked: the server goes on with the phux that was downloaded, and a device reaches it",
    );
  } catch (error) {
    await tells(home);
    throw error;
  } finally {
    await phux("server", "stop", "--yes").catch(() => "");
    server?.kill("SIGKILL");
    await server?.exited;
    rmSync(home.folder, { recursive: true, force: true });
  }
}
