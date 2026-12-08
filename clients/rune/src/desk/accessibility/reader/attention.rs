//! Attention, said: what the alerts say, in one sentence for a screen
//! reader. A question, a failure or a held action interrupts what the
//! reader is saying; a finished turn waits for it.

use rune::LiveRegion;

use crate::alerts::Alert;

/// The most alerts said by name in one announcement; the rest are counted.
const NAMED: usize = 3;

/// One alert as words: who and the state's word (`claude needs you`), then
/// what it asks when it says more (`: Allow edit to main.rs?`).
fn words(alert: &Alert) -> String {
    let body = alert.body.trim();
    if body.is_empty() || alert.title.contains(body) {
        alert.title.clone()
    } else {
        format!("{}: {body}", alert.title)
    }
}

/// `alerts` as one announcement and how loudly to make it; `None` when
/// there is nothing to say.
pub(super) fn sentence<'a>(
    alerts: impl IntoIterator<Item = &'a Alert>,
) -> Option<(String, LiveRegion)> {
    let alerts: Vec<&Alert> = alerts.into_iter().collect();
    if alerts.is_empty() {
        return None;
    }
    let mut said: Vec<String> = alerts.iter().take(NAMED).map(|a| words(a)).collect();
    let more = alerts.len().saturating_sub(NAMED);
    if more > 0 {
        said.push(format!("and {more} more"));
    }
    let how = if alerts.iter().any(|a| a.urgent) {
        LiveRegion::Assertive
    } else {
        LiveRegion::Polite
    };
    Some((said.join(". "), how))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::Target;

    fn alert(title: &str, body: &str, urgent: bool) -> Alert {
        Alert {
            id: title.to_owned(),
            title: title.to_owned(),
            body: body.to_owned(),
            target: Target::Inbox,
            status: None,
            actions: crate::alerts::Actions::None,
            urgent,
        }
    }

    #[test]
    fn a_question_interrupts_with_what_it_asks() {
        let ask = alert("claude needs you", "Allow edit to main.rs?", true);
        let (words, how) = sentence([&ask]).expect("said");
        assert_eq!(words, "claude needs you: Allow edit to main.rs?");
        assert_eq!(how, LiveRegion::Assertive);
    }

    #[test]
    fn a_finished_turn_waits_and_past_three_they_are_counted() {
        let done: Vec<Alert> = (0..5)
            .map(|n| alert(&format!("agent {n} done"), "", false))
            .collect();
        let (words, how) = sentence(&done).expect("said");
        assert_eq!(how, LiveRegion::Polite);
        assert_eq!(
            words,
            "agent 0 done. agent 1 done. agent 2 done. and 2 more"
        );
        assert!(sentence(std::iter::empty()).is_none());
    }
}
