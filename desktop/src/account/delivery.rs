//! The account's outbox: sending what the person did here, and keeping
//! what the server said of each thing sent.

use std::time::Duration;

use tokio::task::AbortHandle;

use super::{Account, Show};
use crate::exchange::{State, describe};
use crate::inbox::{Entry, Sending};
use crate::notifications::{self, Notifier};
use crate::sync::outbox::{self, Origin, Queued, Settled, Stopped};
use crate::tray::Tray;

/// What a run of the outbox reports.
#[derive(Debug)]
pub(super) enum Delivery {
    Settled(Queued, Settled),
    /// The run ended, with everything it took settled or stopped short.
    Finished(Result<(), Stopped>),
    /// It is time to try again after a run that stopped short.
    Again,
}

/// When the outbox tries again after a run that stopped short. The feed
/// may stay connected all the while, so nothing else would say to.
#[derive(Debug, Default)]
pub(super) struct Retry {
    /// How many runs in a row stopped short.
    failures: u32,
    timer: Option<AbortHandle>,
}

impl Retry {
    pub(super) fn stalled(&self) -> bool {
        self.failures > 0
    }

    /// Starts over, as after a run that did not stop short.
    pub(super) fn reset(&mut self) {
        self.cancel();
        self.failures = 0;
    }

    /// Stops waiting, since a run starts now.
    fn cancel(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
    }
}

/// How long to wait after `failures` runs in a row stopped short: half a
/// minute, doubling each time, up to five minutes.
fn backoff(failures: u32) -> Duration {
    Duration::from_secs(30 << failures.min(4)).min(Duration::from_mins(5))
}

impl<N: Notifier, T: Tray> Account<N, T> {
    /// Starts sending the outbox, unless a run is already sending it or
    /// there is nothing to send.
    pub(super) fn deliver(&mut self) {
        let Some(running) = &self.running else { return };
        if self.delivering {
            return;
        }
        let items = self.outbox.due();
        if items.is_empty() {
            self.retry.reset();
            return;
        }
        self.delivering = true;
        self.retry.cancel();
        let (client, me) = (running.client.clone(), running.session.me.clone());
        let settled = self.settled.clone();
        tokio::spawn(async move {
            let report = settled.clone();
            let finished = outbox::deliver(&client, &me, items, move |item, outcome| {
                let _ = report.send(Delivery::Settled(item, outcome));
            })
            .await;
            let _ = settled.send(Delivery::Finished(finished));
        });
    }

    pub(super) async fn delivered(&mut self, delivery: Delivery) {
        match delivery {
            Delivery::Finished(Ok(())) => {
                self.delivering = false;
                self.retry.reset();
                // What was queued during the run goes in the next one.
                self.deliver();
            }
            Delivery::Finished(Err(stopped)) => {
                self.delivering = false;
                tracing::info!(failure = %stopped.failure, "the outbox tries again later");
                if let Some(key) = stopped.message {
                    self.outbox.tried(&key);
                }
                self.try_later();
            }
            Delivery::Again => self.deliver(),
            Delivery::Settled(item, outcome) => {
                if let (Queued::Message(message), Settled::Refused(reason)) = (&item, &outcome) {
                    self.outbox.refuse(&message.key, reason.clone());
                    return;
                }
                self.outbox.sent(&item);
                match outcome {
                    Settled::Accepted(exchange) => {
                        let mut exchange = *exchange;
                        exchange.read = exchange.read.or(Some(true));
                        self.keep_answer(exchange);
                    }
                    // The feed may have said more of it already, such as
                    // its answer.
                    Settled::Sent { key, exchange } => {
                        self.sent.insert(key, exchange.id.clone());
                        self.exchanges
                            .entry(exchange.id.clone())
                            .or_insert(*exchange);
                    }
                    Settled::Lost {
                        exchange,
                        sending,
                        origin,
                        winner,
                    } => self.lose(exchange, sending, origin, *winner).await,
                    Settled::Marked { exchange, read } => {
                        if let Some(kept) = self.exchanges.get_mut(&exchange)
                            && kept.read.is_some()
                        {
                            kept.read = Some(read);
                        }
                    }
                    Settled::Ended(exchange) => {
                        if let Some(exchange) = exchange {
                            self.keep_answer(*exchange);
                        }
                    }
                    Settled::Refused(reason) => self.show(Show::Notice(reason)),
                }
            }
        }
    }

    /// Tries again after a while, unless something else starts a run
    /// first, such as the feed connecting again.
    fn try_later(&mut self) {
        let wait = backoff(self.retry.failures);
        self.retry.failures += 1;
        let settled = self.settled.clone();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let _ = settled.send(Delivery::Again);
        });
        self.retry.timer = Some(timer.abort_handle());
    }

    /// Records that `sending`, an answer to `exchange`, came after
    /// `winner`'s, and says so in a notification when the answer was made
    /// where no window shows it.
    async fn lose(
        &mut self,
        exchange: String,
        sending: Sending,
        origin: Origin,
        winner: crate::exchange::Reply,
    ) {
        // The exchange may have left the list since the answer was made.
        let kept = self.exchanges.get_mut(&exchange);
        let Some(kept) = kept else { return };
        // A reply leaves an ongoing exchange open.
        if !kept.ongoing {
            kept.state = State::Replied;
        }
        kept.reply = Some(winner.clone());
        let said = describe::lost(kept, &sending, &winner);
        let entry = Entry {
            exchange: kept.clone(),
            read: kept.read,
            sending: None,
            lost: Some(sending.clone()),
            ending: false,
        };
        self.lost.insert(exchange, sending);
        if origin != Origin::Window && self.preferences.notifications {
            let mut notification = notifications::lost(&entry, said);
            self.picture(&mut notification).await;
            self.notifier.show(notification).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_doubles_the_wait_up_to_five_minutes() {
        let waits = [0, 1, 2, 3, 4, 40].map(|failures| backoff(failures).as_secs());
        assert_eq!(waits, [30, 60, 120, 240, 300, 300]);
    }
}
