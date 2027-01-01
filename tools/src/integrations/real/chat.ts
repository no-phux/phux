// A pane's agent as a client of phux has it: the conversation that it reads,
// what it says in there, and the questions that it answers.
import { randomBytes } from "node:crypto";
import { type Opaque, Refused, Wire } from "./wire.ts";

export interface Entry {
  readonly id: string;
  readonly role: string;
  readonly text: string;
  readonly final: boolean;
  readonly queued: boolean;
  readonly tool?: { readonly name: string; readonly status: string; readonly output: string };
}
export interface State {
  readonly phase: string;
  readonly why?: string;
  readonly busy?: boolean;
  readonly title?: string;
  readonly agent?: string;
  readonly model?: string;
}
export interface Cut {
  readonly entries: readonly Entry[];
  readonly older: boolean;
  readonly state: State;
}
/** What is left out of an entry is empty or false. */
const whole = (entry: Entry): Entry => ({
  ...entry,
  text: entry.text ?? "",
  queued: entry.queued ?? false,
});

export type Change =
  | { readonly put: Entry }
  | { readonly add: { readonly id: string; readonly text: string } }
  | { readonly drop: string }
  | { readonly older: true }
  | { readonly state: State };

/** An open question. */
export interface Ask {
  readonly id: string;
  readonly revision: number;
  readonly title: string;
  readonly body?: string;
  readonly answerable: boolean;
  readonly form: string | { readonly choice?: { readonly options: readonly Option[] } };
}
interface Option {
  readonly id: string;
  readonly label: string;
}
export interface Block {
  readonly block: {
    readonly key: string;
    readonly alias: number;
    readonly bound_to?: string | null;
    readonly made_by: { readonly creator: string; readonly flavor: string };
  };
  readonly asks: readonly Ask[];
  /** What it last said. One that was just made has said nothing. */
  readonly status: {
    readonly detail?: {
      readonly native_id?: string;
      readonly fresh?: { readonly id: string };
      readonly over?: boolean;
      readonly talk?: { readonly why?: string };
    };
  } | null;
}

function put(entries: readonly Entry[], entry: Entry): Entry[] {
  const at = entries.findIndex((one) => one.id === entry.id);
  if (at !== -1 && entries[at]!.queued === entry.queued) return entries.with(at, entry);
  const others = entries.filter((one) => one.id !== entry.id);
  const waits = others.findIndex((one) => one.queued);
  return others.toSpliced(entry.queued || waits === -1 ? others.length : waits, 0, entry);
}

/** What a picture is after `change`. */
export function take(cut: Cut, change: Change): Cut {
  const { entries } = cut;
  if ("put" in change) return { ...cut, entries: put(entries, whole(change.put)) };
  if ("drop" in change) {
    return { ...cut, entries: entries.filter((one) => one.id !== change.drop) };
  }
  if ("state" in change) return { ...cut, state: change.state };
  if ("older" in change) return { ...cut, older: true };
  const { id, text } = change.add;
  const longer = (one: Entry) => (one.id === id ? { ...one, text: one.text + text } : one);
  return { ...cut, entries: entries.map(longer) };
}

/** The session that an agent has now in the block `pane`. */
export const newestSession = (blocks: readonly Block[], pane: string) =>
  blocks
    .filter(({ block }) => block.bound_to === pane && block.made_by.creator === "phux.agent")
    .filter(({ status }) => status?.detail?.over !== true)
    .toSorted((one, other) => one.block.alias - other.block.alias)
    .at(-1);

/** Names what is asked for: the same one twice is done once. */
export const operation = () => randomBytes(16);

/** One client that shows the agent of one pane. */
export class Chat {
  /** What it shows, once there is a view. */
  cut: Cut | undefined;
  /** How often text came on its own, and each phase and picture that there was. */
  added = 0;
  cuts = 0;
  readonly phases: string[] = [];
  /** Why the view is over, in the server's word or, when it says more, in a sentence. */
  end: string | undefined;
  private stream: Buffer | undefined;
  private parts: Buffer[] = [];

  private constructor(
    readonly wire: Wire,
    private readonly alias: number,
  ) {
    wire.onMessage = (message) => this.hear(message.name, message);
  }

  /** `pane` is as phux names it, such as `@2`. */
  static async of(pane: string, onlyLooks = false): Promise<Chat> {
    const wire = await Wire.open(process.env["PHUX_SOCKET"] ?? "", onlyLooks);
    return new Chat(wire, Number(pane.slice(1)));
  }

  /** The blocks here, and how many of a session want the person. */
  private async look(): Promise<{ blocks: Block[]; needs: number }> {
    const [host] = await this.wire.ask("HOST_READ", {});
    const { sessions } = host!["view"] as {
      sessions: { session: { key: string }; needs_you: number }[];
    };
    const read = sessions.map(async ({ session, needs_you }) => {
      const parts = await this.wire.ask("SESSION_READ", { session: session.key });
      const blocks = parts.flatMap((part) => (part["view"] as { blocks: Block[] }).blocks);
      return { blocks, needs: needs_you };
    });
    const found = (await Promise.all(read)).find(({ blocks }) => blocks.some(this.isPane));
    if (found === undefined) throw new Error(`@${this.alias} is not there`);
    return found;
  }

  private readonly isPane = ({ block }: Block) => block.alias === this.alias;
  private at = (block: string) => ({ host: this.wire.host, block });

  private async pane(): Promise<string> {
    return (await this.look()).blocks.find(this.isPane)!.block.key;
  }

  /** The block of the conversation that the pane has now. */
  async session(): Promise<Block | undefined> {
    const { blocks } = await this.look();
    const pane = blocks.find(this.isPane)!.block.key;
    return newestSession(blocks, pane);
  }

  private async key(): Promise<string> {
    const session = await this.session();
    if (session === undefined) throw new Error("the pane has no conversation");
    return session.block.key;
  }

  asks = async () => (await this.session())?.asks ?? [];
  needsYou = async () => (await this.look()).needs;

  /** Show the conversation that the pane has now. */
  async open(): Promise<void> {
    this.hide();
    this.cut = undefined;
    this.end = undefined;
    const block = this.at(await this.key());
    await this.wire.ask("VIEW_OPEN", { block, output: "conversation", formats: ["talk/1"] });
  }

  /** Show the terminal again. */
  hide(): void {
    if (this.stream !== undefined) this.wire.send("VIEW_CLOSE", { stream: this.stream });
    this.stream = undefined;
  }

  private async call(method: string, args: object, id: Buffer): Promise<unknown> {
    const [answer] = await this.wire.ask("BLOCK_CALL", {
      to: { block: this.at(await this.key()) },
      method,
      args: {
        format: `agent.${method}/1`,
        text: JSON.stringify({ pane: await this.pane(), ...args }),
      },
      operation: id,
    });
    return JSON.parse((answer!["result"] as Opaque).text);
  }

  /** Say `text`. The answer names its entry. */
  async tell(text: string, id: Buffer = operation()): Promise<string> {
    return ((await this.call("tell", { text }, id)) as { entry: string }).entry;
  }

  /** Whether there was something to stop. */
  async stop(): Promise<boolean> {
    return ((await this.call("stop", {}, operation())) as { stopped: boolean }).stopped;
  }

  /** Answer with the choice that is called `choice`. What came of it. */
  async answer({ id, revision, form }: Ask, choice: string): Promise<string> {
    const options = typeof form === "string" ? [] : (form.choice?.options ?? []);
    const option = options.find((one) => one.id === choice || one.label === choice);
    if (option === undefined) throw new Error(`no ${choice} in ${JSON.stringify(form)}`);
    const [answered] = await this.wire.ask("ASK_ANSWER", {
      block: this.at(await this.key()),
      ask: id,
      revision,
      operation: operation(),
      reply: { choice: { chosen: [option.id] } },
    });
    return String(answered!["verdict"]);
  }

  /** Be the only one who types into the pane, or no longer. */
  async holds(claim: "Take" | "Release"): Promise<void> {
    await this.wire.ask("LEASE_CLAIM", { block: this.at(await this.pane()), claim });
  }

  private hear(name: string, fields: Readonly<Record<string, unknown>>): void {
    if (name === "VIEW_OPENED") this.stream = fields["stream"] as Buffer;
    if (this.stream === undefined || !this.stream.equals(streamOf(fields))) return;
    const bytes = fields["bytes"] as Buffer;
    if (name === "CUT_BEGIN") this.parts = [];
    if (name === "CUT_CHUNK") this.parts.push(bytes);
    if (name === "CUT_READY") this.show(JSON.parse(Buffer.concat(this.parts).toString()) as Cut);
    if (name === "OUTPUT") this.change(JSON.parse(bytes.toString()) as { changes: Change[] });
    if (name === "VIEW_END") this.end = String(fields["message"] ?? fields["why"]);
  }

  private show(cut: Cut): void {
    this.cuts += 1;
    this.cut = { ...cut, entries: cut.entries.map(whole) };
    this.phases.push(cut.state.phase);
  }

  private change({ changes }: { readonly changes: readonly Change[] }): void {
    for (const change of changes) {
      this.cut = take(this.cut!, change);
      if ("add" in change) this.added += 1;
      if ("state" in change) this.phases.push(change.state.phase);
    }
  }
}

const streamOf = ({ stream }: Readonly<Record<string, unknown>>) =>
  stream instanceof Buffer ? stream : Buffer.alloc(0);

/** The word for why `act` was refused, or `undefined` when it was not. */
export async function refusal(act: () => Promise<unknown>): Promise<string | undefined> {
  try {
    await act();
    return undefined;
  } catch (error) {
    if (error instanceof Refused) return error.reason ?? error.message;
    throw error;
  }
}
