// A session's phux address in its settings: whether it receives, the address, and the command that writes to it.

import { Button, Stack } from "@earendil-works/elanor-react";
import { defineFacet, Translations } from "@earendil-works/pi-roam/v1";
import {
	ErrorLine,
	ForumIcon,
	InputRow,
	RowList,
	RowNote,
	SwitchRow,
	TextRow,
	type ThingSettingsProps,
	thingPage,
	useAction,
	useMessages,
	ValueRow,
} from "@earendil-works/pi-roam/v1/web";
import { useState } from "react";
import { AddressKind, DEFAULT_THREAD } from "./contract.ts";
import { messages } from "./messages.ts";

const READ = ["mailbox"] as const;

export default defineFacet((_host, self) => {
	thingPage(self, AddressKind, {
		title: messages.message("kindTitle"),
		icon: ForumIcon,
		views: [],
		configuration: true,
		settings: { component: AddressSettings, read: READ },
	});
	self.contribute(Translations, messages.translations);
});

export function AddressSettings({ held, readOnly }: ThingSettingsProps<typeof AddressKind, typeof READ>) {
	const { address, on, problem } = held.data.mailbox;
	const edit = readOnly ? undefined : held.can.edit;
	const action = useAction(held);
	const { t } = useMessages(messages);
	const [draft, setDraft] = useState<string>();
	const save = async () => {
		if (edit === undefined || draft === undefined || draft === address) return setDraft(undefined);
		const result = await action.run((ctx) => edit.rename({ address: draft.trim() }, ctx));
		if (result?.kind === "done") setDraft(undefined);
	};
	return (
		<Stack gap="small">
			<RowList data={{ "data-phux-address": address }}>
				<SwitchRow
					checked={on}
					data={{ "data-phux-on": String(on) }}
					description={t("receiveHint")}
					disabled={action.pending}
					label={t("receive")}
					{...(edit === undefined
						? {}
						: { onChange: (next) => void action.run((ctx) => edit.setOn({ on: next }, ctx)) })}
				/>
				{edit === undefined ? (
					<ValueRow label={t("address")} value={address} />
				) : (
					<InputRow
						label={t("address")}
						onChange={setDraft}
						onSubmit={() => void save()}
						value={draft ?? address}
					/>
				)}
			</RowList>
			{draft !== undefined && draft !== address && (
				<Button onClick={() => void save()} pending={action.pending}>
					{t("rename")}
				</Button>
			)}
			{on && problem !== "" && <RowNote data={{ "data-phux-problem": "" }}>{t("problem", problem)}</RowNote>}
			{on && (
				<>
					<RowNote>{t("howTo")}</RowNote>
					<RowList>
						<TextRow empty="" text={`phux mail send ${address} -t ${DEFAULT_THREAD} -m "…"`} whole />
					</RowList>
				</>
			)}
			<ErrorLine text={action.error} />
		</Stack>
	);
}
