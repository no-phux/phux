// A computer for policy.ts: a server, and everything beside it that the ways out of it lead to. What belongs to the
// system (systemd, launchd, the tailnet) is a stand-in, so nothing stays on the runner.
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { createServer, type Server } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { run, until } from "./packed.ts";
import { has, Person, type Ran, same } from "./words-home.ts";

const PATH = { PATH: "/usr/bin:/bin" };
const BYTES = "through";
const IS_MAC = process.platform === "darwin";
const UNIT = IS_MAC
  ? "Library/LaunchAgents/com.phux.server.plist"
  : ".config/systemd/user/phux.service";
const LOOKED = ".local/state/phux/update-check.json";
const CONFIG = '[forward]\nagent = true\n[policy]\nmode = "paired"\n';
const TAILNET = `[ "$1" = status ] || exit 1
echo '{"BackendState":"Running","Self":{"DNSName":"here.example.ts.net."},"Peer":{}}'
`;
const PAGE = [
  "index.html",
  "phux.css",
  "phux.js",
  "phux.wasm.gz",
  "Icons.ttf.gz",
  "PaperMono-Regular.woff2",
];

export class Machine {
  readonly p: Person;
  private readonly running: Bun.Subprocess[] = [];
  private readonly echo: Server = createServer((socket) => socket.end(BYTES));
  private port = 0;

  constructor(program: string) {
    this.p = new Person(program);
    // A build that is no release has it beside it.
    const edge = join(dirname(program), "phux-edge");
    if (existsSync(edge)) copyFileSync(edge, this.p.at("bin/phux-edge"));
    mkdirSync(this.p.at("tools"));
    for (const [name, text] of [
      ["systemctl", "exit 0\n"],
      ["loginctl", "exit 0\n"],
      ["launchctl", "exit 0\n"],
      ["tailscale", TAILNET],
    ] as const) {
      chmodSync(this.p.write(`tools/${name}`, `#!/bin/sh\n${text}`), 0o755);
    }
    for (const name of PAGE) this.p.write(`page/${name}`, "the page");
    Object.assign(this.p.home.env, {
      PATH: `${this.p.at("tools")}:/usr/bin:/bin`,
      PHUX_TAILSCALE: this.p.at("tools/tailscale"),
      PHUX_WEB_PAGE: this.p.at("page"),
      PHUX_NO_UPDATE_CHECK: "",
      // On a Mac that says which folders are for trying things.
      TMPDIR: tmpdir(),
    });
  }

  async begins(): Promise<void> {
    this.port = await listens(this.echo);
    const key = this.p.at("key");
    await run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "lent-key", "-f", key], PATH);
    const agent = this.p.at("run/agent");
    this.starts(["ssh-agent", "-D", "-a", agent], "agent.log");
    await until(
      () => existsSync(agent),
      () => "the ssh-agent",
    );
    await run(["ssh-add", "-q", key], { ...PATH, SSH_AUTH_SOCK: agent });
  }

  /** What it says is in `log`. */
  private starts(argv: string[], log: string, env: Record<string, string> = {}): Bun.Subprocess {
    const file = this.p.at(log);
    writeFileSync(file, "");
    writeFileSync(`${file}.err`, "");
    const one = Bun.spawn(argv, {
      env: { ...this.p.home.env, ...env },
      cwd: this.p.home.folder,
      stdio: ["ignore", Bun.file(file), Bun.file(`${file}.err`)],
    });
    this.running.push(one);
    return one;
  }

  async ends(one: Bun.Subprocess): Promise<void> {
    one.kill("SIGTERM");
    await one.exited;
    this.running.splice(this.running.indexOf(one), 1);
  }

  private said(log: string): string {
    return ["", ".err"].map((end) => readFileSync(this.p.at(log + end), "utf8")).join("");
  }

  async serves(what: string, ...outside: string[]): Promise<Bun.Subprocess> {
    this.p.home.configure(CONFIG);
    const server = this.starts([this.p.home.phux, "server", "--no-seed", ...outside], "server");
    await until(
      async () => {
        if (server.exitCode !== null) {
          throw new Failure(`${what}: no server: ${this.said("server")}`);
        }
        return (await this.p.phux(["ls"])).code === 0;
      },
      () => `the server, ${what}: ${this.said("server")}`,
    );
    return server;
  }

  async servesNot(what: string, why: string): Promise<void> {
    const ran = await this.asks(["server", "--no-seed"]);
    has(`the server, ${what}`, ran.err, why);
    if (ran.code === 0) throw new Failure(`the server, ${what}, ended as if all were well`);
  }

  async terminal(what: string): Promise<void> {
    const name = `t${String(Date.now())}`;
    await this.p.does("new", "-s", name, "--json");
    await this.p.does("send-keys", name, "echo from-$((40+2))", "Enter");
    await until(
      async () => (await this.p.phux(["snapshot", name])).out.includes("from-42"),
      () => `a terminal, ${what}`,
    );
  }

  private forward(way: "-L" | "-R"): string[] {
    return ["forward", way, `0:127.0.0.1:${String(this.port)}`];
  }

  /** This way carries bytes until it is ended. Given back is what asks it once more. */
  async carries(way: "-L" | "-R"): Promise<{ one: Bun.Subprocess; asks: () => Promise<string> }> {
    const log = `forward${way}`;
    const one = this.starts([this.p.home.phux, ...this.forward(way)], log);
    const at = (): string | undefined => /127\.0\.0\.1:(\d+)/.exec(this.said(log))?.[1];
    await until(
      () => at() !== undefined,
      () => `forward ${way}: ${this.said(log)}`,
    );
    const asks = (): Promise<string> => answer(Number(at()));
    same(`forward ${way}`, await asks(), BYTES);
    return { one, asks };
  }

  /** Takes away each edge that phux unpacked, as somebody does who clears folders. How many there were. */
  async clears(): Promise<number> {
    const words = [this.p.at(".local"), "-name", "phux-edge", "-type", "f", "-print", "-delete"];
    return (await run(["find", ...words], PATH)).split("\n").length - 1;
  }

  /** The keys of this computer, as a program in a block sees them. */
  async lends(): Promise<void> {
    const env = { SSH_AUTH_SOCK: this.p.at("run/agent") };
    const lent = this.starts([this.p.home.phux, "forward", "--agent", "--yes"], "lent", env);
    await until(
      async () => {
        const script = 'ssh-add -l >"$HOME/part" 2>&1; mv "$HOME/part" "$HOME/keys"; sleep 1';
        await this.p.does("spawn", "--", "sh", "-c", script);
        await Bun.sleep(300);
        const keys = this.p.at("keys");
        return existsSync(keys) && readFileSync(keys, "utf8").includes("lent-key");
      },
      () => `the keys: ${this.said("lent")}${this.p.text("keys")}`,
    );
    await this.ends(lent);
  }

  /** A relay of its own, which the server reaches. */
  async relays(): Promise<void> {
    const free = createServer();
    const at = `127.0.0.1:${String(await listens(free))}`;
    await new Promise((done) => free.close(done));
    const relay = this.starts([this.p.home.phux, "relay", "run", "--listen", at], "relay");
    await until(
      () => this.said("relay").includes("listening on"),
      () => `the relay: ${this.said("relay")}`,
    );
    const paired = table(
      JSON.parse((await this.p.does("relay", "pair", "--route", "studio", "--json")).out),
    );
    const connects = ["relay", "connect", at, "--json"];
    const ran = await this.p.phux(connects, `${String(paired["token"])}\n`);
    if (ran.code !== 0) throw new Failure(`relay connect: ${ran.out}${ran.err}`);
    same("the tunnel", table(JSON.parse(ran.out))["tunnel"], { state: "up" });
    await this.ends(relay);
  }

  /** `phux web` needs a terminal, which `script` gives it. */
  private web(): string[] {
    const web = [this.p.home.phux, "web", "--no-open"];
    return IS_MAC
      ? ["script", "-q", "/dev/null", ...web]
      : ["script", "-qefc", web.join(" "), "/dev/null"];
  }

  async shows(): Promise<void> {
    const web = this.starts(this.web(), "web");
    const at = (): string | undefined => /http:\/\/[^\s#]+/.exec(this.said("web"))?.[0];
    await until(
      () => at() !== undefined,
      () => `phux web: ${this.said("web")}`,
    );
    same("the page", await (await fetch(at() ?? "")).text(), "the page");
    await this.ends(web);
  }

  /** Written for a system that is a stand-in, and taken out again. No server may be there. */
  async installs(): Promise<void> {
    this.p.home.configure(CONFIG);
    await this.p.does("service", "install", "--quic", "127.0.0.1:47619");
    has("the unit", this.p.text(UNIT), "127.0.0.1:47619");
    await this.p.does("service", "uninstall");
  }

  async tailnet(what: string, state: string): Promise<void> {
    const found = table(JSON.parse((await this.p.does("host", "discover", "--json")).out));
    same(`the tailnet, ${what}`, table(found["tailscale"])["state"], state);
  }

  /** Whether it looked is in the note that it writes. */
  async looks(what: string, does: boolean): Promise<void> {
    const note = this.p.at(LOOKED);
    await run(["rm", "-f", note], PATH);
    await this.p.does("update", "--notice");
    same(`phux looks for a newer one, ${what}`, existsSync(note), does);
  }

  /** What leads out of this computer is refused, and says who refuses it. A server has to run. */
  async refuses(what: string, why: string): Promise<void> {
    for (const args of [
      ["pair", "--json"],
      this.forward("-L"),
      this.forward("-R"),
      ["forward", "--agent", "--yes"],
      ["relay", "run", "--listen", "127.0.0.1:0"],
      ["relay", "pair", "--route", "studio"],
      ["relay", "connect", "127.0.0.1:9"],
      ["service", "install", "--adopt", "--quic", "127.0.0.1:0"],
      ["service", "install", "--adopt", "--listen", "127.0.0.1:0"],
      ["host", "discover", "--login"],
    ]) {
      const ran = await this.asks(args);
      refused(`phux ${args.join(" ")}, ${what}`, ran, why);
    }
    // It names no one.
    refused(`phux web, ${what}`, await this.ran(this.web()), "policy");
    if (existsSync(this.p.at(UNIT))) throw new Failure(`there is a unit, ${what}`);
    await this.tailnet(what, "not_installed");
    await this.looks(what, false);
  }

  private asks(args: string[]): Promise<Ran> {
    return this.ran([this.p.home.phux, ...args]);
  }

  /** What should be refused ends by itself, and is ended if it doesn't. */
  private async ran(argv: string[]): Promise<Ran> {
    const one = Bun.spawn(argv, {
      env: { ...this.p.home.env, SSH_AUTH_SOCK: this.p.at("run/agent") },
      cwd: this.p.home.folder,
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 20_000,
    });
    const [out, err, code] = await Promise.all([
      new Response(one.stdout).text(),
      new Response(one.stderr).text(),
      one.exited,
    ]);
    return { code, out, err };
  }

  async gone(): Promise<void> {
    for (const one of [...this.running].reverse()) await this.ends(one);
    this.echo.close();
    this.p.gone();
  }
}

function refused(name: string, ran: Ran, why: string): void {
  has(name, ran.out + ran.err, why);
  if (ran.code === 0) throw new Failure(`${name}: it went well`);
}

async function listens(server: Server): Promise<number> {
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const at = server.address();
  if (at === null || typeof at === "string") throw new Failure("no port");
  return at.port;
}

/** What comes from there until it ends. */
async function answer(port: number): Promise<string> {
  let said = "";
  const { promise, resolve } = Promise.withResolvers<string>();
  const timer = setTimeout(() => {
    resolve(`${said} and no end`);
  }, 10_000);
  const ends = (): void => {
    resolve(said);
  };
  await Bun.connect({
    hostname: "127.0.0.1",
    port,
    socket: {
      data: (_, bytes) => {
        said += bytes.toString();
      },
      close: ends,
      error: ends,
    },
  });
  const all = await promise;
  clearTimeout(timer);
  return all;
}
