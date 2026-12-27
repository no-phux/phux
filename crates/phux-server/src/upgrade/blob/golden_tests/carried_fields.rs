//! Every field of the types only the upgrade blob stores.

use phux_frozen::{Fields, fields};

use super::super::native::NativeOperation;
use super::super::v1::{
    AppendAccepted, AskedPayload, AskedState, Authority, Marks, NativeAppendAccepted,
    NativeAppendIdentity, NativeCapabilities, NativeCommand, NativeCommandResult, NativeOption,
    NativePublication, NativePublicationReceipt, NativeQuestion, NativeQuestionItem, NativeView,
    QuestionRef, SpawnNativeAgent, StreamAsk,
};
use super::super::*;

/// Every type but the records.
pub(super) fn carried_fields() -> Vec<Fields> {
    let mut types = server_fields();
    types.push(held_close_fields());
    types.extend(pane_fields());
    types.extend(agent_session_fields());
    types.extend(native_agent_fields());
    types.extend(native_view_fields());
    types
}

fn held_close_fields() -> Fields {
    fields!(
        "held_closes",
        HeldCloseBlob {
            session,
            resources,
            end_session,
            left_ms,
            before,
            by,
            panes_by,
            recent
        }
    )
}

fn server_fields() -> Vec<Fields> {
    vec![
        fields!(
            "",
            StateBlob {
                version,
                listener_fd,
                counters,
                sessions,
                windows,
                panes,
                agent_sessions,
                metadata,
                org,
                delegations,
                native_agents,
                documents,
                held_closes
            }
        ),
        fields!(
            "counters",
            Counters {
                next_session_wire_id,
                next_terminal_wire_id,
                next_window_wire_id,
                next_touch_timestamp,
                server_instance
            }
        ),
        fields!(
            "sessions",
            SessionBlob {
                wire_id,
                name,
                window_wire_ids,
                active_window,
                created_at_unix_nanos,
                last_touched,
                root,
                keep_empty,
                key
            }
        ),
        fields!(
            "windows",
            WindowBlob {
                wire_id,
                session_wire_id,
                pane_wire_ids,
                active_resource,
                layout,
                last_cwd
            }
        ),
        fields!(
            "metadata",
            MetadataBlob {
                group,
                pane,
                key,
                value
            }
        ),
        fields!(
            "org",
            OrgBlob {
                authority,
                sessions,
                resources,
                arrangements
            }
        ),
        fields!(
            "delegations",
            DelegationBlob {
                id,
                group,
                verbs,
                on_behalf_of,
                delegator,
                expires_at_ms,
                listener_fd,
                operations
            }
        ),
        fields!(
            "documents",
            DocumentBlob {
                wire_id,
                parent_wire_id,
                key,
                control,
                document
            }
        ),
        fields!("org.authority", Authority { id, inbox_session }),
    ]
}

fn pane_fields() -> Vec<Fields> {
    vec![
        fields!(
            "panes",
            PaneBlob {
                wire_id,
                window_wire_id,
                cols,
                rows,
                cell_px,
                cwd,
                title,
                osc_title,
                term,
                child_pid,
                master_fd,
                vt_replay_bytes,
                scrollback_bytes,
                unfinished,
                blanks_erased,
                retained_exit,
                retain_secs,
                asked,
                key,
                program_resume_token,
                agent_record
            }
        ),
        fields!("panes.agent_record", AgentRecordBlob { value, marks }),
        fields!(
            "panes.retained_exit",
            RetainedExitBlob {
                exit_status,
                signal,
                exited_at_ms,
                retained_until_ms
            }
        ),
        fields!(
            "panes.agent_record.marks",
            Marks {
                declared,
                detector_owned,
                explicit_identity,
                explicit_kind
            }
        ),
        fields!("panes.asked", AskedState { source, payload }),
        fields!(
            "panes.asked.payload",
            AskedPayload {
                id,
                question,
                suggestions,
                elapsed_seconds,
                resource
            }
        ),
    ]
}

fn agent_session_fields() -> Vec<Fields> {
    vec![
        fields!(
            "agent_sessions",
            AgentSessionBlob {
                wire_id,
                parent_wire_id,
                provider,
                native_id,
                state,
                base_seq,
                dropped,
                ended,
                records,
                native_publications,
                native_publication_high_water,
                key
            }
        ),
        fields!(
            "agent_sessions.native_publications",
            NativeAppendAccepted { identity, accepted }
        ),
        fields!(
            "agent_sessions.native_publications.identity",
            NativeAppendIdentity { id, fingerprint }
        ),
        fields!(
            "agent_sessions.native_publications.accepted",
            AppendAccepted {
                first_seq,
                last_seq,
                ts_ms,
                evidence,
                ask
            }
        ),
        fields!(
            "agent_sessions.native_publications.accepted.ask",
            StreamAsk {
                id,
                question,
                suggestions
            }
        ),
    ]
}

fn native_agent_fields() -> Vec<Fields> {
    vec![
        fields!(
            "native_agents",
            NativeBinding {
                launch,
                agent,
                parent,
                activation,
                proof,
                credential,
                host_pid,
                generation,
                view,
                closed,
                closure_committed,
                publication_committed,
                evidence_seq,
                operations,
                pending,
                answered,
                publications,
                publication_high_water
            }
        ),
        fields!(
            "native_agents.publications",
            NativePublication {
                id,
                fingerprint,
                receipt,
                view
            }
        ),
        fields!(
            "native_agents.operations.31",
            NativeOperation {
                command,
                result,
                delivered,
                submitted,
                requester
            }
        ),
        fields!(
            "native_agents.operations.31.command",
            NativeCommand {
                operation_id,
                activation,
                intent
            }
        ),
        fields!(
            "native_agents.operations.31.result",
            NativeCommandResult {
                operation_id,
                disposition,
                detail
            }
        ),
        fields!(
            "native_agents.publications.receipt",
            NativePublicationReceipt {
                publication_id,
                first_seq,
                last_seq
            }
        ),
        fields!(
            "native_agents.launch",
            SpawnNativeAgent {
                session,
                backend,
                provider,
                command,
                cwd,
                env,
                native_id,
                guardian,
                guardian_key,
                guardian_expected
            }
        ),
    ]
}

fn native_view_fields() -> Vec<Fields> {
    vec![
        fields!(
            "native_agents.view",
            NativeView {
                activation,
                backend,
                capabilities,
                connected,
                turn_id,
                provider_session_id,
                questions
            }
        ),
        fields!(
            "native_agents.view.capabilities",
            NativeCapabilities {
                prompt,
                interrupt,
                questions,
                follow_up
            }
        ),
        fields!(
            "native_agents.view.questions",
            NativeQuestion {
                id,
                kind,
                title,
                message,
                options,
                questions,
                fields
            }
        ),
        fields!(
            "native_agents.view.questions.options",
            NativeOption {
                id,
                label,
                description
            }
        ),
        fields!(
            "native_agents.view.questions.questions",
            NativeQuestionItem {
                id,
                question,
                header,
                options,
                multi,
                recommended
            }
        ),
        fields!(
            "native_agents.operations.34.command.intent.question",
            QuestionRef {
                authority,
                conversation,
                activation,
                id,
                revision
            }
        ),
    ]
}
