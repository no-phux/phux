import {
  TranscriptGate,
  summarizeArgs,
  transcriptData,
  type ToolStatus,
  type TranscriptData,
  type TranscriptEntry,
  type TranscriptMode,
} from "../../runtime/src/transcript.js";

/** Of a session that was there before, so many of the last messages are told. */
const MOST_MESSAGES = 48;
const MOST_ENTRIES = 256;

/** The fields used of an OpenCode V2 `SessionMessageInfo`. */
export interface OpenCodeMessage {
  readonly type: string;
  readonly id: string;
  readonly text?: string;
  readonly command?: string;
  readonly status?: string;
  readonly time?: { readonly created?: number; readonly completed?: number };
  readonly content?: readonly OpenCodePart[];
  readonly error?: { readonly message?: string };
}

interface OpenCodePart {
  readonly type: string;
  readonly id?: string;
  readonly name?: string;
  readonly text?: string;
  readonly time?: { readonly created?: number; readonly completed?: number };
  readonly state?: {
    readonly status: string;
    readonly input?: unknown;
    readonly content?: readonly { readonly type: string; readonly text?: string }[];
    readonly error?: { readonly message?: string };
  };
}

/** Maps the messages that OpenCode shows of one session to `phux.transcript/v1`, each state of an entry once. */
export class OpenCodeTranscript {
  // It remembers more than one look can have, or the oldest would be sent again and again.
  private readonly gate: TranscriptGate;

  constructor(private readonly mode: Exclude<TranscriptMode, "off">, now: () => number = Date.now) {
    this.gate = new TranscriptGate(now, undefined, 4 * MOST_ENTRIES);
  }

  /** What is new in them since the last look. */
  look(messages: readonly OpenCodeMessage[]): TranscriptData[] {
    return messages.slice(-MOST_MESSAGES)
      .flatMap((message) => this.entries(message))
      .slice(-MOST_ENTRIES)
      .filter((entry) => this.gate.admit(entry))
      .map((entry) => transcriptData("opencode", entry));
  }

  private entries(message: OpenCodeMessage): TranscriptEntry[] {
    if (message.type === "user") return words(message.id, "user", message.text, true);
    if (message.type === "shell") {
      const status = message.status === "running" ? "running" : message.status === "exited" ? "ok" : "error";
      return [tool(message.id, "shell", { command: message.command }, status, "")];
    }
    if (message.type !== "assistant") return [];
    const parts = message.content ?? [];
    const isOver = message.time?.completed !== undefined;
    const entries = parts.flatMap((part, index) => {
      // Only the last part still grows.
      const isWhole = isOver || index < parts.length - 1;
      const id = `${message.id}-${index}`;
      if (part.type === "text") return words(id, "assistant", part.text, isWhole);
      if (part.type === "reasoning") return isWhole || part.time?.completed !== undefined ? words(id, "thinking", part.text, true) : [];
      return part.type === "tool" ? this.call(part, id) : [];
    });
    return [...entries, ...words(`${message.id}-error`, "system", message.error?.message, true)];
  }

  private call(part: OpenCodePart, id: string): TranscriptEntry[] {
    const state = part.state;
    // Its arguments are still being written.
    if (state === undefined || state.status === "streaming" || part.name === undefined) return [];
    const status = state.status === "completed" ? "ok" : state.status === "error" ? "error" : "running";
    return [tool(part.id ?? id, part.name, state.input, status, this.mode === "full" ? output(state) : "")];
  }
}

function output(state: NonNullable<OpenCodePart["state"]>): string {
  const text = (state.content ?? []).flatMap((block) => block.text === undefined ? [] : [block.text]);
  return [...text, state.error?.message ?? ""].filter((line) => line !== "").join("\n");
}

function words(id: string, role: TranscriptEntry["role"], text: string | undefined, final: boolean): TranscriptEntry[] {
  return text === undefined || text.trim() === "" ? [] : [{ id, role, text, truncated: false, final }];
}

function tool(id: string, name: string, input: unknown, status: ToolStatus, output: string): TranscriptEntry {
  return {
    id, role: "tool", text: "", truncated: false, final: status !== "running",
    tool: { name, call_id: id, summary: summarizeArgs(input), status, output },
  };
}
