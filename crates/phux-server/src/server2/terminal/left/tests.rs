use super::*;

fn cut(leaves_out: bool) -> Cut {
    Cut {
        format: named(VT),
        size: None,
        after: 7,
        leaves_out,
        body: Vec::new().into(),
    }
}

/// Its terminal is gone, so nothing more can be drawn.
#[tokio::test]
async fn a_program_that_goes_while_it_is_drawn_shows_what_it_left() {
    let gone = TerminalHandle::detached_for_test(80, 24);
    let left = Left {
        usual: cut(true),
        whole: Some(cut(false)),
        text: Kept::default(),
        screen: None,
    };
    let last = Mutex::new(Some(Arc::new(left)));
    let whole = draw_or_left(&gone, &last, 0).await;
    assert_eq!(whole, Some(cut(false)));
    let usual = draw_or_left(&gone, &last, USUAL_HISTORY).await;
    assert_eq!(usual, Some(cut(true)));
    assert_eq!(draw_or_left(&gone, &Mutex::default(), 0).await, None);
}
