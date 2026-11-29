import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

import {
  registerConversationMail,
  type ConversationMailOptions,
  type MailInbox,
} from "@phux/integration-runtime/mail";

export { PHUX_MAIL_CUSTOM_TYPE } from "@phux/integration-runtime/mail";

export interface PhuxMailOptions extends ConversationMailOptions {}

/** Deliver addressed mail through Pi's native conversation API. */
export function registerPhuxMail(pi: ExtensionAPI, options: PhuxMailOptions): MailInbox | null {
  return registerConversationMail(pi, "agent_settled", options);
}
