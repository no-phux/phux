// The plugin's own data, as ambient types for `checkJs` (see scripts/typecheck.mjs). The host's
// types come from an OpenCode (Rune) checkout: `plugins/opencode.d.ts` and `plugins/types/*.d.ts`.

type PhuxStatus = "loading" | "ok" | "no_server" | "missing" | "error";

interface PhuxSettings {
    executable: string;
    socket: string;
}

interface PhuxAgent {
    terminal: string;
    session: string;
    kind: string;
    label: string;
    state: "blocked" | "working" | "done" | "idle" | "unknown";
    attention: "high" | "normal" | "low" | "none";
    /** Its title is a `phux-ask` question. */
    asking: boolean;
    title: string;
    cwd: string;
    why: string;
    /** The agent session resource that owns structured questions, when it is not the pane. */
    conversation: string;
}

interface PhuxChoice {
    label: string;
    detail: string;
    /** A provider option's id; empty for a pane question, answered by position. */
    optionId: string;
}

interface PhuxQuestion {
    key: string;
    kind: "pty" | "provider";
    /** The resource `phux agent questions` listed it for. */
    target: string;
    terminal: string;
    session: string;
    agent: string;
    id: string;
    text: string;
    /** Empty when it cannot be answered from the panel; `note` says why. */
    choices: PhuxChoice[];
    note: string;
    reference: Record<string, string> | null;
}

interface PhuxApproval {
    key: string;
    id: string;
    requester: string;
    action: string;
    subjects: string;
    secondsLeft: number;
    credential: boolean;
}

interface PhuxSnapshot {
    status: PhuxStatus;
    message: string;
    agents: PhuxAgent[];
    sessions: string[];
    panes: number;
    questions: PhuxQuestion[];
    approvals: PhuxApproval[];
}

/** What the app half provides as the `phux` contract. */
interface PhuxApi {
    snapshot: PhuxSnapshot;
    refresh: () => void;
}

interface PhuxPanelState {
    busy: Record<string, boolean>;
    sent: Record<string, boolean>;
    /** The approval whose Approve was pressed once: its id, what it releases, and until when. */
    armed: { id: string; what: string; until: number } | null;
}

interface PhuxPanelActions {
    answer: (question: PhuxQuestion, index: number) => void;
    decide: (approval: PhuxApproval, approve: boolean) => void;
    /** The first press of Approve: shows what it releases and asks to confirm. */
    arm: (approval: PhuxApproval) => void;
    cancel: () => void;
    jump: (session: string) => void;
    create: (name: string) => void;
    refresh: () => void;
}
