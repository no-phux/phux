import type { OpenCodeLifecycle } from "./lifecycle.js";

/** What OpenCode asks a person, as phux is told of it. */
export interface Ask {
  readonly id: string;
  readonly data: Readonly<Record<string, unknown>>;
  /** What an answer given in phux is to OpenCode. Without this it is only answered in OpenCode. */
  readonly reply?: (text: string) => Readonly<Record<string, string>>;
}

/** More of a question is not told: one record and one command have to hold it. */
const MOST_TEXT = 1_000;
const MOST_SUGGESTIONS = 16;
const MOST_SUGGESTION_BYTES = 512;

/** Apply one OpenCode V2 server event to the phux producer. Unrelated events are ignored. */
export function applyServerEvent(
  lifecycle: OpenCodeLifecycle,
  event: { readonly type?: unknown; readonly data?: unknown },
): Promise<void> {
  if (event.data === null || typeof event.data !== "object" || Array.isArray(event.data)) return Promise.resolve();
  const data = event.data as Record<string, unknown>;
  if (event.type === "form.created") {
    const form = record(data.form);
    return typeof form?.sessionID === "string" ? lifecycle.ask(form.sessionID, formAsk(form).data) : Promise.resolve();
  }
  const sessionID = data.sessionID;
  if (typeof sessionID !== "string") return Promise.resolve();
  switch (event.type) {
    case "session.status": {
      const status = data.status;
      const statusType = status !== null && typeof status === "object" ? (status as { readonly type?: unknown }).type : undefined;
      if (statusType === "busy") return lifecycle.observeState(sessionID, "working");
      if (statusType === "idle") return lifecycle.observeState(sessionID, "idle");
      return Promise.resolve();
    }
    case "session.idle":
      return lifecycle.observeState(sessionID, "idle");
    case "session.deleted":
      return lifecycle.deleteSession(sessionID);
    case "permission.asked":
      return lifecycle.ask(sessionID, permissionAsk(data).data);
    // Its tool can run for long before it says anything more.
    case "permission.replied":
    case "form.replied":
    case "form.cancelled":
      return lifecycle.observeState(sessionID, "working");
    default:
      return Promise.resolve();
  }
}

export function deletedSessionId(event: { readonly type?: unknown; readonly data?: unknown }): string | undefined {
  if (event.type !== "session.deleted") return undefined;
  if (event.data === null || typeof event.data !== "object" || Array.isArray(event.data)) return undefined;
  const sessionID = (event.data as { readonly sessionID?: unknown }).sessionID;
  return typeof sessionID === "string" ? sessionID : undefined;
}

/** One of 2.x. Whoever says yes has to see all of what it is for, and that only OpenCode shows. */
export function permissionAsk(request: unknown): Ask {
  const { id, message, action, resources } = record(request) ?? {};
  const what = [action, ...strings(resources)].filter((part) => typeof part === "string" && part !== "").join(": ");
  return asked("permission", id, text(message) ?? what);
}

/** A form of 2.x, which is how its question tool asks. One question in it can be answered in phux. */
export function formAsk(value: unknown): Ask {
  const form = record(value) ?? {};
  const fields = [form.fields].flat().map((field) => record(field) ?? {});
  const [first = {}] = fields;
  const words = fields.map((field) => text(field.description) ?? text(field.title)).filter((one) => one !== undefined);
  const question = words.join("\n") || text(form.title);
  if (fields.length !== 1) return asked("question", form.id, question);
  const options = [first.options ?? []].flat().map((option) => record(option) ?? {});
  const labels = strings(options.map((option) => option.label));
  const ask = asked("question", form.id, question, labels);
  const { key } = first;
  const isSimple = typeof key === "string" && first.type === "string" && first.hidden !== true
    && [first.when ?? []].flat().length === 0;
  // The person has to see all that they choose from, and the question whole.
  const isWhole = question !== undefined && ask.data.question === question
    && labels.length === options.length && new Set(labels).size === labels.length
    && (labels.length === 0 || ask.data.suggestions !== undefined);
  if (!isSimple || !isWhole) return ask;
  return {
    ...ask,
    reply: (answer) => {
      const chosen = options.find((option) => option.label === answer)?.value;
      if (typeof chosen === "string") return { [key]: chosen };
      if (options.length > 0 && first.custom !== true) throw new Error("the answer is none of the choices");
      return { [key]: answer };
    },
  };
}

function asked(kind: "permission" | "question", id: unknown, question?: string, suggestions: readonly string[] = []): Ask {
  const whole = suggestions.length <= MOST_SUGGESTIONS && suggestions.every((one) =>
    one.trim() !== "" && !/\p{Cc}/u.test(one) && Buffer.byteLength(one) <= MOST_SUGGESTION_BYTES);
  return {
    id: typeof id === "string" ? id : "",
    data: {
      kind,
      ...(typeof id === "string" && { id }),
      ...(question && { question: question.length > MOST_TEXT ? `${question.slice(0, MOST_TEXT)}…` : question }),
      ...(whole && suggestions.length > 0 && { suggestions }),
    },
  };
}

/**
 * Apply one OpenCode 1.x plugin event (`{ type, properties }`) to the phux
 * producer. 1.x names a permission `permission.asked` (`permission.updated`
 * before 1.2) and also asks `question.asked`.
 */
export function applyV1Event(
  lifecycle: OpenCodeLifecycle,
  event: { readonly type?: unknown; readonly properties?: unknown },
): Promise<void> {
  const props = record(event.properties);
  if (props === undefined) return Promise.resolve();
  if (event.type === "session.deleted") {
    const id = record(props.info)?.id;
    return typeof id === "string" ? lifecycle.deleteSession(id) : Promise.resolve();
  }
  const sessionID = props.sessionID;
  if (typeof sessionID !== "string") return Promise.resolve();
  switch (event.type) {
    case "permission.asked":
    case "permission.updated": {
      const what = typeof props.permission === "string" ? props.permission : props.type;
      const patterns = [props.patterns ?? props.pattern].flat().filter((item) => typeof item === "string");
      const title = typeof props.title === "string" ? props.title : [what, ...patterns].filter(Boolean).join(": ");
      return lifecycle.ask(sessionID, asked("permission", props.id, title).data);
    }
    case "question.asked": {
      const first = record([props.questions].flat()[0]);
      const labels = strings([first?.options].flat().map((option) => record(option)?.label));
      return lifecycle.ask(sessionID, asked("question", props.id, text(first?.question), labels).data);
    }
    case "question.replied":
      return lifecycle.observeState(sessionID, "working");
    default:
      return applyServerEvent(lifecycle, { type: event.type, data: props });
  }
}

function strings(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((one) => typeof one === "string") : [];
}

function text(value: unknown): string | undefined {
  return typeof value === "string" && value.trim() !== "" ? value : undefined;
}

function record(value: unknown): Record<string, unknown> | undefined {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : undefined;
}
