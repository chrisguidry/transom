//! Messages, replies, ends, and read marks this person made here, kept in a file
//! until the server has them, so an answer clicked while the network is
//! away is never lost.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::client::{Client, Failure, Replied};

/// What a person reads when their answer reached the server after a new
/// revision of the message replaced the one they answered.
const STALE: &str = "The message changed first; answer again";
use crate::exchange::{Exchange, Reply};
use crate::inbox::Sending;
use crate::writing::Message;

/// Where a reply was made, which decides how a lost one is told: a
/// window shows it, and anything else needs a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Window,
    Notification,
    Tray,
}

/// One thing waiting to be sent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Queued {
    /// A reply, to the `revision` of an ongoing exchange that it
    /// answers, so the server refuses it once a later revision asks
    /// again.
    Reply {
        exchange: String,
        #[serde(flatten)]
        sending: Sending,
        origin: Origin,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
    },
    Read {
        exchange: String,
        read: bool,
    },
    /// An end of an ongoing exchange, made by hand.
    End {
        exchange: String,
    },
    /// A message this person wrote.
    Message(Message),
}

/// What the server made of one queued thing.
#[derive(Debug)]
pub enum Settled {
    /// The reply is the exchange's reply.
    Accepted(Box<Exchange>),
    /// Someone else replied first, with `winner`, so the reply `sending`,
    /// made at `origin`, is not the exchange's.
    Lost {
        exchange: String,
        sending: Sending,
        origin: Origin,
        winner: Box<Reply>,
    },
    /// The server has `exchange` as read or unread now.
    Marked { exchange: String, read: bool },
    /// The exchange ended, as the server now has it, or had already
    /// ended when the server took the end.
    Ended(Option<Box<Exchange>>),
    /// The message with this key is an exchange now.
    Sent {
        key: String,
        exchange: Box<Exchange>,
    },
    /// The server refused it in a way it would refuse again, such as a
    /// reply to an exchange that expired.
    Refused(String),
}

/// The queue, and the file that holds it. Every change is written before
/// it returns.
#[derive(Debug)]
pub struct Outbox {
    path: PathBuf,
    queued: Vec<Queued>,
}

impl Outbox {
    /// The outbox kept at `path`, with whatever it held when the app last
    /// stopped. A file that cannot be read is an empty outbox, and an item
    /// that cannot is left out.
    pub fn open(path: &Path) -> Self {
        let items: Vec<serde_json::Value> = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let queued = items
            .into_iter()
            .filter_map(|item| serde_json::from_value(item).ok())
            .collect();
        Self {
            path: path.to_owned(),
            queued,
        }
    }

    pub fn queued(&self) -> &[Queued] {
        &self.queued
    }

    /// What to send: everything but the messages the server refused.
    pub fn due(&self) -> Vec<Queued> {
        let refused = |queued: &&Queued| matches!(queued, Queued::Message(message) if message.refused.is_some());
        self.queued
            .iter()
            .filter(|queued| !refused(queued))
            .cloned()
            .collect()
    }

    /// The messages that are not sent, in the order they were written.
    pub fn messages(&self) -> impl Iterator<Item = &Message> {
        self.queued.iter().filter_map(|queued| match queued {
            Queued::Message(message) => Some(message),
            _ => None,
        })
    }

    /// Keeps the message with `key` for the person to change or drop,
    /// since the server refused it for `reason`.
    pub fn refuse(&mut self, key: &str, reason: String) {
        self.change(key, |message| message.refused = Some(reason));
    }

    /// Records that a try to send the message with `key` failed.
    pub fn tried(&mut self, key: &str) {
        self.change(key, |message| message.tried = true);
    }

    /// Keeps `message` in place of the one with its key.
    pub fn rewrite(&mut self, message: Message) {
        let key = message.key.clone();
        self.change(&key, |kept| *kept = message);
    }

    /// Makes `change` to the message with `key`, if it is still here.
    fn change(&mut self, key: &str, change: impl FnOnce(&mut Message)) {
        let message = self.queued.iter_mut().find_map(|queued| match queued {
            Queued::Message(message) if message.key == key => Some(message),
            _ => None,
        });
        if let Some(message) = message {
            change(message);
            self.save();
        }
    }

    /// Drops the message with `key`.
    pub fn drop_message(&mut self, key: &str) {
        self.queued
            .retain(|queued| !matches!(queued, Queued::Message(message) if message.key == key));
        self.save();
    }

    /// The reply queued for `exchange`, if there is one.
    pub fn reply_to(&self, exchange: &str) -> Option<&Sending> {
        self.queued.iter().find_map(|queued| match queued {
            Queued::Reply {
                exchange: id,
                sending,
                ..
            } if id == exchange => Some(sending),
            _ => None,
        })
    }

    /// Whether an end of `exchange` waits to be sent.
    pub fn ending(&self, exchange: &str) -> bool {
        self.queued
            .iter()
            .any(|queued| matches!(queued, Queued::End { exchange: id } if id == exchange))
    }

    /// The read state queued for `exchange`, if there is one: what this
    /// person last decided, which wins over what the server last said.
    pub fn marked(&self, exchange: &str) -> Option<bool> {
        self.queued.iter().rev().find_map(|queued| match queued {
            Queued::Read { exchange: id, read } if id == exchange => Some(*read),
            _ => None,
        })
    }

    /// Queues `item`. A read mark replaces an earlier one for the same
    /// exchange, and a second reply to one exchange is dropped, since the
    /// first answer wins, as is a second end.
    pub fn put(&mut self, item: Queued) {
        match &item {
            Queued::Read { exchange, .. } => self.queued.retain(
                |queued| !matches!(queued, Queued::Read { exchange: id, .. } if id == exchange),
            ),
            Queued::Reply { exchange, .. } => {
                if self.reply_to(exchange).is_some() {
                    return;
                }
            }
            Queued::End { exchange } => {
                if self.ending(exchange) {
                    return;
                }
            }
            Queued::Message(_) => {}
        }
        self.queued.push(item);
        self.save();
    }

    /// Takes `item` off the queue, once the server has settled it. A
    /// message goes by its key, since the queue's may say by now that it
    /// was tried.
    pub fn sent(&mut self, item: &Queued) {
        if let Queued::Message(message) = item {
            self.drop_message(&message.key);
            return;
        }
        self.queued.retain(|queued| queued != item);
        self.save();
    }

    /// Empties the queue, as signing out does.
    pub fn clear(&mut self) {
        self.queued.clear();
        self.save();
    }

    fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let bytes = serde_json::to_vec_pretty(&self.queued).expect("the queue is plain data");
        // Written beside the file and moved over it, so a crash part way
        // leaves the old queue instead of half of the new one.
        let partial = self.path.with_extension("partial");
        if let Err(error) =
            std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, &self.path))
        {
            tracing::error!(%error, "the outbox could not be saved");
        }
    }
}

/// A run of the outbox that stopped short, at a failure to try again
/// after.
#[derive(Debug)]
pub struct Stopped {
    pub failure: Failure,
    /// The key of the message that the failed try was of, if it was of
    /// one.
    pub message: Option<String>,
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            message: None,
        }
    }
}

/// Sends `items` as `me`, in order, and reports each the server settled.
/// It stops at the first one that has to be sent again later, because the
/// server could not be reached or failed for now, and returns that
/// failure. It stops the same way when the session ended, settling
/// nothing more, so the account counts what was left when it drops the
/// queue. Every exchange marked read goes in one request.
pub async fn deliver(
    client: &Client,
    me: &str,
    items: Vec<Queued>,
    mut settled: impl FnMut(Queued, Settled),
) -> Result<(), Stopped> {
    let mut reads = Vec::new();
    let mut rest = Vec::new();
    for item in items {
        match item {
            Queued::Read {
                exchange,
                read: true,
            } => reads.push(exchange),
            item => rest.push(item),
        }
    }
    for item in rest {
        let outcome = match &item {
            Queued::Reply {
                exchange,
                sending,
                origin,
                revision,
            } => client
                .reply(exchange, sending, *revision)
                .await
                .map(|replied| match replied {
                    Replied::Accepted(exchange) => Settled::Accepted(exchange),
                    Replied::Lost(winner) => Settled::Lost {
                        exchange: exchange.clone(),
                        sending: sending.clone(),
                        origin: *origin,
                        winner,
                    },
                    Replied::Stale => Settled::Refused(STALE.to_owned()),
                }),
            Queued::Read { exchange, read } => {
                let marked = Settled::Marked {
                    exchange: exchange.clone(),
                    read: *read,
                };
                client.mark(exchange, me, *read).await.map(|()| marked)
            }
            Queued::End { exchange } => client.end(exchange).await.map(Settled::Ended),
            Queued::Message(message) => client.write(message).await.map(|exchange| Settled::Sent {
                key: message.key.clone(),
                exchange,
            }),
        };
        match outcome {
            Ok(outcome) => settled(item, outcome),
            Err(failure) if failure.later() => {
                let message = match item {
                    Queued::Message(message) => Some(message.key),
                    _ => None,
                };
                return Err(Stopped { failure, message });
            }
            Err(failure) => {
                let reason = match (&item, failure) {
                    // The message's own page says that it was refused.
                    (Queued::Message(_), Failure::Refused { reason, .. }) => reason,
                    (_, failure) => failure.to_string(),
                };
                settled(item, Settled::Refused(reason));
            }
        }
    }
    if !reads.is_empty() {
        let marked = match client.mark_read(me, &reads).await {
            Err(failure) if failure.later() => return Err(failure.into()),
            marked => marked,
        };
        for exchange in reads {
            let item = Queued::Read {
                exchange: exchange.clone(),
                read: true,
            };
            let outcome = match &marked {
                Ok(()) => Settled::Marked {
                    exchange,
                    read: true,
                },
                Err(failure) => Settled::Refused(failure.to_string()),
            };
            settled(item, outcome);
        }
    }
    Ok(())
}

impl Failure {
    /// Whether the outbox stops at this failure and leaves the item
    /// queued, in place of settling it as refused.
    fn later(&self) -> bool {
        self.transient() || matches!(self, Self::SignedOut { .. })
    }
}

#[cfg(test)]
mod tests;
