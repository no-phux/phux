/// What a grant of only `verb`, at Global, must decide for `frame`,
/// read from the classifier's own row.
fn expected(frame: &FrameKind, verb: Verb) -> bool {
    let rule = frame_rule(frame);
    match rule.requirement {
        Requirement::Verbs(verbs) => {
            verbs == Verbs::of(&[verb])
                && !rule.subject.requires_owner_uds()
                // Only a control selector reaches document input.
                && rule.subject != phux_protocol::kinds::Subject::ControlledDocument
        }
        Requirement::Exempt(Exemption::Liveness | Exemption::Cleanup | Exemption::SelfRead) => true,
        Requirement::Exempt(Exemption::Handshake) | Requirement::Nested | Requirement::Deny => {
            false
        }
    }
}

/// Rows no decodable client message can reach: the envelope row itself, and
/// allocations the codec does not decode.
const UNREACHABLE: [&str; 6] = [
    "`COMMAND`",
    "`SUBSCRIBE` (unallocated)",
    "`SPAWN` (unallocated)",
    "`RESIZE_TERMINAL` (unallocated)",
    "`RUN_HOOK` (unallocated)",
    "Unknown, retired, or otherwise unclassified command tag",
];
