//! The notifications of answers: what this person asked, answered by
//! someone else, until they read it. Each reply is posted once, and an
//! ongoing question's next one takes the place of the last.

use std::collections::HashMap;

use jiff::Timestamp;

use super::{Notification, Step};
use crate::exchange::{Exchange, Reply, Urgency, describe};
use crate::inbox::Entry;

/// Each unread answer, by its exchange: when it was made, and whether its
/// notification still shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Answers(HashMap<String, (Timestamp, bool)>);

impl Answers {
    /// Records that the person dismissed or acted on the notification of
    /// `exchange`'s answer.
    pub(super) fn handled(&mut self, exchange: &str) {
        if let Some((_, showing)) = self.0.get_mut(exchange) {
            *showing = false;
        }
    }

    /// Forgets everything, and returns the tags still showing.
    pub(super) fn clear(&mut self) -> Vec<String> {
        let showing = self.0.drain().filter(|(_, (_, showing))| *showing);
        showing.map(|(tag, _)| tag).collect()
    }

    /// The steps that bring the notifications in line with `entries`, as
    /// `me` reads them. An answer made before `since`, when notifying
    /// began, is not posted, and `quiet` posts them without a sound.
    pub(super) fn plan(
        &mut self,
        entries: &[Entry],
        me: &str,
        since: Timestamp,
        quiet: bool,
    ) -> Vec<Step> {
        let unread: HashMap<&str, (&Exchange, &Reply)> = entries
            .iter()
            .filter(|entry| entry.exchange.message.urgency != Urgency::VeryLow)
            .filter_map(|entry| {
                let answer = entry.unread_answer(me)?;
                Some((entry.exchange.id.as_str(), (&entry.exchange, answer)))
            })
            .collect();
        let mut steps = Vec::new();
        self.0.retain(|id, (_, showing)| {
            let kept = unread.contains_key(id.as_str());
            if *showing && !kept {
                steps.push(Step::Withdraw(id.clone()));
            }
            kept
        });
        let mut answers: Vec<_> = unread.into_values().collect();
        answers.sort_by_key(|(_, answer)| answer.at);
        for (exchange, answer) in answers {
            let posted = self.0.get(&exchange.id).map(|(at, _)| *at);
            if posted == Some(answer.at) {
                continue;
            }
            let shows = answer.at >= since;
            self.0.insert(exchange.id.clone(), (answer.at, shows));
            if shows {
                steps.push(Step::Show(replied(exchange, answer, !quiet)));
            }
        }
        steps
    }
}

/// The notification that says `answer` came to `exchange`: who answered
/// and what, over what the message was called.
fn replied(exchange: &Exchange, answer: &Reply, alert: bool) -> Notification {
    Notification {
        tag: exchange.id.clone(),
        title: format!("{} replied", answer.replier()),
        summary: describe::said_in_short(exchange, answer),
        body: describe::title(exchange),
        urgency: Urgency::Normal,
        alert,
        redraw: false,
        buttons: Vec::new(),
        picture: answer.by_picture.clone(),
        icon: None,
        replaces: None,
    }
}

#[cfg(test)]
mod tests;
