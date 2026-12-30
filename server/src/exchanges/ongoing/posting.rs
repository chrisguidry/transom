//! A send that may start, update, or end an ongoing exchange: a POST to a
//! name, and a PATCH of an exchange's message, which share this one
//! implementation. A send whose key names an open or held ongoing
//! exchange from the same sender to the same recipient updates or ends it,
//! whatever else the send says; `ongoing: true` starts one otherwise; and
//! any other send is a message as before. The last two are new exchanges,
//! which both parties' settings may refuse.

use axum::http::StatusCode;

use super::script::{self, Change, Mode, Outcome};
use super::situation::Situation;
use super::{lease, outbox};
use crate::app::{App, Failure};
use crate::exchanges::attachments::{self, Attachment};
use crate::exchanges::fields::Fields;
use crate::exchanges::idempotency::{self, Claim, Key};
use crate::exchanges::message::{Disposition, Message};
use crate::exchanges::records::{self, Exchange, State};
use crate::exchanges::{consent, sending, visible};
use crate::identities::listening::check_start;
use crate::identities::records::Identity;
use crate::metrics::Via;

/// How many times a send reads the exchange again after another send
/// changed it first, before it gives up.
const TRIES: usize = 5;

/// Who sends, to whom, and how.
pub(crate) struct Sending<'a> {
    pub(crate) sender: &'a Identity,
    pub(crate) recipient: &'a Identity,
    /// The exchange a PATCH names, which the send updates or ends in place
    /// of the one under its key.
    pub(crate) exchange: Option<&'a str>,
    /// The issuer the sender signed in through, by its name in the
    /// settings.
    pub(crate) issuer: &'a str,
    pub(crate) via: Via,
    /// The key under which the send is done at most once.
    pub(crate) once: Option<&'a Key>,
}

/// What a send did.
pub(crate) enum Posted {
    /// A message that is not ongoing, sent as any message is.
    Sent(Exchange),
    Started(Exchange),
    Updated(Exchange),
    Ended(Exchange),
    /// An update or end older than the exchange's episode, or a start of
    /// an episode that already ended.
    Ignored,
    /// An end that found no open exchange.
    NothingToEnd,
}

fn refused(reason: impl std::fmt::Display) -> Failure {
    Failure::new(StatusCode::BAD_REQUEST, reason)
}

/// Checks the situation's times against `now`.
fn check(situation: &Situation, ttl: Option<u64>, now: i64) -> Result<(), Failure> {
    if situation.until.is_some() && ttl.is_some() {
        return Err(refused("a send gives ttl or until, not both"));
    }
    if situation.until.is_some_and(|until| until <= now) {
        return Err(refused("until must be in the future"));
    }
    if situation.started.is_some_and(|started| started > now) {
        return Err(refused("started must not be in the future"));
    }
    Ok(())
}

/// Whether any of `message`'s choices lasts `for` a while, which only an
/// ongoing exchange's choices may.
fn lasting_choices(message: &Message) -> bool {
    message.choices.iter().any(|choice| choice.lasts.is_some())
}

/// Sends `fields`, with `attachments`, as `sending` says.
pub(crate) async fn post(
    app: &App,
    sending: &Sending<'_>,
    fields: Fields,
    attachments: Vec<Attachment>,
) -> Result<Posted, Failure> {
    let situation = fields.situation;
    let (attachments, attached) = attachments::check(attachments)?;
    for _ in 0..TRIES {
        if let Some(key) = sending.once
            && let Some(earlier) = idempotency::earlier(app, key).await?
        {
            return Ok(earlier);
        }
        check(&situation, fields.ttl, records::now())?;
        let current = current(app, sending, fields.key.as_deref()).await?;
        let posted = match current {
            Some(exchange) if !exchange.state.is_final() => {
                change(app, sending, &exchange, &fields, &attachments, &attached).await?
            }
            Some(_) if situation.is_end() => nothing_to_end(app, sending).await?,
            Some(exchange) => {
                return Err(Failure::new(
                    StatusCode::CONFLICT,
                    format!("the exchange is {}", exchange.state.as_str()),
                ));
            }
            None if situation.is_end() && fields.key.is_some() => {
                nothing_to_end(app, sending).await?
            }
            None if situation.is_end() => {
                return Err(refused(
                    "an end names the exchange it ends by its key or its URL",
                ));
            }
            None => {
                check_start(sending.sender, sending.recipient)?;
                if situation.is_ongoing() {
                    start(app, sending, &fields, &attachments, &attached).await?
                } else {
                    plain(app, sending, fields.clone(), attachments.clone()).await?
                }
            }
        };
        if let Some(posted) = posted {
            return Ok(posted);
        }
    }
    Err(Failure::new(
        StatusCode::CONFLICT,
        "other sends changed the exchange while this one applied; send it again",
    ))
}

/// The exchange the send changes: the one a PATCH names, or the open or
/// held ongoing exchange under the send's key.
async fn current(
    app: &App,
    sending: &Sending<'_>,
    key: Option<&str>,
) -> Result<Option<Exchange>, Failure> {
    if let Some(id) = sending.exchange {
        return Ok(Some(visible(app, id, &sending.sender.id).await?));
    }
    let Some(key) = key else {
        return Ok(None);
    };
    let index = script::index(&sending.sender.id, &sending.recipient.id, key);
    script::under_key(app, &index).await
}

/// Answers that there was nothing to end, or `None` when another send with
/// the same idempotency key did something first.
async fn nothing_to_end(app: &App, sending: &Sending<'_>) -> Result<Option<Posted>, Failure> {
    let first = match sending.once {
        Some(key) => idempotency::found_nothing(app, key).await?,
        None => true,
    };
    Ok(first.then_some(Posted::NothingToEnd))
}

/// Sends a message that is not ongoing, or answers `None` when another
/// send with the same idempotency key did something first.
async fn plain(
    app: &App,
    sending: &Sending<'_>,
    fields: Fields,
    attachments: Vec<Attachment>,
) -> Result<Option<Posted>, Failure> {
    if fields.situation.names_any() {
        return Err(refused(
            "end, until, and started need ongoing: true, or an open ongoing exchange \
             under the send's key",
        ));
    }
    let message = fields.into_message().map_err(refused)?;
    if lasting_choices(&message) {
        return Err(refused("only an ongoing exchange's choices take for"));
    }
    let claim = match sending.once {
        Some(key) => Some(Claim::on(app, key).await?),
        None => None,
    };
    let sent = sending::deliver(app, sending, message, attachments, claim).await?;
    Ok(sent.map(Posted::Sent))
}

/// Starts an ongoing exchange, or answers `None` when another send started
/// one under the key first.
async fn start(
    app: &App,
    sending: &Sending<'_>,
    fields: &Fields,
    attachments: &[Attachment],
    attached: &[attachments::Attached],
) -> Result<Option<Posted>, Failure> {
    let now = records::now();
    let mut message = fields.clone().into_message().map_err(refused)?;
    message.attachments = attached.to_vec();
    let (sender, recipient) = (&sending.sender.id, &sending.recipient.id);
    let admitted = consent::admits(app, sending.recipient, sender).await?;
    let id = records::new_id();
    let change = Change {
        mode: Mode::Start {
            opening: if admitted {
                State::Open
            } else {
                State::Pending
            },
            keyed: message
                .key
                .as_ref()
                .map(|key| format!("keyed:{sender}:{recipient}:{key}")),
        },
        id: &id,
        sender,
        recipient,
        message: Some(&message),
        deadline: lease(app, message.ttl, fields.situation.until, now),
        until: fields.situation.until,
        started: fields.situation.started,
        actor: sender,
        index: message
            .key
            .as_deref()
            .map(|key| script::index(sender, recipient, key)),
        attachments: Some(attachments),
        once: sending.once,
    };
    let outcome = script::run(app, &change, now).await?;
    settle(app, sending, &id, outcome).await
}

/// Updates or ends `exchange`, or answers `None` when another change got
/// to it first.
async fn change(
    app: &App,
    sending: &Sending<'_>,
    exchange: &Exchange,
    fields: &Fields,
    attachments: &[Attachment],
    attached: &[attachments::Attached],
) -> Result<Option<Posted>, Failure> {
    if exchange.sender != sending.sender.id || exchange.lasting.is_none() {
        return Err(Failure::new(
            StatusCode::CONFLICT,
            "only its sender updates an ongoing exchange, and only an ongoing exchange \
             takes updates",
        ));
    }
    let now = records::now();
    let situation = fields.situation;
    let (mode, mut message, kept) = if situation.is_end() {
        let message = merged(&exchange.message, fields, attached)?;
        let mode = Mode::End {
            expected: exchange.revision(),
            ended_by: "sender".to_owned(),
        };
        (mode, message, attached.is_empty())
    } else {
        let mut message = fields.clone().into_message().map_err(refused)?;
        message.key.clone_from(&exchange.message.key);
        message.attachments = attached.to_vec();
        let mode = Mode::Update {
            expected: exchange.revision(),
        };
        (mode, message, false)
    };
    // An update that names no lease of its own keeps the lease the sender
    // gave, its known end or its ttl, so a progress note neither turns a
    // planned window into an open-ended one nor shortens a long lease to
    // the default.
    let until = match (situation.until, message.ttl) {
        (None, None) => {
            message.ttl = exchange.message.ttl;
            exchange.lasting.as_ref().and_then(|lasting| lasting.until)
        }
        (until, _) => until,
    };
    let change = Change {
        mode,
        id: &exchange.id,
        sender: &exchange.sender,
        recipient: &exchange.recipient,
        message: Some(&message),
        deadline: lease(app, message.ttl, until, now),
        until,
        started: situation.started,
        actor: &sending.sender.id,
        index: None,
        attachments: (!kept).then_some(attachments),
        once: sending.once,
    };
    let outcome = script::run(app, &change, now).await?;
    settle(app, sending, &exchange.id, outcome).await
}

/// Sends the announcements of what the script did to exchange `id`, counts
/// it, and says what the send did, or `None` when another change got to
/// the exchange first and the send reads it again.
async fn settle(
    app: &App,
    sending: &Sending<'_>,
    id: &str,
    outcome: Outcome,
) -> Result<Option<Posted>, Failure> {
    let (items, posted): (_, fn(Exchange) -> Posted) = match outcome {
        Outcome::Created(items) => (items, Posted::Started),
        Outcome::Updated(items) => (items, Posted::Updated),
        Outcome::Ended(items) => (items, Posted::Ended),
        Outcome::Ignored => return Ok(Some(Posted::Ignored)),
        Outcome::Renewed | Outcome::Stale => return Ok(None),
    };
    outbox::send(app, &items).await?;
    let exchange = visible(app, id, &sending.sender.id).await?;
    let posted = posted(exchange.clone());
    let question = exchange.message.is_question();
    match &posted {
        Posted::Started(exchange) => {
            app.metrics.sent(exchange, sending.issuer, sending.via);
            if exchange.replaces.is_some() {
                app.metrics.ended(question, State::Replaced);
            }
        }
        Posted::Ended(_) => app.metrics.ended(question, State::Ended),
        _ => {}
    }
    Ok(Some(posted))
}

/// The message an end leaves: `stored`, with each field the end gives in
/// place of its own, and `resolved` for a problem whose end names no
/// disposition.
pub(super) fn merged(
    stored: &Message,
    fields: &Fields,
    attached: &[attachments::Attached],
) -> Result<Message, Failure> {
    let fields = fields.clone();
    let mut message = stored.clone();
    let given = |field: &mut Option<String>, value: Option<String>| {
        if value.is_some() {
            *field = value;
        }
    };
    given(&mut message.summary, fields.summary);
    given(&mut message.body, fields.body);
    given(&mut message.prompt, fields.prompt);
    message.choices = fields.choices.unwrap_or(message.choices);
    message.link = fields.link.unwrap_or(message.link);
    message.metadata = fields.metadata.unwrap_or(message.metadata);
    message.ttl = fields.ttl.or(message.ttl);
    message.urgency = fields.urgency.unwrap_or(message.urgency);
    message.disposition = match (fields.disposition, message.disposition) {
        (Some(given), _) => Some(given),
        (None, Some(Disposition::Problem)) => Some(Disposition::Resolved),
        (None, stored) => stored,
    };
    if !attached.is_empty() {
        message.attachments = attached.to_vec();
    }
    message.validate().map_err(refused)?;
    Ok(message)
}
