// Runs a real agent in phux without a network, a login or anybody's home.
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, realpathSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Failure } from "../../lib/command.ts";
import { repoPath } from "../../lib/repo.ts";
import { HOME } from "./agents.ts";

function found(program: string): string {
  const path = Bun.which(program);
  if (path === null) throw new Failure(`there is no ${program}`);
  return realpathSync(path);
}

/** The folder that a program needs: all packages beside it, or only itself. */
const needed = (program: string) => program.replace(/(\/node_modules)\/.*/, "$1");

/** What programs need of this machine. No home is among it. */
const system = [
  ...["/usr", "/etc"].flatMap((path) => ["--ro-bind", path, path]),
  ...["bin", "lib", "lib64"].flatMap((path) => ["--symlink", `usr/${path}`, `/${path}`]),
];

export interface Check {
  /** The agent, and the program that it is here. */
  readonly name: string;
  readonly agent: string;
  readonly phux: string;
  readonly socket: string;
  /** Whether its chat is what is checked, and not what phux knows of it. */
  readonly isChat: boolean;
}

/** Check one agent on one kind of server. Returns its exit code. */
export function runInSandbox({ name, agent, phux, socket, isChat }: Check): number {
  const work = mkdtempSync(join(tmpdir(), "agent-real-"));
  const [bun, node] = [realpathSync(process.execPath), found("node")];
  const [program, server] = [found(agent), found(phux)];
  const [repo, run] = [repoPath("."), "/tmp/work/run"];
  mkdirSync(join(work, "run"));
  chmodSync(join(work, "run"), 0o700);
  mkdirSync(join(work, "home/project"), { recursive: true });
  const seen = [bun, node, needed(program), server, repo].flatMap((path) => [
    "--ro-bind",
    path,
    path,
  ]);
  const env = {
    HOME,
    PATH: ["/tmp/work/bin", dirname(bun), dirname(node), "/usr/bin", "/bin"].join(":"),
    PHUX_SOCKET: `${run}/${socket}`,
    XDG_RUNTIME_DIR: run,
    TERM: "xterm-256color",
    LANG: "C.UTF-8",
    SHELL: "/bin/sh",
  };
  try {
    const inside = join(repo, "tools/src/integrations/real/inside.ts");
    const { status, error } = spawnSync(
      "bwrap",
      [
        "--unshare-all",
        "--die-with-parent",
        "--clearenv",
        ...system,
        "--tmpfs",
        "/tmp",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--bind",
        work,
        "/tmp/work",
        ...seen,
        "--chdir",
        `${HOME}/project`,
        ...Object.entries(env).flatMap(([key, value]) => ["--setenv", key, value]),
        bun,
        inside,
        name,
        program,
        join(repo, "integrations"),
        socket,
        server,
        isChat ? "chat" : "",
      ],
      { stdio: ["ignore", "inherit", "inherit"], timeout: 600_000 },
    );
    if (error !== undefined) throw new Failure(`bwrap: ${error.message}`);
    return status ?? 1;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}
