//! The outbox: the announcements of ongoing exchanges, which the script
//! that changes an exchange queues in the same step, and a queue worker
//! sends. The worker builds every push and webhook from the exchange as
//! stored, so a replica that lost a race never announces content that did
//! not apply, and a server that stops after a change leaves its
//! announcement for any server's next pass.
//!
//! `announcements` is a queue (`queue.rs`) of `{id}:{revision}:{kind}`,
//! each with the `actor` whose own webhook hears nothing of it. The kinds
//! are `start`, `quiet` and `sounding` for updates, `end`, `reply`, `held`
//! for a start that waits for consent, `unanswered` for an update or a
//! lapse that cleared a reply its sender had not read, and `replaced` for an exchange that
//! is not ongoing which a start replaced.

use std::time::Duration;

use super::super::records::{self, Exchange, Found, State};
use crate::app::{App, Failure};
use crate::identities::records as identities;
use crate::push::Revision;
use crate::queue::Queue;

/// The announcements waiting to be sent. Sending one queues pushes and
/// webhooks, which a minute's lease leaves plenty of room for.
const ANNOUNCEMENTS: Queue = Queue::new("announcements", "announcement", Duration::from_secs(60));

/// Queues the announcement of `exchange`'s current revision as `kind`, by
/// `actor`, at `now`, in `pipe`, and returns its id.
pub(crate) fn enqueue(
    pipe: &mut redis::Pipeline,
    app: &App,
    exchange: &Exchange,
    kind: &str,
    actor: &str,
    now: i64,
) -> String {
    let item = format!("{}:{}:{kind}", exchange.id, exchange.revision());
    ANNOUNCEMENTS.add(pipe, &app.store, &item, &[("actor", actor)], now);
    item
}

/// Sends `items` now, rather than at the next pass, so an announcement
/// reaches devices and webhooks as soon as the change that queued it.
pub(crate) async fn send(app: &App, items: &[String]) -> Result<(), Failure> {
    for item in items {
        attempt(app, item, records::now()).await?;
    }
    Ok(())
}

/// Sends every announcement due by `now`, and returns how many it sent.
/// Servers sharing a Redis can all run this: each claims an announcement
/// before it sends it.
pub(crate) async fn send_due(app: &App, now: i64) -> Result<usize, Failure> {
    let mut sent = 0;
    for item in ANNOUNCEMENTS.due(&app.store, now).await? {
        if attempt(app, &item, now).await? {
            sent += 1;
        }
    }
    Ok(sent)
}

/// Sends announcement `item`, if this server claims it, and returns
/// whether it did.
async fn attempt(app: &App, item: &str, now: i64) -> Result<bool, Failure> {
    let store = &app.store;
    if !ANNOUNCEMENTS.claim(app, item, now).await? {
        return Ok(false);
    }
    let actor = ANNOUNCEMENTS
        .fields(store, item)
        .await?
        .remove("actor")
        .unwrap_or_default();
    let mut parts = item.rsplitn(3, ':');
    let (kind, revision, id) = (
        parts.next().unwrap_or_default(),
        parts
            .next()
            .and_then(|revision| revision.parse::<u64>().ok()),
        parts.next().unwrap_or_default(),
    );
    let mut pipe = redis::pipe();
    pipe.atomic();
    if let Found::Exchange(exchange) = records::load(store, id).await? {
        // A later revision's own announcement redraws what this one
        // would, so an update that lost the race to it sends nothing. A
        // sounding update still sends its arrival: the later revision may
        // be quiet, and would not ring. Once the exchange has ended, an
        // arrival would show it as open again after the end's own push
        // closed it, and a consent request would ask about an exchange
        // that no longer needs consent, so neither is sent; the end's
        // announcement tells everyone what they need.
        let outdated = match kind {
            "quiet" => revision.is_some_and(|at| at < exchange.revision()),
            "start" | "sounding" | "held" => exchange.state.is_final(),
            _ => false,
        };
        if !outdated {
            announce(app, &exchange, kind, &actor, &mut pipe).await?;
        }
    }
    ANNOUNCEMENTS.finishing(&mut pipe, store, item);
    let mut connection = store.connection().await?;
    pipe.query_async::<()>(&mut connection).await?;
    Ok(true)
}

/// Queues the pushes and webhooks of one announcement, in `pipe`.
async fn announce(
    app: &App,
    exchange: &Exchange,
    kind: &str,
    actor: &str,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    let now = records::now();
    // An exchange held for consent, or that ended while held, never
    // reached its recipients, so only its sender hears of it.
    let held = exchange.state == State::Pending
        || exchange
            .lasting
            .as_ref()
            .is_some_and(|lasting| lasting.held);
    let audience = if held {
        Vec::new()
    } else {
        audience(app, exchange, actor).await?
    };
    let (revision, event, to) = match kind {
        "start" => (Revision::Sounding, "received", audience),
        "sounding" => (Revision::Sounding, "updated", audience),
        "quiet" => (Revision::Quiet, "updated", audience),
        "end" => {
            let mut to = audience;
            if exchange.sender != actor {
                to.insert(0, exchange.sender.clone());
            }
            (Revision::Ended, "ended", to)
        }
        "reply" => {
            crate::push::replied(app, exchange, pipe).await?;
            let sender = (exchange.sender != actor).then(|| exchange.sender.clone());
            (Revision::Quiet, "replied", sender.into_iter().collect())
        }
        "unanswered" => return crate::push::unanswered(app, exchange, pipe).await,
        "held" => {
            let recipient = identities::identity(&app.store, &exchange.recipient).await?;
            return super::super::consent::request(app, &recipient, exchange, pipe).await;
        }
        _ => return super::super::announcing(app, exchange, pipe).await,
    };
    if !held {
        crate::push::revise(app, exchange, revision, pipe).await?;
    }
    super::super::hook(app, exchange, event, &to, now, pipe).await
}

/// The recipients whose webhooks hear of a revision: the identity the
/// exchange went to and its members, but its sender, whose own sends
/// echo nothing, and `actor`.
async fn audience(app: &App, exchange: &Exchange, actor: &str) -> Result<Vec<String>, Failure> {
    let mut to = vec![exchange.recipient.clone()];
    to.extend(identities::members(&app.store, &exchange.recipient).await?);
    to.retain(|identity| *identity != exchange.sender && *identity != actor);
    Ok(to)
}
