// Somebody with a home of their own, who types at a phux that is theirs.
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { Failure } from "../lib/command.ts";
import { Home } from "./packed.ts";

export interface Ran {
  code: number;
  out: string;
  err: string;
}

export function same(what: string, got: unknown, want: unknown): void {
  const [a, b] = [JSON.stringify(got), JSON.stringify(want)];
  if (a !== b) throw new Failure(`${what}: ${a.slice(0, 2000)}, not ${b.slice(0, 2000)}`);
}

export function has(what: string, text: string, part: string): void {
  if (!text.includes(part)) throw new Failure(`${what}: no ${part} in ${text.slice(0, 2000)}`);
}

export class Person {
  readonly home = new Home(mkdtempSync(join(tmpdir(), "bw.")), "phux2.sock");

  constructor(program: string) {
    for (const name of ["run", "bin"]) mkdirSync(this.at(name), { mode: 0o700 });
    copyFileSync(program, this.home.phux);
    // A block has what /etc/environment says besides, where a runner of GitHub names a folder for everybody.
    this.home.env["XDG_CONFIG_HOME"] = this.at(".config");
  }

  at(path: string): string {
    return join(this.home.folder, path);
  }

  text(path: string): string {
    return readFileSync(this.at(path), "utf8");
  }

  write(path: string, text: string): string {
    mkdirSync(dirname(this.at(path)), { recursive: true });
    writeFileSync(this.at(path), text);
    return this.at(path);
  }

  async phux(args: readonly string[], input = ""): Promise<Ran> {
    const ran = Bun.spawn([this.home.phux, ...args], {
      env: this.home.env,
      cwd: this.home.folder,
      stdin: new TextEncoder().encode(input),
      stdout: "pipe",
      stderr: "pipe",
    });
    const [out, err, code] = await Promise.all([ran.stdout.text(), ran.stderr.text(), ran.exited]);
    return { code, out, err };
  }

  async does(...args: string[]): Promise<Ran> {
    const ran = await this.phux(args);
    if (ran.code !== 0) throw new Failure(`phux ${args.join(" ")} failed: ${ran.out}${ran.err}`);
    return ran;
  }

  gone(): void {
    rmSync(this.home.folder, { recursive: true, force: true });
  }
}
