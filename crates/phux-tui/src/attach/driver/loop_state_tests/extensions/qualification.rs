//! The normative dialogue and its protocol assertions, separate from driving
//! native attach events and inspecting the two real clients.
use super::*;

pub(super) fn effects(b: &ResourceId, foreign: &ResourceId) -> Vec<Effect> {
    let mut effects = vec![
        pick(),
        Effect::Input {
            title: "Native input".into(),
            initial: "seed".into(),
        },
        Effect::ReadPanes,
        Effect::FocusPane {
            pane: b.to_string(),
        },
        Effect::ResizePane {
            direction: ResizeDirection::Right,
            amount: 2,
        },
    ];
    for placement in [
        PluginPanePlacement::Split,
        PluginPanePlacement::Tab,
        PluginPanePlacement::Zoomed,
        PluginPanePlacement::Overlay,
    ] {
        effects.push(Effect::OpenPane {
            pane: "board".into(),
            placement,
        });
        effects.push(Effect::ClosePane {
            handle: "$last".into(),
        });
    }
    effects.extend([
        Effect::FocusPane {
            pane: b.to_string(),
        },
        Effect::Paste {
            text: "literal-original-target".into(),
        },
        Effect::Notify {
            message: "portable notification".into(),
            error: false,
        },
        Effect::FocusPane {
            pane: foreign.to_string(),
        },
        Effect::OpenPane {
            pane: "undeclared".into(),
            placement: PluginPanePlacement::Split,
        },
        Effect::ClosePane {
            handle: "another-invocation".into(),
        },
    ]);
    effects
}

pub(super) fn assert_replies(package: &Package, a: &ResourceId) {
    let replies = package.replies();
    assert_eq!(
        replies.len(),
        19,
        "{}",
        std::fs::read_to_string(&package.log).unwrap()
    );
    assert_eq!(
        replies[0].result,
        crate::attach::plugin_session::success(EffectValue::Pick {
            id: "stable-b".into()
        })
    );
    assert_eq!(
        replies[1].result,
        crate::attach::plugin_session::success(EffectValue::Input {
            text: "seedx".into()
        })
    );
    let EffectResult::Success {
        value: EffectValue::Panes { panes, captured },
    } = &replies[2].result
    else {
        panic!("{:?}", replies[2])
    };
    assert_eq!(panes.len(), 2);
    assert_eq!(captured.as_ref().unwrap().pane, a.to_string());
    for reply in &replies[3..14] {
        assert!(
            matches!(reply.result, EffectResult::Success { .. }),
            "{reply:?}"
        );
    }
    assert!(
        matches!(replies[14].result, EffectResult::UnknownDelivery { .. }),
        "raw UDS writes have no invented receipt"
    );
    for reply in &replies[16..] {
        assert!(
            matches!(reply.result, EffectResult::Refused { .. }),
            "{reply:?}"
        );
    }
}
