// `phux web` of an installed phux: the page that it carries is whole, and a door that ends gives the terminal back.
import { Failure } from "../lib/command.ts";
import { Attach, type Home, until } from "./packed.ts";

async function given(address: string): Promise<Response> {
  const answer = await fetch(address);
  if (!answer.ok) throw new Failure(`${address}: ${answer.status}`);
  return answer;
}

export async function webCheck(home: Home, say: (line: string) => void): Promise<void> {
  const door = new Attach(home, ["web", "--no-open"], {}, home.phux);
  try {
    const address = () => /http:\/\/127\.0\.0\.1:\d+\//.exec(door.output)?.[0];
    await until(
      () => address() !== undefined,
      () => `the address of the page:\n${door.output}`,
    );
    const at = address() ?? "";
    const page = await (await given(at)).text();
    for (const [, name] of page.matchAll(/(?:src|href)="([^":]+)"/g)) {
      await given(new URL(name ?? "", at).href);
    }
    const module = await (await given(`${at}phux.wasm`)).arrayBuffer();
    if (!WebAssembly.validate(module)) throw new Failure("the page's module is no module");
    door.type("\x03");
    await door.ended(0);
    say("ok  2.0: phux web gives out its page, and ends");
  } finally {
    await door.close();
  }
}
