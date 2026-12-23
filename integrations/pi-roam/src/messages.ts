// The texts people read.

import { phuxMailPlugin } from "./plugin.ts";

export const messages = phuxMailPlugin.messages({
	en: {
		kindTitle: "phux address",
		view: "Address",
		tickRead: "See the address",
		tickUse: "Send phux mail",
		tickEdit: "Change the address",
		receive: "Receive phux mail",
		receiveHint: "Agents in phux can start work in this session.",
		address: "Address",
		rename: "Save address",
		howTo: "From phux:",
		problem: (why: string) => `Not receiving: ${why}`,
		ownerOnly: "Only this Pi's owner can connect a session to phux.",
		sessionOnly: "Add a phux address to a session, not to a place above it.",
		taken: (address: string) => `${address} is already used by another session.`,
	},
	de: {
		kindTitle: "phux-Adresse",
		view: "Adresse",
		tickRead: "Adresse sehen",
		tickUse: "phux-Nachrichten senden",
		tickEdit: "Adresse ändern",
		receive: "phux-Nachrichten empfangen",
		receiveHint: "Agenten in phux können in dieser Session Arbeit anstoßen.",
		address: "Adresse",
		rename: "Adresse speichern",
		howTo: "Aus phux:",
		problem: (why: string) => `Kein Empfang: ${why}`,
		ownerOnly: "Nur der Besitzer dieses Pi kann eine Session mit phux verbinden.",
		sessionOnly: "Füge eine phux-Adresse einer Session hinzu, nicht einem Ort darüber.",
		taken: (address: string) => `${address} gehört schon zu einer anderen Session.`,
	},
});
