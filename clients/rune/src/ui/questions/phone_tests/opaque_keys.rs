//! Opaque item IDs must not become Rune path syntax or a reserved role prefix.
use super::*;

fn desktop(d: &Desk, _: &mut rune::Cx<Desk>) -> El {
    let t = crate::ui::tokens_for(true, None);
    let terminal = ResourceId::local(10);
    panel(d, &terminal, &d.inbox.questions.ask(&terminal).unwrap(), &t)
}

fn fixture(second: &str, custom: bool) -> (Runtime<Desk>, Owner) {
    let mut d = crate::test_support::window();
    let mut asked = question("ask");
    asked.title = "Opaque item identities".into();
    asked.message.clear();
    asked.fields = json!({"allow_custom_input": custom});
    asked.questions = ["x", second]
        .into_iter()
        .map(|id| NativeQuestionItem {
            id: id.into(),
            question: id.into(),
            header: String::new(),
            options: ["one", "two"]
                .into_iter()
                .map(|id| NativeOption {
                    id: id.into(),
                    label: id.into(),
                    description: None,
                })
                .collect(),
            multi: false,
            recommended: None,
        })
        .collect();
    let terminal = ResourceId::local(10);
    d.inbox.questions.views.insert(
        terminal.clone(),
        (ResourceId::local(11), asking("first", asked)),
    );
    d.inbox.questions.reconcile();
    let owner = d.inbox.questions.owner(&terminal, ID).unwrap().clone();
    let mut rt =
        crate::test_support::runtime(d, desktop, (1100.0, 1200.0), rune::Env::new(true, 1.0));
    settle_animations(&mut rt);
    (rt, owner)
}

#[test]
fn provider_option_named_cancel_does_not_alias_the_internal_cancel_action() {
    let (mut rt, old) = fixture("x/items/item0", false);
    let asked = &mut rt
        .state
        .inbox
        .questions
        .views
        .get_mut(old.terminal())
        .unwrap()
        .1
        .questions[0];
    asked.kind = "permission".into();
    asked.questions.clear();
    asked.options = vec![NativeOption {
        id: "cancel".into(),
        label: "Provider option named cancel".into(),
        description: None,
    }];
    rt.state.inbox.questions.reconcile();
    let owner = rt
        .state
        .inbox
        .questions
        .owner(old.terminal(), ID)
        .unwrap()
        .clone();
    rt.update(|_, tx| tx.instant());
    settle_animations(&mut rt);
    let provider = crate::ui::element(&rt, &owner.widget(Widget::Option("cancel")));
    let internal = crate::ui::element(&rt, &owner.widget(Widget::Action("cancel")));
    assert_ne!(provider.path, internal.path);
    let elements = rt.elements();
    for (button, label) in [
        (provider, "Provider option named cancel"),
        (internal, "Cancel request"),
    ] {
        assert!(
            elements
                .iter()
                .any(|e| e.path.starts_with(&button.path) && e.text.as_deref() == Some(label))
        );
    }
}
