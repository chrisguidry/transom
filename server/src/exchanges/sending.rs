//! Sending: a POST to a name creates an exchange with that identity.

use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bytes::Bytes;

use super::attachments::{self, Attachment};
use super::changes::exchange_channel;
use super::idempotency::{Claim, Key};
use super::message::Message;
use super::ongoing::posting::{self, Sending};
use super::records::{self, Exchange, Found, State as ExchangeState};
use super::{consent, reading, waiting};
use crate::app::{App, Failure};
use crate::identities::names::Name;
use crate::identities::records::{Identity, Lookup};
use crate::identities::{self, caller};
use crate::metrics::Via;
use crate::signin::Verified;

pub(crate) async fn send(
    State(app): State<Arc<App>>,
    Path(path): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    verified: Verified,
    body: Bytes,
) -> Result<Response, Failure> {
    let recipient = match identities::resolve(&app, &path).await? {
        identities::Resolved::Current(identity) => identity,
        identities::Resolved::Moved(response) => return Ok(response),
    };
    let sender = caller(&app, &verified).await?;
    check_writer(&app, &headers, &sender).await?;
    let wait = waiting::wait(&headers, query.as_deref())?;
    let incoming = reading::read(&headers, query.as_deref(), body)
        .await
        .map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))?;
    let once = Key::of(&headers, &sender.id)?;
    let sending = Sending {
        sender: &sender,
        recipient: &recipient,
        exchange: None,
        issuer: app.issuers.name_of(&verified.issuer),
        via: Via::Http,
        once: once.as_ref(),
    };
    let posted = posting::post(&app, &sending, incoming.fields, incoming.attachments).await?;
    super::ongoing::respond(&app, &sender.id, posted, wait).await
}

/// Refuses a POST whose `Transom-From` names someone other than `sender`.
/// A page left open stays with the person it was opened for, while its
/// browser may have signed in as someone else since.
async fn check_writer(app: &App, headers: &HeaderMap, sender: &Identity) -> Result<(), Failure> {
    let Some(writer) = headers.get("transom-from") else {
        return Ok(());
    };
    let writer = String::from_utf8_lossy(writer.as_bytes());
    if let Ok(name) = Name::parse(writer.trim_start_matches('@'))
        && let Lookup::Current(named) | Lookup::Former(named) =
            identities::records::lookup(&app.store, &name).await?
        && named.id == sender.id
    {
        return Ok(());
    }
    Err(Failure::new(
        StatusCode::CONFLICT,
        format!(
            "this message was written as {writer}, and you are signed in as @{} now",
            sender.name
        ),
    ))
}

/// Sends `message`, with its attachments, as `sending` says: it opens at
/// once if the recipient admits the sender, replacing the open exchange
/// with the same key, and is held while `@transom` asks if not. Answers
/// `None`, with nothing sent, when another send used `claim`'s idempotency
/// key first.
pub(crate) async fn deliver(
    app: &App,
    sending: &Sending<'_>,
    mut message: Message,
    attachments: Vec<Attachment>,
    claim: Option<Claim>,
) -> Result<Option<Exchange>, Failure> {
    let (sender, recipient) = (sending.sender, sending.recipient);
    let (attachments, attached) = attachments::check(attachments)?;
    message.attachments = attached;
    let created = records::now();
    let admitted = consent::admits(app, recipient, &sender.id).await?;
    let mut exchange = Exchange {
        id: records::new_id(),
        sender: sender.id.clone(),
        recipient: recipient.id.clone(),
        state: if admitted {
            ExchangeState::Open
        } else {
            ExchangeState::Pending
        },
        expires: message
            .ttl
            .map(|ttl| created + i64::try_from(ttl.saturating_mul(1000)).unwrap_or(i64::MAX)),
        message,
        reply: None,
        created,
        purpose: None,
        replaces: None,
        repeats: 0,
        lasting: None,
        news: false,
    };
    // The exchange, the exchange it replaces, both announcements, and a
    // request for consent are one transaction, so a server that stops
    // while sending leaves either all of them or none: never an exchange
    // whose pushes and webhooks no server will queue, or a held message no
    // one is asked about.
    let mut pipe = redis::pipe();
    pipe.atomic();
    attachments::store(&mut pipe, app, &exchange.id, &attachments);
    records::create(&mut pipe, &app.store, &exchange);
    let replacing = super::replacing::replace(app, &mut exchange, &mut pipe).await?;
    super::announcing(app, &exchange, &mut pipe).await?;
    if !admitted {
        consent::ask(app, recipient, &exchange, &mut pipe).await?;
    }
    if let Some(claim) = claim {
        let Some(answers) = claim.write(&mut pipe, &exchange.id).await? else {
            return Ok(None);
        };
        super::replacing::finish(app, &mut exchange, &answers, replacing).await?;
    } else {
        super::replacing::write(app, &mut exchange, &pipe, replacing).await?;
    }
    app.metrics.sent(&exchange, sending.issuer, sending.via);
    Ok(Some(exchange))
}

/// The exchange once it has its outcome, if it has one within `wait`: once
/// it ends, or for an ongoing exchange, once its current revision has a
/// reply.
pub(crate) async fn until_outcome(
    app: &App,
    id: &str,
    wait: std::time::Duration,
) -> Result<Option<Exchange>, Failure> {
    let store = &app.store;
    waiting::until(app, &[exchange_channel(id)], wait, move || async move {
        Ok(match records::load(store, id).await? {
            Found::Exchange(exchange) if exchange.state.is_final() || exchange.answered() => {
                Some(*exchange)
            }
            _ => None,
        })
    })
    .await
}
