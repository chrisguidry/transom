//! What the app has posted, and the steps that make the desktop's
//! notifications what the inbox says now.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;

use super::answered::Answers;
use super::{Notification, ended, notification, redrawn};
use crate::exchange::{State, Urgency};
use crate::inbox::Entry;

/// What to do to make the desktop's notifications what the inbox says.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Show(Notification),
    Withdraw(String),
}

/// What a notification that was posted drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drawn {
    /// How many of an urgent message's repeats it has alerted for.
    repeats: u32,
    revision: u64,
    /// Whether it offered its choices, which another member's answer
    /// takes away without a new revision.
    replyable: Option<bool>,
}

/// What was posted, so each exchange alerts once for each revision that
/// sounds, and a notification is taken down when its exchange no longer
/// calls for one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Posted {
    /// Each exchange with a notification posted, and what it drew.
    showing: HashMap<String, Drawn>,
    /// The last revision that sounded for each exchange that calls for a
    /// notification. Only a later one that sounds posts it again, so a
    /// quiet revision never brings back a notification the person
    /// dismissed.
    sounded: HashMap<String, u64>,
    /// Each exchange whose notification this person dismissed or acted
    /// on here, which is not posted again while the read mark is on its
    /// way to the server.
    handled: HashSet<String>,
    answers: Answers,
}

impl Posted {
    /// Records that the person dismissed or acted on `exchange`'s
    /// notification, so the desktop has already taken it down.
    pub fn handled(&mut self, exchange: &str) {
        self.showing.remove(exchange);
        self.handled.insert(exchange.to_owned());
        self.answers.handled(exchange);
    }

    /// Forgets everything, as signing out does, and returns the tags
    /// still showing.
    pub fn clear(&mut self) -> Vec<String> {
        self.handled.clear();
        self.sounded.clear();
        let mut tags = self.answers.clear();
        tags.extend(self.showing.drain().map(|(tag, _)| tag));
        tags
    }

    /// Forgets what it handled and sounded of exchanges that no longer
    /// call for a notification. An answer on its way stops calling for
    /// one, and the server may still refuse it, so the revision it
    /// sounded for is kept meanwhile, and a refusal does not sound it
    /// again.
    fn forget(&mut self, entries: &[Entry], wanted: &HashMap<&str, &Entry>) {
        self.handled
            .retain(|exchange| wanted.contains_key(exchange.as_str()));
        let sending: HashSet<&str> = entries
            .iter()
            .filter(|entry| entry.sending.is_some())
            .map(|entry| entry.exchange.id.as_str())
            .collect();
        self.sounded.retain(|exchange, _| {
            wanted.contains_key(exchange.as_str()) || sending.contains(exchange.as_str())
        });
    }

    /// The steps that bring the notifications in line with `entries`, as
    /// `me` reads them at `now`. `since` is when notifying began for this
    /// session: a one-way notification last updated before it is not
    /// posted, and `first` says the list is the first since the app
    /// started, when nothing sounds.
    pub fn plan(
        &mut self,
        entries: &[Entry],
        me: &str,
        now: Timestamp,
        since: Timestamp,
        first: bool,
    ) -> Vec<Step> {
        let mut steps = self.answers.plan(entries, me, since, first);
        let wanted: HashMap<&str, &Entry> = entries
            .iter()
            .filter(|entry| shown(entry, me, now, since))
            .map(|entry| (entry.exchange.id.as_str(), entry))
            .collect();
        self.forget(entries, &wanted);
        // An ongoing exchange that ended keeps its notification, drawn
        // with the end, until it is read.
        let ending: Vec<&Entry> = entries
            .iter()
            .filter(|entry| {
                entry.exchange.ongoing
                    && entry.exchange.state == State::Ended
                    && entry.read == Some(false)
                    && self.showing.contains_key(&entry.exchange.id)
            })
            .collect();
        // The feed says a message was replaced before it sends the
        // message that replaced it. Until that one is in the list, the
        // replaced message keeps its notification, for the new message
        // to take over.
        let replacing: HashSet<&str> = entries
            .iter()
            .filter_map(|entry| entry.exchange.replaces.as_deref())
            .collect();
        let awaits_its_replacement = |entry: &Entry| {
            let exchange = &entry.exchange;
            self.showing.contains_key(&exchange.id)
                && exchange.state == State::Replaced
                && !replacing.contains(exchange.id.as_str())
        };
        let kept: HashSet<&str> = entries
            .iter()
            .filter(|entry| awaits_its_replacement(entry))
            .chain(ending.iter().copied())
            .map(|entry| entry.exchange.id.as_str())
            .collect();
        let mut gone: Vec<String> = self
            .showing
            .keys()
            .filter(|exchange| !wanted.contains_key(exchange.as_str()))
            .filter(|exchange| !kept.contains(exchange.as_str()))
            .cloned()
            .collect();
        // A message that replaces one still showing takes over its
        // notification, so the earlier one is not withdrawn first.
        let mut taken_over = HashSet::new();
        let mut posting: Vec<&&Entry> = wanted.values().collect();
        posting.sort_by_key(|entry| entry.exchange.updated());
        for entry in posting {
            let exchange = &entry.exchange;
            if self.handled.contains(&exchange.id) {
                continue;
            }
            let drawn = Drawn {
                repeats: exchange.repeats,
                revision: exchange.revision,
                replyable: exchange.replyable,
            };
            let sounded = self.sounded.get(&exchange.id).copied();
            let showing = self.showing.get(&exchange.id).copied();
            if sounded.is_none_or(|sounded| exchange.alerted > sounded) {
                let replaces = exchange
                    .replaces
                    .clone()
                    .filter(|earlier| showing.is_none() && self.showing.contains_key(earlier));
                if let Some(earlier) = &replaces {
                    taken_over.insert(earlier.clone());
                    self.showing.remove(earlier);
                }
                self.showing.insert(exchange.id.clone(), drawn);
                self.sounded.insert(exchange.id.clone(), exchange.alerted);
                // The sound follows `alerted` alone. An exchange this
                // device has no record of sounds only when its current
                // revision is the one that sounded, since notifying began.
                let unrecorded = sounded.is_none()
                    && (exchange.revision != exchange.alerted
                        || exchange.alerted_at.unwrap_or(exchange.updated()) < since);
                let alert = !first && !unrecorded && exchange.message.urgency > Urgency::Low;
                steps.push(Step::Show(notification(exchange, alert, replaces)));
                continue;
            }
            let Some(showing) = showing else { continue };
            if drawn.repeats > showing.repeats {
                steps.push(Step::Show(notification(exchange, true, None)));
            } else if drawn.revision > showing.revision || drawn.replyable != showing.replyable {
                steps.push(Step::Show(redrawn(exchange)));
            } else {
                continue;
            }
            self.showing.insert(exchange.id.clone(), drawn);
        }
        for entry in ending {
            let exchange = &entry.exchange;
            let showing = self.showing.get_mut(&exchange.id);
            if let Some(showing) = showing.filter(|showing| showing.revision < exchange.revision) {
                showing.revision = exchange.revision;
                steps.push(Step::Show(ended(exchange)));
            }
        }
        gone.retain(|exchange| !taken_over.contains(exchange));
        gone.sort();
        for exchange in gone {
            self.showing.remove(&exchange);
            steps.push(Step::Withdraw(exchange));
        }
        steps
    }
}

/// Whether `entry` calls for a notification: an exchange this person
/// received and did not send, open, unread, and before its deadline,
/// that is not `very-low`. That is every such question, and each one-way
/// notification last updated since notifying began.
fn shown(entry: &Entry, me: &str, now: Timestamp, since: Timestamp) -> bool {
    let exchange = &entry.exchange;
    exchange.from != me
        && exchange.state == State::Open
        && entry.read == Some(false)
        && entry.sending.is_none()
        && exchange.message.urgency != Urgency::VeryLow
        && exchange.expires.is_none_or(|expires| expires > now)
        && (exchange.question || exchange.updated() >= since)
}
