// Whether the real server lets in another user of the computer, who can reach its socket because somebody opened it.
import { chmodSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Missed } from "./rig.ts";
import { place, Tried } from "./stopped.ts";

/** Says these bytes to the socket, and prints how many come back before it is closed, or within three seconds. */
const ASKS = `
use IO::Socket::UNIX; $SIG{PIPE} = "IGNORE";
my $s = IO::Socket::UNIX->new(Peer => $ARGV[0]) or die "not reached: $!";
syswrite $s, pack("H*", $ARGV[1]); $SIG{ALRM} = sub { print 0; exit }; alarm 3;
print sysread($s, my $said, 4096) || 0;`;

/** What a command line says first. */
async function hello(phux: string, root: string): Promise<string> {
  const at = place(mkdtempSync(join(root, "h")));
  const said = Promise.withResolvers<string>();
  const socket = join(at.folder, "s");
  const ear = Bun.listen({
    unix: socket,
    socket: {
      data(from, bytes) {
        said.resolve(bytes.toString("hex"));
        from.end();
      },
    },
  });
  const client = Bun.spawn([phux, "ls", "-q"], { env: at.env, stdout: "ignore", stderr: "ignore" });
  const words = await Promise.race([said.promise, Bun.sleep(10_000)]);
  client.kill();
  await client.exited;
  ear.stop(true);
  return words ?? "";
}

/** `as` is how to run a program as the other one, such as `sudo -n -u nobody`. */
export async function anotherUser(phux: string, as: readonly string[]): Promise<number> {
  const root = mkdtempSync(join(tmpdir(), "pu-"));
  const words = await hello(phux, root);
  if (words === "") throw new Missed("the first words of a client");
  const at = place(mkdtempSync(join(root, "u")));
  const socket = join(at.folder, "s");
  const server = Tried.start(phux, at);
  const heard = async (who: readonly string[]): Promise<number> => {
    const command = [...who, "perl", "-e", ASKS, socket, words];
    const ran = Bun.spawn(command, {
      cwd: "/",
      stdin: "ignore",
      stdout: "pipe",
      stderr: "inherit",
    });
    const count = await ran.stdout.text();
    if ((await ran.exited) !== 0) throw new Missed(`${command[0] ?? ""} to reach the socket`);
    return Number(count);
  };
  try {
    if (!(await server.answers()) || !existsSync(socket)) throw new Missed("the server to start");
    for (const folder of [root, at.folder]) chmodSync(folder, 0o711);
    chmodSync(socket, 0o666);
    if ((await heard([])) === 0) throw new Missed("its own user to be answered");
    const count = await heard(as);
    if (count !== 0)
      throw new Missed(`another user to hear nothing, and not ${String(count)} bytes`);
  } finally {
    await server.kill();
    rmSync(root, { recursive: true });
  }
  console.log("its own user is answered at the socket, and another one is not");
  return 0;
}
