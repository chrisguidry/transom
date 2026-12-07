//! Sending: a POST to a name creates an exchange with that identity.

use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bytes::Bytes;

use super::attachments::{self, Attachment};
use super::changes::exchange_channel;
use super::message::Message;
use super::ongoing::posting::{self, Sending};
use super::records::{self, Exchange, Found, State as ExchangeState};
use super::{consent, reading, waiting};
use crate::app::{App, Failure};
use crate::identities::records::Identity;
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
    let wait = waiting::wait(&headers, query.as_deref())?;
    let incoming = reading::read(&headers, query.as_deref(), body)
        .await
        .map_err(|reason| Failure::new(StatusCode::BAD_REQUEST, reason))?;
    let sending = Sending {
        sender: &sender,
        recipient: &recipient,
        exchange: None,
        issuer: app.issuers.name_of(&verified.issuer),
        via: Via::Http,
    };
    let posted = posting::post(&app, &sending, incoming.fields, incoming.attachments).await?;
    super::ongoing::respond(&app, &sender.id, posted, wait).await
}

/// Sends `message` from `sender` to `recipient`, with its attachments: it
/// opens at once if the recipient admits the sender, replacing the open
/// exchange with the same key, and is held while `@transom` asks if not.
/// The sender signed in through the issuer named `issuer` in the
/// settings, and sent it `via` the HTTP API or MCP.
pub(crate) async fn deliver(
    app: &App,
    sender: &Identity,
    recipient: &Identity,
    mut message: Message,
    attachments: Vec<Attachment>,
    issuer: &str,
    via: Via,
) -> Result<Exchange, Failure> {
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
    super::replacing::write(app, &mut exchange, &pipe, replacing).await?;
    app.metrics.sent(&exchange, issuer, via);
    Ok(exchange)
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
