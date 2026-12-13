import { MailInbox, settleMail, waitForMail, type MailDelivery } from "../../runtime/src/mail.js";

/** The CLI validates this explicit record and selects its inbox. */
export function hasChatMailbox(env: NodeJS.ProcessEnv): boolean {
  return Boolean(env.PHUX_CHAT_RECORD);
}

/** The one OpenCode session API mail needs: durable synthetic input. */
export interface SyntheticInput {
  synthetic(input: {
    readonly sessionID: string;
    readonly id?: string;
    readonly text: string;
    readonly description?: string;
    readonly metadata?: { readonly [key: string]: string[] };
    readonly delivery?: "steer" | "queue";
    readonly resume?: boolean;
  }): Promise<unknown>;
}

export interface OpenCodeMailOptions {
  readonly sessions: SyntheticInput;
  /** The session this TUI shows, which receives its pane or explicit chat mail. */
  readonly visibleSession: () => string | undefined;
  readonly env: NodeJS.ProcessEnv;
  /** Takes the next mail; tests replace the `phux mail wait` subprocess. */
  readonly wait?: (signal: AbortSignal) => Promise<MailDelivery | null>;
  /** Returns mail OpenCode refused; tests replace the `phux mail release` subprocess. */
  readonly release?: (delivery: MailDelivery) => Promise<void>;
  readonly onError?: (error: unknown) => void;
}

/**
 * This pane's mail, admitted to the visible session's inbox as a synthetic
 * message. `queue` waits for a running turn to end; `resume` starts one when
 * the session is idle. The TUI runs the loop only while a session is shown,
 * nothing is taken while none is, and mail that cannot be admitted (the
 * session went away, the service refused it) is released for the next wait.
 */
export function openCodeMail(options: OpenCodeMailOptions): MailInbox {
  const cli = { env: options.env, lease: true, limit: 1 };
  const take = options.wait ?? ((signal: AbortSignal) => waitForMail(cli, signal));
  return new MailInbox({
    canWait: () => options.visibleSession() !== undefined,
    wait: take,
    release: options.release ?? ((delivery) => settleMail(cli, delivery, false)),
    confirm: (delivery) => settleMail(cli, delivery, true),
    deliver: async (delivery) => {
      const sessionID = options.visibleSession();
      if (sessionID === undefined) {
        throw new Error(`no session is shown for mail ${delivery.ids.join(", ")}; releasing it`);
      }
      await options.sessions.synthetic({
        sessionID,
        id: `msg_phux_${sessionID}_${delivery.ids.join("_")}`,
        text: delivery.text,
        description: "phux mail",
        metadata: { phux_mail_ids: [...delivery.ids] },
        delivery: "queue",
        resume: true,
      });
    },
    ...(options.onError === undefined ? {} : { onError: options.onError }),
  });
}
