// What holds on a computer that somebody manages, with a real /etc/phux/policy.toml: the server, and the commands that
// lead out of this computer. The policy is written with sudo, so it is for a runner of GitHub, which is thrown away.
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:net";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { table } from "../lib/value.ts";
import { run, until } from "./packed.ts";
import { has, Person, type Ran, same } from "./words-home.ts";

const POLICY = "/etc/phux/policy.toml";
const IT = 'managed-by = "Example IT"\n';
const PATH = { PATH: "/usr/bin:/bin" };
const BYTES = "through";

/** Nobody is locked out of a computer that is not thrown away. */
function mayWrite(): void {
  const { GITHUB_ACTIONS, RUNNER_ENVIRONMENT } = process.env;
  if (GITHUB_ACTIONS !== "true" || RUNNER_ENVIRONMENT !== "github-hosted") {
    throw new Failure(`this writes ${POLICY}, so it runs only on a runner of GitHub`);
  }
  if (existsSync(dirname(POLICY))) throw new Failure(`${dirname(POLICY)} is there already`);
}

async function policy(p: Person, text: string, mode = "644"): Promise<void> {
  const from = p.write("policy.toml", text);
  await run(["sudo", "-n", "install", "-D", "-o", "root", "-m", mode, from, POLICY], PATH);
}

/** The server and what goes on beside it. All of it is ended, whatever happens. */
class Machine {
  readonly p: Person;
  private readonly running: Bun.Subprocess[] = [];
  private readonly echo: Server = createServer((socket) => socket.end(BYTES));
  private port = 0;

  constructor(program: string) {
    this.p = new Person(program);
    // A build that is no release has it beside it.
    const edge = join(dirname(program), "phux-edge");
    if (existsSync(edge)) copyFileSync(edge, this.p.at("bin/phux-edge"));
    this.p.home.configure(`[forward]\nagent = true\n[policy]\nmode = "paired"\n`);
  }

  async begins(): Promise<void> {
    await new Promise<void>((done) => this.echo.listen(0, "127.0.0.1", done));
    const at = this.echo.address();
    if (at === null || typeof at === "string") throw new Failure("no port");
    this.port = at.port;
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

  /** It says into `log` what it says. */
  starts(argv: string[], log: string, env: Record<string, string> = {}): Bun.Subprocess {
    const file = this.p.at(log);
    writeFileSync(file, "");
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

  said(log: string): string {
    return ["", ".err"].map((end) => readFileSync(this.p.at(log + end), "utf8")).join("");
  }

  async serves(what: string, ...outside: string[]): Promise<Bun.Subprocess> {
    const words = ["server", "--no-seed", ...outside];
    const server = this.starts([this.p.home.phux, ...words], "server");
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
    const ran = await this.p.phux(["server", "--no-seed"]);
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

  forward(way: "-L" | "-R"): string[] {
    return ["forward", way, `0:127.0.0.1:${String(this.port)}`];
  }

  /** Each way carries bytes until it is ended. Given back is what asks it once more. */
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

  /** What leads out of this computer is refused, and says who refuses it. */
  async refuses(what: string, why: string): Promise<void> {
    const env = { SSH_AUTH_SOCK: this.p.at("run/agent") };
    for (const args of [
      ["pair", "--json"],
      this.forward("-L"),
      this.forward("-R"),
      ["forward", "--agent", "--yes"],
      ...COMING,
    ]) {
      const ran = await bounded(this.p, args, env);
      if (isComing(args, ran)) continue;
      const name = `phux ${args.join(" ")}, ${what}`;
      has(name, ran.out + ran.err, why);
      if (ran.code === 0) throw new Failure(`${name}: it went well`);
    }
  }

  async gone(): Promise<void> {
    for (const one of [...this.running].reverse()) await this.ends(one);
    this.echo.close();
    this.p.gone();
  }
}

/** These are not in every phux yet. One that is there is held to the same. */
const COMING = [
  ["relay", "connect", "127.0.0.1:9", "--token-file", "token"],
  ["web", "--no-open"],
];
const isComing = (args: string[], ran: Ran): boolean =>
  COMING.includes(args) && ran.err.includes("is not in this phux yet");

/** What should be refused ends by itself, and is ended if it doesn't. */
async function bounded(p: Person, args: string[], env: Record<string, string>): Promise<Ran> {
  const one = Bun.spawn([p.home.phux, ...args], {
    env: { ...p.home.env, ...env },
    cwd: p.home.folder,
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

async function answer(port: number): Promise<string> {
  let said = "";
  const { promise, resolve } = Promise.withResolvers<string>();
  const timer = setTimeout(() => {
    resolve(`${said} and no end`);
  }, 10_000);
  await Bun.connect({
    hostname: "127.0.0.1",
    port,
    socket: {
      data: (_, bytes) => {
        said += bytes.toString();
      },
      close: () => {
        resolve(said);
      },
      error: () => {
        resolve(said);
      },
    },
  });
  const all = await promise;
  clearTimeout(timer);
  return all;
}

async function allowed(m: Machine, what: string): Promise<void> {
  const server = await m.serves(what, "--quic", "127.0.0.1:0");
  await m.terminal(what);
  const minted = table(JSON.parse((await m.p.does("pair", "--json")).out));
  if (typeof minted["schema_version"] !== "number") throw new Failure(`phux pair, ${what}`);
  for (const way of ["-L", "-R"] as const) await m.ends((await m.carries(way)).one);
  await m.lends();
  await m.ends(server);
}

/** The policy counts from when it is written, also for what goes on already. */
async function meanwhile(m: Machine): Promise<void> {
  const server = await m.serves("before the policy changes");
  const ways = [await m.carries("-L"), await m.carries("-R")];
  await policy(m.p, `${IT}allow-forwarding = false\n`);
  for (const { asks } of ways) same("a connection that is forbidden by now", await asks(), "");
  await m.terminal("once the policy has changed");
  await policy(m.p, IT);
  for (const { asks } of ways) same("a connection that is allowed again", await asks(), BYTES);
  for (const { one } of ways) await m.ends(one);
  await m.ends(server);
}

export async function policyCheck(
  program: string,
  without: boolean,
  say: (line: string) => void,
): Promise<void> {
  if (!without) mayWrite();
  const m = new Machine(program);
  try {
    m.p.write("token", "a-token\n");
    await m.begins();
    await allowed(m, "without a policy");
    say("ok  without a policy");
    if (without) return;

    await policy(m.p, IT);
    await allowed(m, "where all is allowed");
    say("ok  a policy that allows it");
    await meanwhile(m);
    say("ok  a policy that changes meanwhile");

    const locks = ["remote", "pairing", "relay", "forwarding"].map(
      (name) => `allow-${name} = false`,
    );
    for (const [what, text, why] of [
      ["where it is forbidden", `${IT}${locks.join("\n")}\n`, "Example IT"],
      ["where a newer phux is needed", `${IT}min-version = "99.0"\n`, "99.0"],
    ] as const) {
      await policy(m.p, text);
      const server = await m.serves(what);
      await m.terminal(what);
      await m.refuses(what, why);
      await m.ends(server);
      say(`ok  ${what}`);
    }

    await policy(m.p, `${IT}[network]\ndeny-transports = ["unix"]\n`);
    await m.servesNot("where none may run", "network.deny-transports");
    for (const [what, text, mode] of [
      ["that is no policy", "allow-remote = maybe\n", "644"],
      ["that others can write", IT, "666"],
      ["that only root can read", IT, "600"],
    ] as const) {
      await policy(m.p, text, mode);
      await m.servesNot(`with a file ${what}`, "can not be trusted");
      await m.refuses(`with a file ${what}`, "policy");
    }
    say("ok  a policy that nobody can trust");
  } finally {
    await m.gone();
    if (!without) await run(["sudo", "-n", "rm", "-rf", dirname(POLICY)], PATH);
  }
}
