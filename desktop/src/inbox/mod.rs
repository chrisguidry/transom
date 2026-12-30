//! The inbox as this device has it: the server's last description of
//! each exchange, with what the outbox holds for it applied on top, sorted
//! into the sections the web's inbox shows.

mod ongoing;
pub mod screen;

use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

pub use ongoing::{Ongoing, Row};

use crate::account::Snapshot;
use crate::exchange::{Choice, Exchange, Reply, State, TRANSOM};
use crate::writing::Message;

/// How many rows Earlier shows before the rest are Older.
const EARLIER_ROWS: usize = 50;

/// A reply this device made and the server has not taken yet, or took
/// too late.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Sending {
    pub choice: Option<String>,
    pub text: Option<String>,
}

/// One exchange in the inbox. `read` is `None` when this person is not
/// one of its recipients, and sent it and has no answer. `sending` is a reply the outbox holds, which
/// the exchange shows in place of its own until the server settles it.
/// `lost` is a reply of this device's that came after someone else's.
/// `ending` says the outbox holds an end of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub exchange: Exchange,
    pub read: Option<bool>,
    pub sending: Option<Sending>,
    pub lost: Option<Sending>,
    pub ending: bool,
}

impl Entry {
    /// The answer to what `me` asked, by someone else, while `me` has not
    /// read it.
    pub fn unread_answer(&self, me: &str) -> Option<&Reply> {
        let reply = self.exchange.reply.as_ref()?;
        let unread = self.exchange.from == me && self.read == Some(false) && reply.by != me;
        unread.then_some(reply)
    }

    /// The unread answer that this entry's row is of, in place of its
    /// message. An ongoing exchange's row stays the situation's.
    pub fn news(&self, me: &str) -> Option<&Reply> {
        self.unread_answer(me).filter(|_| !self.exchange.ongoing)
    }

    /// The time the row says, and the inbox sorts by: when its news came,
    /// or when its exchange was last updated.
    pub fn changed(&self, me: &str) -> Timestamp {
        self.news(me)
            .map_or(self.exchange.updated(), |answer| answer.at)
    }

    /// Whether this waits on `me`: the server says so, and `me` has not
    /// answered from this device. A server that does not say decides by
    /// the rule it used before it did: an open question someone else
    /// asked, which asks for an answer. A question with choices and
    /// links, and no prompt, is an alert whose choices are actions, such
    /// as Silence beside a dashboard: nothing breaks if no one takes them.
    pub fn waits_on(&self, me: &str) -> bool {
        let exchange = &self.exchange;
        let waiting = exchange.waiting.unwrap_or_else(|| {
            exchange.question
                && exchange.from != me
                && (exchange.message.prompt.is_some() || exchange.message.links.is_empty())
        });
        waiting && exchange.state == State::Open && self.sending.is_none()
    }

    /// The choices `me` may answer with from a row, without opening the
    /// exchange: those of a question `me` may reply to, three at most,
    /// when no prompt asks for text.
    pub fn row_choices(&self, me: &str) -> &[Choice] {
        let message = &self.exchange.message;
        if self.can_reply(me) && message.prompt.is_none() && message.choices.len() <= 3 {
            &message.choices
        } else {
            &[]
        }
    }

    /// Whether `me` may reply now: the server says `me` may, or, from a
    /// server that does not say, `me` is a recipient. Either way, not to
    /// what `me` sent, and only once from this device. The state is
    /// checked here too, because the app marks an exchange answered
    /// before the server's next word on it arrives.
    pub fn can_reply(&self, me: &str) -> bool {
        let exchange = &self.exchange;
        exchange.replyable.unwrap_or(self.read.is_some())
            && exchange.state == State::Open
            && exchange.from != me
            && self.sending.is_none()
    }

    /// Whether `me` may end the situation for everyone it went to: its
    /// sender or one of its recipients, while it goes on and no end of
    /// it waits to be sent.
    pub fn can_end(&self, me: &str) -> bool {
        let party = self.exchange.from == me || self.read.is_some();
        party && self.exchange.going_on() && !self.ending
    }

    /// Whether `me` may withdraw the message: its sender, while it is
    /// open or held.
    pub fn can_withdraw(&self, me: &str) -> bool {
        self.exchange.from == me && matches!(self.exchange.state, State::Open | State::Pending)
    }
}

/// One row of the inbox: the newest of `entries`, which repeat one alert
/// under one key. `episodes` counts the ongoing situations under its key
/// that started today, for the row to say how many.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    pub episodes: usize,
}

impl Listing {
    /// A row of `entry` alone.
    pub fn of(entry: Entry) -> Self {
        Self {
            entries: vec![entry],
            episodes: 0,
        }
    }

    pub fn entry(&self) -> &Entry {
        &self.entries[0]
    }

    pub fn ids(&self) -> Vec<String> {
        self.entries
            .iter()
            .map(|entry| entry.exchange.id.clone())
            .collect()
    }
}

/// `me`'s inbox, sorted as the web's inbox sorts it. `waiting` holds the
/// questions that wait on this person, `ongoing` the situations going on
/// now that do not, `unread` the rest of what they have not read, and
/// `earlier` everything else from the last week, 50 rows at most, with
/// `older` past that. Each is newest first, by when its exchange was
/// last updated or an unread answer came to it. An ongoing exchange that ended is in `earlier`, read or
/// not.
///
/// The sections leave out each exchange that a later one with the same
/// key replaced, so a firing alert and its resolution are one row, and
/// each request from `@transom` that was answered or has an answer
/// queued, since its outcome is the sender's own message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbox {
    pub waiting: Vec<Entry>,
    pub ongoing: Ongoing,
    pub unread: Vec<Listing>,
    pub earlier: Vec<Listing>,
    pub older: Vec<Listing>,
    /// What Mark all read marks: each exchange in `unread`, each ended
    /// one this person never read, and each replaced one this person
    /// never read, which the inbox no longer lists.
    pub markable: Vec<String>,
}

impl Inbox {
    /// The sections of `entries` for `me`, a handle with its `@`, at
    /// `now`, by the days of the computer's time zone.
    pub fn of(me: &str, entries: &[Entry], now: Timestamp) -> Self {
        Self::at(me, entries, now, &TimeZone::system())
    }

    /// The sections of `entries` for `me` at `now`, by the days of
    /// `zone`.
    pub fn at(me: &str, entries: &[Entry], now: Timestamp, zone: &TimeZone) -> Self {
        let mut entries: Vec<&Entry> = entries.iter().collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.changed(me)));
        let replaced: HashSet<&str> = entries
            .iter()
            .filter_map(|entry| entry.exchange.replaces.as_deref())
            .collect();
        let is_replaced = |entry: &Entry| {
            entry.exchange.state == State::Replaced || replaced.contains(entry.exchange.id.as_str())
        };
        let is_hidden = |entry: &Entry| {
            is_replaced(entry)
                || (entry.exchange.from == TRANSOM
                    && (entry.exchange.state != State::Open || entry.sending.is_some()))
        };
        let listed: Vec<&Entry> = entries
            .iter()
            .copied()
            .filter(|entry| !is_hidden(entry))
            .collect();
        let today = Episodes::of(&listed, now, zone);
        let waiting: Vec<Entry> = listed
            .iter()
            .filter(|entry| entry.waits_on(me))
            .map(|entry| (*entry).clone())
            .collect();
        let going_on = |entry: &Entry| !entry.waits_on(me) && entry.exchange.going_on();
        let ongoing = Ongoing::of(
            listed
                .iter()
                .filter(|entry| going_on(entry))
                .map(|entry| today.listing(entry)),
        );
        let ended = |entry: &Entry| entry.exchange.ongoing && !entry.exchange.going_on();
        let rest = |unread: bool| {
            let rows = collapse(
                me,
                listed.iter().filter(|entry| {
                    !entry.waits_on(me)
                        && !going_on(entry)
                        && (entry.read == Some(false) && !ended(entry)) == unread
                }),
            );
            rows.into_iter()
                .map(|row| today.count(row))
                .collect::<Vec<_>>()
        };
        let unread = rest(true);
        let mut earlier = rest(false);
        let week_ago = now - SignedDuration::from_hours(7 * 24);
        let shown = earlier
            .iter()
            .take(EARLIER_ROWS)
            .take_while(|listing| listing.entry().exchange.updated() >= week_ago)
            .count();
        let older = earlier.split_off(shown);
        let never_read =
            |entry: &&&Entry| entry.read == Some(false) && (is_replaced(entry) || ended(entry));
        let markable = unread
            .iter()
            .flat_map(Listing::ids)
            .chain(
                entries
                    .iter()
                    .filter(never_read)
                    .map(|entry| entry.exchange.id.clone()),
            )
            .collect();
        Self {
            waiting,
            ongoing,
            unread,
            earlier,
            older,
            markable,
        }
    }

    /// Whether there is nothing in the inbox at all.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
            && self.ongoing.count == 0
            && self.unread.is_empty()
            && self.earlier.is_empty()
            && self.older.is_empty()
    }

    /// What the inbox says when nothing waits and nothing is unread, an
    /// ongoing situation's update included: `You're all caught up.`, and
    /// how many things still go on.
    pub fn caught_up(&self) -> Option<String> {
        let unread = !self.unread.is_empty() || !self.ongoing.markable.is_empty();
        if !self.waiting.is_empty() || unread || self.is_empty() {
            return None;
        }
        Some(match self.ongoing.count {
            0 => "You're all caught up.".to_owned(),
            1 => "You're all caught up. 1 thing is still going on.".to_owned(),
            count => format!("You're all caught up. {count} things are still going on."),
        })
    }
}

/// The ongoing situations of each key that started today, by the days
/// of a time zone, for a row to say how many times its key has started.
struct Episodes<'a> {
    today: HashMap<(&'a str, &'a str, &'a str), usize>,
    date: jiff::civil::Date,
    zone: &'a TimeZone,
}

impl<'a> Episodes<'a> {
    fn of(listed: &[&'a Entry], now: Timestamp, zone: &'a TimeZone) -> Self {
        let mut episodes = Self {
            today: HashMap::new(),
            date: now.to_zoned_datetime(zone.clone()).date(),
            zone,
        };
        for entry in listed {
            if let Some(key) = episodes.key(entry) {
                *episodes.today.entry(key).or_default() += 1;
            }
        }
        episodes
    }

    /// The key `entry` counts under, if it is an ongoing situation that
    /// started today.
    fn key(&self, entry: &'a Entry) -> Option<(&'a str, &'a str, &'a str)> {
        let exchange = &entry.exchange;
        let key = exchange.message.key.as_deref()?;
        let started = exchange
            .started()
            .to_zoned_datetime(self.zone.clone())
            .date();
        (exchange.ongoing && started == self.date).then_some((
            exchange.from.as_str(),
            exchange.to.as_str(),
            key,
        ))
    }

    /// A row of an open situation, with every episode of its key today.
    fn listing(&self, entry: &'a Entry) -> Listing {
        Listing {
            episodes: self.key(entry).map_or(0, |key| self.today[&key]),
            ..Listing::of(entry.clone())
        }
    }

    /// `row` with the episodes among its own entries that started today.
    fn count(&self, row: Listing) -> Listing {
        Listing {
            episodes: row
                .entries
                .iter()
                .filter(|entry| self.key(entry).is_some())
                .count(),
            ..row
        }
    }
}

/// What the inbox's page draws from. The page draws again only when
/// this differs from what it last drew, so a snapshot that changes
/// nothing it shows draws nothing.
#[derive(Debug, PartialEq)]
pub struct Drawn {
    pub me: String,
    pub inbox: Inbox,
    /// The messages written here that are not sent.
    pub unsent: Vec<Message>,
    pub loaded: bool,
    pub connected: bool,
    /// The minute it was drawn in, since each row says how long ago its
    /// exchange arrived.
    minute: i64,
}

impl Drawn {
    /// What the page draws of `snapshot` for `me` at `now`.
    pub fn of(me: &str, snapshot: &Snapshot, now: Timestamp) -> Self {
        Self {
            me: me.to_owned(),
            inbox: Inbox::of(me, &snapshot.entries, now),
            unsent: snapshot.unsent.clone(),
            loaded: snapshot.loaded,
            connected: snapshot.connected,
            minute: now.as_second() / 60,
        }
    }
}

/// `entries` as rows, the exchanges one sender sent one recipient with
/// the same key as one, in the order their newest arrived. An answer that
/// `me` has not read has a row of its own, since each says something else.
fn collapse<'a>(me: &str, entries: impl Iterator<Item = &'a &'a Entry>) -> Vec<Listing> {
    let mut rows: Vec<Listing> = Vec::new();
    let mut keyed: HashMap<(String, String, String), usize> = HashMap::new();
    for entry in entries {
        let exchange = &entry.exchange;
        let key = exchange.message.key.clone();
        let Some(key) = key.filter(|_| entry.news(me).is_none()) else {
            rows.push(Listing::of((*entry).clone()));
            continue;
        };
        let key = (exchange.from.clone(), exchange.to.clone(), key);
        if let Some(&row) = keyed.get(&key) {
            rows[row].entries.push((*entry).clone());
        } else {
            keyed.insert(key, rows.len());
            rows.push(Listing::of((*entry).clone()));
        }
    }
    rows
}

#[cfg(test)]
impl Entry {
    /// `exchange` with nothing of this device's own over it.
    pub(crate) fn of(exchange: Exchange) -> Self {
        Self {
            read: exchange.read,
            exchange,
            sending: None,
            lost: None,
            ending: false,
        }
    }
}

#[cfg(test)]
mod tests;
