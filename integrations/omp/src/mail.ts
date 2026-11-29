import type { ExtensionAPI } from "@oh-my-pi/pi-coding-agent";

import { registerConversationMail, type ConversationMailOptions, type MailInbox } from "../../runtime/src/mail.js";

export { PHUX_MAIL_CUSTOM_TYPE } from "../../runtime/src/mail.js";

export interface OmpMailOptions extends ConversationMailOptions {
  readonly executable: string;
}

/** Deliver addressed mail through OMP's native conversation API. */
export function registerOmpMail(pi: ExtensionAPI, options: OmpMailOptions): MailInbox | null {
  return registerConversationMail(pi, "agent_end", options, options.executable);
}
